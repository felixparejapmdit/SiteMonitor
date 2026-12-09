//! Phase 11A: Residential monitoring (the check catalogue, definitions and observations), findings and alerts.
//!
//! No reading, range, threshold or assignment is ever made up: a range stays empty until a person enters it, and
//! a zone with no evidence is Unknown. Personal text (notes, reporters, reasons) is sealed. Alerts are a separate
//! lifecycle from findings and work: acknowledging one never resolves it, and a resolved alert is verified by a
//! different person.

use axum::extract::{Path, Query, State};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential_work::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::{audit, require_reach, seal_text, writable_zone, zone_filter, VISIBLE};
use super::{count, need, notify, row, rows, st, Scope};
use crate::error::{AppError, AppResult};
use crate::services::residential_alerts::{self, ensure_catalog, EVIDENCE};
use crate::services::residential_import::DEFECT_WORDS;
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/checks/catalog", get(catalog))
        .route("/maintenance/residential/checks/catalog/{key}", put(put_check))
        .route("/maintenance/residential/monitoring/definitions", get(definitions).post(create_definition))
        .route("/maintenance/residential/monitoring/definitions/{id}", patch(patch_definition))
        .route("/maintenance/residential/monitoring/definitions/{id}/observations", post(observe))
        .route("/maintenance/residential/monitoring/observations", get(observations))
        .route("/maintenance/residential/findings", get(findings).post(create_finding))
        .route("/maintenance/residential/findings/{id}/resolve", post(resolve_finding))
        .route("/maintenance/residential/findings/{id}/verify", post(verify_finding))
        .route("/maintenance/residential/alerts", get(alerts))
        .route("/maintenance/residential/alerts/sweep", post(run_sweep))
        .route("/maintenance/residential/alerts/{id}/ack", post(ack_alert))
        .route("/maintenance/residential/alerts/{id}/assign", post(assign_alert))
        .route("/maintenance/residential/alerts/{id}/resolve", post(resolve_alert))
        .route("/maintenance/residential/alerts/{id}/verify", post(verify_alert))
}

fn changed(what: &str) -> AppError {
    AppError::Conflict(format!("Someone else changed this {what}. Reload it and try again."))
}

// ------------------------------------------------------------------ the check catalogue

async fn catalog(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<CheckEntry>>> {
    need(&user, Permission::ViewResidential)?;
    ensure_catalog(&state.db).await?;
    Ok(Json(rows(&state.db, "SELECT to_jsonb(c) AS j FROM res_check_catalog c ORDER BY c.event_trigger NULLS FIRST, c.label, c.key", vec![]).await?))
}

fn valid_key(k: &str) -> bool {
    (2..=40).contains(&k.len()) && k.starts_with(|c: char| c.is_ascii_lowercase()) && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

async fn put_check_in(db: &impl ConnectionTrait, actor: Uuid, key: &str, req: &CheckUpdate) -> AppResult<CheckEntry> {
    if !valid_key(key) {
        return Err(AppError::bad("A check key is lowercase letters, digits and underscores (2 to 40 characters)."));
    }
    let (label, trigger) = (req.label.trim(), req.event_trigger.as_deref().map(str::trim).filter(|t| !t.is_empty()));
    if label.is_empty() || label.chars().count() > 80 || req.description.chars().count() > 500 {
        return Err(AppError::bad("A check needs a label of up to 80 characters and a description of up to 500."));
    }
    if trigger.is_some_and(|t| !valid_key(t)) {
        return Err(AppError::bad("An event trigger is lowercase letters, digits and underscores."));
    }
    ensure_catalog(db).await?;
    let before: Option<Value> = row(db, "SELECT to_jsonb(c) AS j FROM res_check_catalog c WHERE key = $1", vec![key.into()]).await?;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_check_catalog (key, label, description, event_trigger, proposed, active) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (key) DO UPDATE SET label = EXCLUDED.label, description = EXCLUDED.description, event_trigger = EXCLUDED.event_trigger, proposed = EXCLUDED.proposed, active = EXCLUDED.active \
             RETURNING id",
            vec![key.into(), label.into(), req.description.trim().into(), trigger.map(str::to_string).into(), req.proposed.into(), req.active.into()],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The check could not be saved."))?
        .try_get("", "id")?;
    let after: CheckEntry = row(db, "SELECT to_jsonb(c) AS j FROM res_check_catalog c WHERE id = $1", vec![id.into()]).await?.ok_or_else(|| AppError::not_found("check"))?;
    audit(db, actor, "res_check_catalog", id, "catalog_update", before.unwrap_or(Value::Null), serde_json::to_value(&after).unwrap_or(Value::Null), "").await?;
    Ok(after)
}

async fn put_check(State(state): State<AppState>, user: CurrentUser, Path(key): Path<String>, Json(req): Json<CheckUpdate>) -> AppResult<Json<CheckEntry>> {
    need(&user, Permission::ManageResidential)?;
    let txn = state.db.begin().await?;
    let out = put_check_in(&txn, user.0.id, &key, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ monitoring definitions

fn def_sql() -> String {
    format!(
        "SELECT jsonb_build_object('id', d.id, 'zone_id', d.zone_id, 'zone_name', z.name, 'room_id', d.room_id, 'equipment_id', d.equipment_id, 'check_key', d.check_key, \
         'check_label', COALESCE(cc.label, d.check_key), 'frequency_days', d.frequency_days, 'method', d.method, 'range_min', d.range_min, 'range_max', d.range_max, 'unit', d.unit, \
         'responsible_user_id', d.responsible_user_id, 'next_due', d.next_due, 'active', d.active, 'version', d.version, \
         'last_evidence', (SELECT max((o.observed_at AT TIME ZONE 'Asia/Manila')::date) FROM res_monitoring_observations o WHERE o.definition_id = d.id AND {EVIDENCE})) AS j \
         FROM res_monitoring_definitions d JOIN res_zones z ON z.id = d.zone_id LEFT JOIN res_check_catalog cc ON cc.key = d.check_key"
    )
}

async fn def_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<DefinitionRow> {
    row(db, &format!("{} WHERE d.id = $1", def_sql()), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("monitoring check"))
}

#[derive(Deserialize, Default)]
struct DefQuery {
    zone: Option<String>,
    active: Option<bool>,
}

async fn definitions(State(state): State<AppState>, user: CurrentUser, Query(q): Query<DefQuery>) -> AppResult<Json<Vec<DefinitionRow>>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let active = q.active.map(|a| format!(" AND d.active = {a}")).unwrap_or_default();
    Ok(Json(rows(&state.db, &format!("{} WHERE {VISIBLE}{}{active} ORDER BY z.name, cc.label, d.id LIMIT 500", def_sql(), zone_filter(q.zone.as_deref())?), vec![scope.sql()]).await?))
}

fn check_range(min: Option<f64>, max: Option<f64>) -> AppResult<()> {
    if [min, max].iter().flatten().any(|v| !v.is_finite()) {
        return Err(AppError::bad("A range must be numbers."));
    }
    if let (Some(a), Some(b)) = (min, max) {
        if a > b {
            return Err(AppError::bad("The range's minimum can't be above its maximum."));
        }
    }
    Ok(())
}

async fn belongs(db: &impl ConnectionTrait, table: &str, id: Option<Uuid>, zone: Uuid, what: &str) -> AppResult<()> {
    if let Some(id) = id {
        // Table names come only from this file.
        if count(db, &format!("SELECT count(*) AS n FROM {table} WHERE id = $1 AND zone_id = $2"), vec![id.into(), zone.into()]).await? == 0 {
            return Err(AppError::bad(format!("That {what} isn't in the zone.")));
        }
    }
    Ok(())
}

async fn staff_exists(db: &impl ConnectionTrait, id: Option<Uuid>) -> AppResult<()> {
    if let Some(id) = id {
        if count(db, "SELECT count(*) AS n FROM users WHERE id = $1 AND is_active", vec![id.into()]).await? == 0 {
            return Err(AppError::bad("That person has no active account."));
        }
    }
    Ok(())
}

async fn create_definition_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, req: &DefinitionNew) -> AppResult<DefinitionRow> {
    writable_zone(db, scope, req.zone_id).await?;
    belongs(db, "res_rooms", req.room_id, req.zone_id, "room").await?;
    belongs(db, "res_equipment", req.equipment_id, req.zone_id, "equipment").await?;
    ensure_catalog(db).await?;
    if count(db, "SELECT count(*) AS n FROM res_check_catalog WHERE key = $1 AND active", vec![req.check_key.clone().into()]).await? == 0 {
        return Err(AppError::bad("That check isn't in the catalogue, or it is switched off."));
    }
    if req.frequency_days.is_some_and(|d| d <= 0) {
        return Err(AppError::bad("The frequency is a number of days above zero."));
    }
    check_range(req.range_min, req.range_max)?;
    staff_exists(db, req.responsible_user_id).await?;
    let (method, unit) = (req.method.trim(), req.unit.as_deref().map(str::trim).filter(|u| !u.is_empty()));
    if method.chars().count() > 500 || unit.is_some_and(|u| u.chars().count() > 20) {
        return Err(AppError::bad("The method holds up to 500 characters and the unit up to 20."));
    }
    // No first date is invented: without one the check isn't current, so the zone's coverage reads Unknown.
    let next_due = req.next_due;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_monitoring_definitions (zone_id, room_id, equipment_id, check_key, frequency_days, method, range_min, range_max, unit, responsible_user_id, next_due, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7::float8, $8::float8, $9, $10, $11, $12) RETURNING id",
            vec![
                req.zone_id.into(), req.room_id.into(), req.equipment_id.into(), req.check_key.clone().into(), req.frequency_days.into(), method.into(), req.range_min.into(),
                req.range_max.into(), unit.map(str::to_string).into(), req.responsible_user_id.into(), next_due.into(), actor.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The check could not be saved."))?
        .try_get("", "id")?;
    audit(db, actor, "res_monitoring_definitions", id, "create", Value::Null, json!({ "zone_id": req.zone_id, "check_key": req.check_key, "range_min": req.range_min, "range_max": req.range_max }), "").await?;
    def_row(db, id).await
}

async fn create_definition(State(state): State<AppState>, user: CurrentUser, Json(req): Json<DefinitionNew>) -> AppResult<Json<DefinitionRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = create_definition_in(&txn, user.0.id, &scope, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

async fn patch_definition_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &DefinitionPatch) -> AppResult<DefinitionRow> {
    db.execute(st("SELECT id FROM res_monitoring_definitions WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let before = def_row(db, id).await?;
    require_reach(db, scope, Some(before.zone_id), "monitoring check").await?;
    if before.version != req.version {
        return Err(changed("check"));
    }
    if req.frequency_days.is_some_and(|d| d <= 0) {
        return Err(AppError::bad("The frequency is a number of days above zero."));
    }
    check_range(req.range_min.or(before.range_min), req.range_max.or(before.range_max))?;
    staff_exists(db, req.responsible_user_id).await?;
    let unit = req.unit.as_deref().map(str::trim);
    if unit.is_some_and(|u| u.chars().count() > 20) || req.method.as_deref().is_some_and(|m| m.chars().count() > 500) {
        return Err(AppError::bad("The method holds up to 500 characters and the unit up to 20."));
    }
    let hit = db
        .execute(st(
            "UPDATE res_monitoring_definitions SET version = version + 1, frequency_days = COALESCE($3, frequency_days), method = COALESCE($4, method), range_min = COALESCE($5::float8, range_min), \
             range_max = COALESCE($6::float8, range_max), unit = COALESCE($7, unit), responsible_user_id = COALESCE($8, responsible_user_id), next_due = COALESCE($9, next_due), \
             active = COALESCE($10, active) WHERE id = $1 AND version = $2",
            vec![
                id.into(), req.version.into(), req.frequency_days.into(), req.method.as_deref().map(str::trim).map(str::to_string).into(), req.range_min.into(), req.range_max.into(),
                unit.filter(|u| !u.is_empty()).map(str::to_string).into(), req.responsible_user_id.into(), req.next_due.into(), req.active.into(),
            ],
        ))
        .await?;
    if hit.rows_affected() == 0 {
        return Err(changed("check"));
    }
    let after = def_row(db, id).await?;
    let ranges = |d: &DefinitionRow| json!({ "range_min": d.range_min, "range_max": d.range_max, "unit": d.unit, "frequency_days": d.frequency_days, "active": d.active, "next_due": d.next_due });
    audit(db, actor, "res_monitoring_definitions", id, "update", ranges(&before), ranges(&after), "").await?;
    Ok(after)
}

async fn patch_definition(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DefinitionPatch>) -> AppResult<Json<DefinitionRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = patch_definition_in(&txn, user.0.id, &scope, id, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ observations

#[derive(Deserialize)]
struct DefFacts {
    zone_id: Uuid,
    room_id: Option<Uuid>,
    equipment_id: Option<Uuid>,
    active: bool,
    frequency_days: Option<i32>,
    range_min: Option<f64>,
    range_max: Option<f64>,
    unit: Option<String>,
    label: String,
}

/// Logs one observation: the check's next due date moves on, and a failed check or a reading outside a range a
/// person entered opens a finding (High unless set). A note that mentions a defect only flags the observation
/// for review; nothing is classified.
async fn observe_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, def: Uuid, req: &ObservationNew, now: DateTime<Utc>) -> AppResult<ObservationRow> {
    let f: DefFacts = row(
        db,
        "SELECT jsonb_build_object('zone_id', d.zone_id, 'room_id', d.room_id, 'equipment_id', d.equipment_id, 'active', d.active, 'frequency_days', d.frequency_days, \
         'range_min', d.range_min, 'range_max', d.range_max, 'unit', d.unit, 'label', COALESCE(cc.label, d.check_key)) AS j \
         FROM res_monitoring_definitions d LEFT JOIN res_check_catalog cc ON cc.key = d.check_key WHERE d.id = $1 FOR UPDATE OF d",
        vec![def.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("monitoring check"))?;
    require_reach(db, scope, Some(f.zone_id), "monitoring check").await?;
    if !f.active {
        return Err(AppError::bad("This check is switched off."));
    }
    if req.observed_at > now + Duration::minutes(5) {
        return Err(AppError::bad("An observation can't be dated in the future."));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    validate_observation(req.result_kind, req.passed, req.value, reason).map_err(AppError::bad)?;
    let (passed, value) = (req.passed.filter(|_| req.result_kind == ResultKind::PassFail), req.value.filter(|_| req.result_kind == ResultKind::Numeric));
    let lower = req.note.to_lowercase();
    let needs_review = DEFECT_WORDS.iter().any(|w| lower.contains(w));
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_monitoring_observations (definition_id, observed_at, entered_by, reporter_sealed, result_kind, passed, value, reason, note_sealed, needs_review) \
             VALUES ($1, $2, $3, $4, $5, $6, $7::float8, $8, $9, $10) RETURNING id",
            vec![
                def.into(), req.observed_at.into(), actor.into(), seal_text(&req.reporter)?.into(), req.result_kind.key().into(), passed.into(), value.into(),
                Some(reason).filter(|r| !r.is_empty()).map(str::to_string).into(), seal_text(&req.note)?.into(), needs_review.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The observation could not be saved."))?
        .try_get("", "id")?;
    // Coverage moves the schedule on, from the observed date, unless a later check was already logged.
    if let (true, Some(days)) = (advances_schedule(req.result_kind), f.frequency_days) {
        let observed = req.observed_at.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8")).date_naive();
        let later = count(
            db,
            "SELECT count(*) AS n FROM res_monitoring_observations WHERE definition_id = $1 AND id <> $2 AND observed_at > $3 AND result_kind IN ('Observation', 'PassFail', 'Numeric')",
            vec![def.into(), id.into(), req.observed_at.into()],
        )
        .await?;
        if later == 0 {
            db.execute(st("UPDATE res_monitoring_definitions SET next_due = $2 WHERE id = $1", vec![def.into(), next_due_after(observed, Some(days)).into()])).await?;
        }
    }
    let finding = if needs_finding(req.result_kind, passed, value, f.range_min, f.range_max) {
        let text = match (req.result_kind, value) {
            (ResultKind::Numeric, Some(v)) => format!("{}: reading {v} {} is outside the range entered for this check.", f.label, f.unit.as_deref().unwrap_or("")),
            _ => format!("{}: the check failed.", f.label),
        };
        let fid: Uuid = db
            .query_one(st(
                "INSERT INTO res_findings (zone_id, room_id, equipment_id, observation_id, severity, description_sealed, created_by) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
                vec![
                    f.zone_id.into(), f.room_id.into(), f.equipment_id.into(), id.into(), req.finding_severity.unwrap_or(FindingSeverity::High).key().into(),
                    seal_text(&text)?.into(), actor.into(),
                ],
            ))
            .await?
            .ok_or_else(|| AppError::bad("The finding could not be saved."))?
            .try_get("", "id")?;
        audit(db, actor, "res_findings", fid, "create", Value::Null, json!({ "observation_id": id, "zone_id": f.zone_id }), "").await?;
        Some(fid)
    } else {
        None
    };
    let mut out: ObservationRow = row(db, &format!("{OBS_SQL} WHERE o.id = $1"), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("observation"))?;
    out.finding_id = finding.or(out.finding_id);
    Ok(out)
}

async fn observe(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ObservationNew>) -> AppResult<Json<ObservationRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = observe_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

const OBS_SQL: &str = "SELECT jsonb_build_object('id', o.id, 'definition_id', o.definition_id, 'zone_id', d.zone_id, 'observed_at', o.observed_at, 'entered_at', o.entered_at, \
    'result_kind', o.result_kind, 'passed', o.passed, 'value', o.value, 'reason', o.reason, 'needs_review', o.needs_review, \
    'finding_id', (SELECT f.id FROM res_findings f WHERE f.observation_id = o.id ORDER BY f.created_at LIMIT 1)) AS j \
    FROM res_monitoring_observations o JOIN res_monitoring_definitions d ON d.id = o.definition_id JOIN res_zones z ON z.id = d.zone_id";

#[derive(Deserialize, Default)]
struct ObsQuery {
    zone: Option<String>,
    limit: Option<i64>,
}

async fn observations(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ObsQuery>) -> AppResult<Json<Vec<ObservationRow>>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    Ok(Json(rows(&state.db, &format!("{OBS_SQL} WHERE {VISIBLE}{} ORDER BY o.observed_at DESC, o.id LIMIT {limit}", zone_filter(q.zone.as_deref())?), vec![scope.sql()]).await?))
}

// ------------------------------------------------------------------ findings

const FIND_SQL: &str = "SELECT jsonb_build_object('id', f.id, 'zone_id', f.zone_id, 'zone_name', z.name, 'room_id', f.room_id, 'equipment_id', f.equipment_id, 'observation_id', f.observation_id, \
    'work_order_id', f.work_order_id, 'severity', f.severity, 'status', f.status, 'created_at', f.created_at, 'resolved_at', f.resolved_at, 'verified_at', f.verified_at, 'version', f.version) AS j \
    FROM res_findings f JOIN res_zones z ON z.id = f.zone_id";

async fn finding_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<FindingRow> {
    row(db, &format!("{FIND_SQL} WHERE f.id = $1"), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("finding"))
}

#[derive(Deserialize, Default)]
struct FindingQuery {
    status: Option<String>,
    zone: Option<String>,
}

async fn findings(State(state): State<AppState>, user: CurrentUser, Query(q): Query<FindingQuery>) -> AppResult<Json<Vec<FindingRow>>> {
    need(&user, Permission::ViewResidential)?;
    let status = match q.status.as_deref().filter(|s| !s.is_empty()) {
        None => String::new(),
        Some(s) => format!(" AND f.status = '{}'", FindingStatus::parse(s).ok_or_else(|| AppError::bad("status must be Open, Resolved or Verified."))?.key()),
    };
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(rows(&state.db, &format!("{FIND_SQL} WHERE {VISIBLE}{status}{} ORDER BY f.created_at DESC, f.id LIMIT 500", zone_filter(q.zone.as_deref())?), vec![scope.sql()]).await?))
}

async fn create_finding_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, req: &FindingNew) -> AppResult<FindingRow> {
    writable_zone(db, scope, req.zone_id).await?;
    belongs(db, "res_rooms", req.room_id, req.zone_id, "room").await?;
    belongs(db, "res_equipment", req.equipment_id, req.zone_id, "equipment").await?;
    belongs(db, "res_work_orders", req.work_order_id, req.zone_id, "work order").await?;
    if let Some(o) = req.observation_id {
        if count(db, "SELECT count(*) AS n FROM res_monitoring_observations o JOIN res_monitoring_definitions d ON d.id = o.definition_id WHERE o.id = $1 AND d.zone_id = $2", vec![o.into(), req.zone_id.into()]).await? == 0 {
            return Err(AppError::bad("That observation isn't in the zone."));
        }
    }
    let text = req.description.trim();
    if text.is_empty() || text.chars().count() > 2000 {
        return Err(AppError::bad("Describe the finding (up to 2000 characters)."));
    }
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_findings (zone_id, room_id, equipment_id, observation_id, work_order_id, severity, description_sealed, created_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
            vec![
                req.zone_id.into(), req.room_id.into(), req.equipment_id.into(), req.observation_id.into(), req.work_order_id.into(), req.severity.key().into(),
                seal_text(text)?.into(), actor.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The finding could not be saved."))?
        .try_get("", "id")?;
    audit(db, actor, "res_findings", id, "create", Value::Null, json!({ "severity": req.severity.key(), "zone_id": req.zone_id }), "").await?;
    finding_row(db, id).await
}

async fn create_finding(State(state): State<AppState>, user: CurrentUser, Json(req): Json<FindingNew>) -> AppResult<Json<FindingRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = create_finding_in(&txn, user.0.id, &scope, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// Resolve (a note is required) or verify (a different person than the resolver) a finding. It stays open
/// until verified resolved, even when the inspection task that found it is done.
async fn finding_move_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, to: FindingStatus, req: &ActionRequest) -> AppResult<FindingRow> {
    #[derive(Deserialize)]
    struct Lock {
        status: FindingStatus,
        version: i32,
        zone_id: Uuid,
        resolved_by: Option<Uuid>,
    }
    let l: Lock = row(db, "SELECT jsonb_build_object('status', status, 'version', version, 'zone_id', zone_id, 'resolved_by', resolved_by) AS j FROM res_findings WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .ok_or_else(|| AppError::not_found("finding"))?;
    require_reach(db, scope, Some(l.zone_id), "finding").await?;
    if l.version != req.version {
        return Err(changed("finding"));
    }
    let note = req.note.trim();
    match (l.status, to) {
        (FindingStatus::Open, FindingStatus::Resolved) if note.is_empty() => return Err(AppError::bad("Say what was done to resolve this finding.")),
        (FindingStatus::Open, FindingStatus::Resolved) => {}
        (FindingStatus::Resolved, FindingStatus::Verified) if l.resolved_by == Some(actor) => return Err(AppError::bad("Someone other than the person who resolved the finding must verify it.")),
        (FindingStatus::Resolved, FindingStatus::Verified) => {}
        (from, to) => return Err(AppError::Conflict(format!("A finding can't go from {} to {}.", from.key(), to.key()))),
    }
    db.execute(st(
        "UPDATE res_findings SET status = $2::text, version = version + 1, \
         resolved_by = CASE $2::text WHEN 'Resolved' THEN $3::uuid ELSE resolved_by END, resolved_at = CASE $2::text WHEN 'Resolved' THEN now() ELSE resolved_at END, \
         resolution_sealed = CASE $2::text WHEN 'Resolved' THEN $4::jsonb ELSE resolution_sealed END, \
         verified_by = CASE $2::text WHEN 'Verified' THEN $3::uuid ELSE verified_by END, verified_at = CASE $2::text WHEN 'Verified' THEN now() ELSE verified_at END WHERE id = $1",
        vec![id.into(), to.key().into(), actor.into(), seal_text(note)?.into()],
    ))
    .await?;
    audit(db, actor, "res_findings", id, if to == FindingStatus::Resolved { "resolve" } else { "verify" }, json!({ "status": l.status.key() }), json!({ "status": to.key(), "note_sealed": seal_text(note)? }), "").await?;
    finding_row(db, id).await
}

async fn resolve_finding(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ActionRequest>) -> AppResult<Json<FindingRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = finding_move_in(&txn, user.0.id, &scope, id, FindingStatus::Resolved, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

async fn verify_finding(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ActionRequest>) -> AppResult<Json<FindingRow>> {
    need(&user, Permission::ManageResidentialAlerts)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = finding_move_in(&txn, user.0.id, &scope, id, FindingStatus::Verified, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ alerts

const ALERT_SQL: &str = "SELECT jsonb_build_object('id', a.id, 'rule', a.rule, 'entity', a.entity, 'entity_id', a.entity_id, 'occurrence', a.occurrence, 'zone_id', a.zone_id, 'zone_name', z.name, \
    'severity', a.severity, 'lifecycle', a.lifecycle, 'due_at', a.due_at, 'escalation_due_at', a.escalation_due_at, 'evidence', a.evidence, 'owner_user_id', a.owner_user_id, \
    'next_action', a.next_action, 'opened_at', a.opened_at, 'acknowledged_at', a.acknowledged_at, 'assigned_at', a.assigned_at, 'resolved_at', a.resolved_at, 'verified_at', a.verified_at, \
    'reopened_count', a.reopened_count, 'version', a.version) AS j FROM res_alerts a LEFT JOIN res_zones z ON z.id = a.zone_id";

/// Severity first, then the deadline (its own due time, else its escalation time), then age.
const ALERT_ORDER: &str = "CASE a.severity WHEN 'Critical' THEN 0 WHEN 'High' THEN 1 ELSE 2 END, COALESCE(a.due_at, a.escalation_due_at), a.opened_at, a.id";

async fn alert_row(db: &impl ConnectionTrait, id: Uuid, now: DateTime<Utc>) -> AppResult<AlertRow> {
    let mut a: AlertRow = row(db, &format!("{ALERT_SQL} WHERE a.id = $1"), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("alert"))?;
    a.quiet = a.lifecycle.is_open() && quiet_now(now, a.severity);
    Ok(a)
}

#[derive(Deserialize, Default)]
struct AlertQuery {
    lifecycle: Option<String>,
    zone: Option<String>,
}

async fn alerts(State(state): State<AppState>, user: CurrentUser, Query(q): Query<AlertQuery>) -> AppResult<Json<Vec<AlertRow>>> {
    need(&user, Permission::ViewResidential)?;
    let lifecycle = match q.lifecycle.as_deref().filter(|s| !s.is_empty()) {
        None => String::new(),
        Some("open") => format!(" AND a.lifecycle IN {}", residential_alerts::ALERT_OPEN),
        Some(s) => format!(" AND a.lifecycle = '{}'", AlertLifecycle::parse(s).ok_or_else(|| AppError::bad("lifecycle must be open, Open, Acknowledged, Assigned, Resolved or Verified."))?.key()),
    };
    let scope = Scope::load(&state.db, &user).await?;
    let now = Utc::now();
    let mut out: Vec<AlertRow> = rows(&state.db, &format!("{ALERT_SQL} WHERE {VISIBLE}{lifecycle}{} ORDER BY {ALERT_ORDER} LIMIT 500", zone_filter(q.zone.as_deref())?), vec![scope.sql()]).await?;
    for a in &mut out {
        a.quiet = a.lifecycle.is_open() && quiet_now(now, a.severity);
    }
    Ok(Json(out))
}

async fn run_sweep(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<SweepSummary>> {
    need(&user, Permission::ManageResidentialAlerts)?;
    let out = residential_alerts::sweep(&state.db, Utc::now()).await?;
    notify(&state).await;
    Ok(Json(out))
}

/// One lifecycle move of an alert (inside the caller's transaction). Acknowledging never resolves it.
pub(crate) async fn alert_move_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, to: AlertLifecycle, req: &ActionRequest) -> AppResult<AlertRow> {
    #[derive(Deserialize)]
    struct Lock {
        rule: AlertRule,
        entity_id: Uuid,
        zone_id: Option<Uuid>,
        lifecycle: AlertLifecycle,
        version: i32,
        resolved_by: Option<Uuid>,
    }
    let l: Lock = row(
        db,
        "SELECT jsonb_build_object('rule', rule, 'entity_id', entity_id, 'zone_id', zone_id, 'lifecycle', lifecycle, 'version', version, 'resolved_by', resolved_by) AS j FROM res_alerts WHERE id = $1 FOR UPDATE",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("alert"))?;
    require_reach(db, scope, l.zone_id, "alert").await?;
    if l.version != req.version {
        return Err(changed("alert"));
    }
    let note = req.note.trim();
    check_alert_move(l.lifecycle, to, note, actor, l.resolved_by).map_err(AppError::bad)?;
    if to == AlertLifecycle::Assigned {
        let owner = req.owner_user_id.ok_or_else(|| AppError::bad("Choose who owns this alert."))?;
        staff_exists(db, Some(owner)).await?;
    }
    let sealed = seal_text(note)?;
    let hit = db
        .execute(st(
            "UPDATE res_alerts SET lifecycle = $2::text, version = version + 1, \
             acknowledged_by = CASE $2::text WHEN 'Acknowledged' THEN $4::uuid ELSE acknowledged_by END, acknowledged_at = CASE $2::text WHEN 'Acknowledged' THEN now() ELSE acknowledged_at END, \
             assigned_by = CASE $2::text WHEN 'Assigned' THEN $4::uuid ELSE assigned_by END, assigned_at = CASE $2::text WHEN 'Assigned' THEN now() ELSE assigned_at END, \
             owner_user_id = CASE $2::text WHEN 'Assigned' THEN $6::uuid ELSE owner_user_id END, \
             resolved_by = CASE $2::text WHEN 'Resolved' THEN $4::uuid ELSE resolved_by END, resolved_at = CASE $2::text WHEN 'Resolved' THEN now() ELSE resolved_at END, \
             resolution_sealed = CASE $2::text WHEN 'Resolved' THEN $5::jsonb ELSE resolution_sealed END, \
             verified_by = CASE $2::text WHEN 'Verified' THEN $4::uuid ELSE verified_by END, verified_at = CASE $2::text WHEN 'Verified' THEN now() ELSE verified_at END \
             WHERE id = $1 AND version = $3",
            vec![id.into(), to.key().into(), req.version.into(), actor.into(), sealed.clone().into(), req.owner_user_id.into()],
        ))
        .await?;
    if hit.rows_affected() == 0 {
        return Err(changed("alert"));
    }
    residential_alerts::event_with(db, id, Some(actor), Some(l.lifecycle.key()), to.key(), sealed.clone()).await?;
    // Suppressing a stale imported reminder needs a person and is audited; the import's own flag is untouched.
    if to == AlertLifecycle::Resolved && l.rule == AlertRule::StaleReminder {
        db.execute(st("UPDATE res_reminders SET suppressed_by = $2, suppressed_at = now() WHERE id = $1 AND suppressed_at IS NULL", vec![l.entity_id.into(), actor.into()])).await?;
        audit(db, actor, "res_reminders", l.entity_id, "suppress", json!({ "suppressed": false }), json!({ "suppressed": true, "reason_sealed": sealed }), "").await?;
    }
    alert_row(db, id, Utc::now()).await
}

async fn alert_move(state: &AppState, user: &CurrentUser, id: Uuid, to: AlertLifecycle, req: ActionRequest) -> AppResult<Json<AlertRow>> {
    let scope = Scope::load(&state.db, user).await?;
    let txn = state.db.begin().await?;
    let out = alert_move_in(&txn, user.0.id, &scope, id, to, &req).await?;
    txn.commit().await?;
    notify(state).await;
    Ok(Json(out))
}

async fn ack_alert(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ActionRequest>) -> AppResult<Json<AlertRow>> {
    need(&user, Permission::ManageResidentialAlerts)?;
    alert_move(&state, &user, id, AlertLifecycle::Acknowledged, req).await
}

async fn assign_alert(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ActionRequest>) -> AppResult<Json<AlertRow>> {
    need(&user, Permission::ManageResidentialAlerts)?;
    alert_move(&state, &user, id, AlertLifecycle::Assigned, req).await
}

async fn resolve_alert(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ActionRequest>) -> AppResult<Json<AlertRow>> {
    need(&user, Permission::ManageResidentialAlerts)?;
    alert_move(&state, &user, id, AlertLifecycle::Resolved, req).await
}

async fn verify_alert(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ActionRequest>) -> AppResult<Json<AlertRow>> {
    need(&user, Permission::ManageResidentialAlerts)?;
    alert_move(&state, &user, id, AlertLifecycle::Verified, req).await
}

#[cfg(test)]
mod tests {
    use sea_orm::DatabaseTransaction;
    use sha2::{Digest, Sha256};

    use super::super::residential::in_reach;
    use super::*;
    use shared::residential::manila_today;
    use crate::services::residential_import::{import_in, Options};

    const FIXTURE: &str = include_str!("../../../tests/fixtures/residential_synthetic.json");

    #[test]
    fn check_keys_and_ranges_are_validated() {
        assert!(valid_key("leaks") && valid_key("typhoon_pre") && valid_key("a1"));
        assert!(!valid_key("A") && !valid_key("1x") && !valid_key("has space") && !valid_key("x") && !valid_key(&"a".repeat(41)));
        assert!(check_range(None, None).is_ok() && check_range(Some(1.0), None).is_ok() && check_range(Some(1.0), Some(1.0)).is_ok());
        assert!(check_range(Some(2.0), Some(1.0)).is_err() && check_range(Some(f64::NAN), None).is_err());
    }

    #[test]
    fn alerts_sort_by_severity_then_deadline_then_age() {
        assert!(ALERT_ORDER.starts_with("CASE a.severity WHEN 'Critical' THEN 0 WHEN 'High' THEN 1 ELSE 2 END, COALESCE(a.due_at, a.escalation_due_at), a.opened_at"));
        assert!(ALERT_SQL.contains("LEFT JOIN res_zones z") && !ALERT_SQL.contains("sealed"), "no sealed text in the list");
        assert!(FIND_SQL.contains("res_findings f") && !FIND_SQL.contains("sealed"));
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    async fn fixture(db: &sea_orm::DatabaseConnection) -> DatabaseTransaction {
        let txn = db.begin().await.unwrap();
        let all: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("res_") || *t == "fin_replacement_links").collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", all.join(", "))).await.unwrap();
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        ensure_catalog(&txn).await.unwrap();
        txn
    }

    fn office() -> Scope {
        Scope { areas: vec![], allowed: None }
    }

    async fn people(txn: &DatabaseTransaction) -> Option<(Uuid, Uuid)> {
        let ids: Vec<Uuid> = txn.query_all(st("SELECT id FROM users WHERE is_active ORDER BY username LIMIT 2", vec![])).await.unwrap().iter().map(|r| r.try_get("", "id").unwrap()).collect();
        (ids.len() == 2).then(|| (ids[0], ids[1]))
    }

    async fn zone(txn: &DatabaseTransaction) -> Uuid {
        txn.query_one(st("SELECT id FROM res_zones WHERE source_id = 'z1'", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap()
    }

    fn new_def(zone_id: Uuid, min: Option<f64>, max: Option<f64>) -> DefinitionNew {
        DefinitionNew { zone_id, room_id: None, equipment_id: None, check_key: "leaks".into(), frequency_days: Some(7), method: "Walk the zone".into(), range_min: min, range_max: max, unit: Some("%".into()), responsible_user_id: None, next_due: None }
    }

    fn obs(kind: ResultKind, at: DateTime<Utc>) -> ObservationNew {
        ObservationNew { observed_at: at, result_kind: kind, passed: None, value: None, reason: None, note: String::new(), reporter: String::new(), finding_severity: None }
    }

    #[tokio::test]
    async fn the_catalogue_is_seeded_as_proposals_and_the_table_checks_refuse_bad_observations() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let n = count(&txn, "SELECT count(*) AS n FROM res_check_catalog WHERE proposed AND active", vec![]).await.unwrap();
        assert_eq!(n, SUGGESTED_CHECKS.len() as i64);
        let Some((a, _)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        let z = zone(&txn).await;
        let def = create_definition_in(&txn, a, &office(), &new_def(z, None, None)).await.unwrap();
        assert_eq!((def.range_min, def.range_max, def.unit.as_deref()), (None, None, Some("%")), "no range is made up");
        assert_eq!(def.next_due, None, "no first due date is made up");
        // The CHECKs hold even for rows that skip the API.
        for sql in [
            "INSERT INTO res_monitoring_observations (definition_id, observed_at, result_kind) VALUES ($1, now(), 'PassFail')",
            "INSERT INTO res_monitoring_observations (definition_id, observed_at, result_kind) VALUES ($1, now(), 'Numeric')",
            "INSERT INTO res_monitoring_observations (definition_id, observed_at, result_kind, reason) VALUES ($1, now(), 'NotAccessible', '  ')",
            "INSERT INTO res_monitoring_observations (definition_id, observed_at, result_kind) VALUES ($1, now(), 'NotApplicable')",
        ] {
            let sp = txn.begin().await.unwrap();
            assert!(sp.execute(st(sql, vec![def.id.into()])).await.is_err(), "{sql}");
            sp.rollback().await.ok();
        }
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn an_observation_moves_next_due_and_an_out_of_range_reading_opens_a_finding() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let Some((a, _)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        let (scope, now, z) = (office(), Utc::now(), zone(&txn).await);
        let def = create_definition_in(&txn, a, &scope, &new_def(z, Some(10.0), Some(20.0))).await.unwrap();
        // In range: the schedule moves on from the observed date, no finding.
        let at = now - Duration::days(2);
        let ok = observe_in(&txn, a, &scope, def.id, &ObservationNew { value: Some(15.0), ..obs(ResultKind::Numeric, at) }, now).await.unwrap();
        assert!(ok.finding_id.is_none());
        let moved = def_row(&txn, def.id).await.unwrap();
        let observed_day = manila_today(at);
        assert_eq!(moved.next_due, Some(observed_day + Duration::days(7)));
        assert_eq!(moved.last_evidence, Some(observed_day));
        // Out of range: a finding, High by default.
        let bad = observe_in(&txn, a, &scope, def.id, &ObservationNew { value: Some(25.0), note: "Wall is damaged".into(), ..obs(ResultKind::Numeric, now - Duration::days(1)) }, now).await.unwrap();
        let f = finding_row(&txn, bad.finding_id.expect("a finding")).await.unwrap();
        assert_eq!((f.severity, f.status), (FindingSeverity::High, FindingStatus::Open));
        assert!(bad.needs_review, "a note that mentions a defect is flagged for a person, nothing more");
        assert_eq!(count(&txn, "SELECT count(*) AS n FROM res_findings", vec![]).await.unwrap(), 1, "the note is never classified into a finding");
        // A person sets Critical; a failed pass/fail also opens one.
        let crit = observe_in(&txn, a, &scope, def.id, &ObservationNew { passed: Some(false), finding_severity: Some(FindingSeverity::Critical), ..obs(ResultKind::PassFail, now) }, now).await.unwrap();
        assert_eq!(finding_row(&txn, crit.finding_id.unwrap()).await.unwrap().severity, FindingSeverity::Critical);
        // Not accessible is not coverage: no new due date, no finding; it needs a reason.
        let before = def_row(&txn, def.id).await.unwrap().next_due;
        assert!(observe_in(&txn, a, &scope, def.id, &obs(ResultKind::NotAccessible, now), now).await.is_err());
        let na = observe_in(&txn, a, &scope, def.id, &ObservationNew { reason: Some("Door locked".into()), ..obs(ResultKind::NotAccessible, now) }, now).await.unwrap();
        assert!(na.finding_id.is_none());
        assert_eq!(def_row(&txn, def.id).await.unwrap().next_due, before);
        // No range entered: a reading can't fail; the future is refused.
        let free = create_definition_in(&txn, a, &scope, &new_def(z, None, None)).await.unwrap();
        assert!(observe_in(&txn, a, &scope, free.id, &ObservationNew { value: Some(1e6), ..obs(ResultKind::Numeric, now) }, now).await.unwrap().finding_id.is_none());
        assert!(observe_in(&txn, a, &scope, free.id, &obs(ResultKind::Observation, now + Duration::hours(1)), now).await.is_err());
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn findings_stay_open_until_a_different_person_verifies_the_resolution() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let Some((a, b)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        let scope = office();
        let f = create_finding_in(&txn, a, &scope, &FindingNew { zone_id: zone(&txn).await, room_id: None, equipment_id: None, observation_id: None, work_order_id: None, severity: FindingSeverity::Routine, description: "Stain on the ceiling".into() }).await.unwrap();
        let act = |version, note: &str| ActionRequest { version, note: note.into(), owner_user_id: None };
        assert!(finding_move_in(&txn, a, &scope, f.id, FindingStatus::Resolved, &act(f.version, " ")).await.is_err(), "a note is required");
        assert!(matches!(finding_move_in(&txn, a, &scope, f.id, FindingStatus::Resolved, &act(99, "Fixed")).await, Err(AppError::Conflict(_))));
        assert!(finding_move_in(&txn, a, &scope, f.id, FindingStatus::Verified, &act(f.version, "")).await.is_err(), "verify only after resolve");
        let r = finding_move_in(&txn, a, &scope, f.id, FindingStatus::Resolved, &act(f.version, "Resealed")).await.unwrap();
        assert!(finding_move_in(&txn, a, &scope, f.id, FindingStatus::Verified, &act(r.version, "")).await.is_err(), "not the resolver");
        let v = finding_move_in(&txn, b, &scope, f.id, FindingStatus::Verified, &act(r.version, "")).await.unwrap();
        assert_eq!(v.status, FindingStatus::Verified);
        assert_eq!(count(&txn, "SELECT count(*) AS n FROM res_findings WHERE resolution_sealed IS NOT NULL AND resolution_sealed::text NOT LIKE '%smv1:%'", vec![]).await.unwrap(), 0, "resolutions are sealed");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn acknowledging_does_not_resolve_and_verifying_needs_another_person_and_the_current_version() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let Some((a, b)) = people(&txn).await else { return txn.rollback().await.unwrap() };
        let scope = office();
        let f = create_finding_in(&txn, a, &scope, &FindingNew { zone_id: zone(&txn).await, room_id: None, equipment_id: None, observation_id: None, work_order_id: None, severity: FindingSeverity::Critical, description: "Live wire".into() }).await.unwrap();
        residential_alerts::sweep(&txn, Utc::now()).await.unwrap();
        let alert: Uuid = txn.query_one(st("SELECT id FROM res_alerts WHERE rule = 'Critical' AND entity_id = $1", vec![f.id.into()])).await.unwrap().expect("a Critical alert").try_get("", "id").unwrap();
        let open = alert_row(&txn, alert, Utc::now()).await.unwrap();
        assert_eq!((open.severity, open.lifecycle), (AlertSeverity::Critical, AlertLifecycle::Open));
        assert_eq!(open.escalation_due_at, escalation_due(open.opened_at, AlertSeverity::Critical), "15 minutes");
        let act = |version, note: &str| ActionRequest { version, note: note.into(), owner_user_id: None };
        let acked = alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Acknowledged, &act(open.version, "")).await.unwrap();
        assert_eq!(acked.lifecycle, AlertLifecycle::Acknowledged);
        assert!(acked.lifecycle.is_open() && acked.resolved_at.is_none(), "acknowledging never resolves");
        assert_eq!(count(&txn, "SELECT count(*) AS n FROM res_alerts a WHERE a.severity = 'Critical' AND a.lifecycle IN ('Open', 'Acknowledged', 'Assigned')", vec![]).await.unwrap(), 1, "still a Critical alert");
        // A stale version answers 409; an assignment needs an owner; a resolution needs a note.
        assert!(matches!(alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Assigned, &act(open.version, "")).await, Err(AppError::Conflict(_))));
        assert!(alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Assigned, &act(acked.version, "")).await.is_err());
        let owned = alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Assigned, &ActionRequest { version: acked.version, note: String::new(), owner_user_id: Some(b) }).await.unwrap();
        assert_eq!((owned.lifecycle, owned.owner_user_id), (AlertLifecycle::Assigned, Some(b)));
        assert!(alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Resolved, &act(owned.version, "")).await.is_err());
        let done = alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Resolved, &act(owned.version, "Isolated the circuit")).await.unwrap();
        assert!(alert_move_in(&txn, a, &scope, alert, AlertLifecycle::Verified, &act(done.version, "")).await.is_err(), "not the resolver");
        let verified = alert_move_in(&txn, b, &scope, alert, AlertLifecycle::Verified, &act(done.version, "")).await.unwrap();
        assert_eq!(verified.lifecycle, AlertLifecycle::Verified);
        // The history kept every step, with the note sealed.
        assert_eq!(count(&txn, &format!("SELECT count(*) AS n FROM res_alert_events WHERE alert_id = '{alert}'"), vec![]).await.unwrap(), 5);
        assert_eq!(count(&txn, "SELECT count(*) AS n FROM res_alert_events WHERE note_sealed IS NOT NULL AND note_sealed::text NOT LIKE '%smv1:%'", vec![]).await.unwrap(), 0);
        // The finding is still open, so the next sweep reopens the alert.
        let again = residential_alerts::sweep(&txn, Utc::now()).await.unwrap();
        assert_eq!(again.reopened, 1);
        assert_eq!(alert_row(&txn, alert, Utc::now()).await.unwrap().reopened_count, 1);
        // A hidden zone is a 404 for a zone-scoped person.
        let scoped = Scope { areas: vec![], allowed: Some(Default::default()) };
        assert!(matches!(alert_move_in(&txn, a, &scoped, alert, AlertLifecycle::Acknowledged, &act(2, "")).await, Err(AppError::NotFound(_))));
        assert!(in_reach(&txn, &office(), None).await.unwrap() && !in_reach(&txn, &scoped, None).await.unwrap());
        txn.rollback().await.unwrap();
    }
}
