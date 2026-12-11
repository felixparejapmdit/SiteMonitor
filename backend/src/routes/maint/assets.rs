//! Phase 4: preventive maintenance and specialized assets.
//!
//! Equipment stays in the shared registry (`assets`). A maintenance profile
//! adds the kind (pool, elevator, UPS, genset, water purification), service
//! and certificate dates and out-of-service status. Reading limits are
//! approved by a named qualified operator and versioned; each reading is
//! flagged against the limits in force when it was taken, never against
//! built-in "safe" values. Nothing here controls equipment. Preventive plans
//! generate each task once (by hand or hourly by the scheduler), keep missed
//! ones, and flag disruptive work that falls on a Quiet Day.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Utc};
use sea_orm::{ConnectionTrait, EntityTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::maintenance::*;
use shared::{Asset, Permission};
use uuid::Uuid;

use super::foundation::READERS;
use super::{count, exists, insert, need, need_any, notify, row, rows, st, today, update, update_where, Scope};
use crate::entities::prelude::Assets;
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/assets", get(list))
        .route("/maintenance/assets/{id}", get(card))
        .route("/maintenance/assets/{id}/profile", put(save_profile))
        .route("/maintenance/assets/{id}/limits", post(new_limits))
        .route("/maintenance/assets/{id}/readings", post(add_reading))
        .route("/maintenance/assets/{id}/services", post(add_service))
        .route("/maintenance/pm/plans", get(list_plans).post(create_plan))
        .route("/maintenance/pm/plans/{id}/end", post(end_plan))
        .route("/maintenance/pm/generate", post(generate))
        .route("/maintenance/pm/occurrences", get(list_occurrences))
        .route("/maintenance/pm/occurrences/{id}/done", post(done))
        .route("/maintenance/pm/occurrences/{id}/defer", post(defer))
}

async fn asset(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<Asset> {
    let a = Assets::find_by_id(id).one(db).await?.ok_or_else(|| AppError::not_found("equipment"))?;
    if !scope.sees(a.current_area_id) {
        return Err(AppError::not_found("equipment"));
    }
    crate::convert::asset(a).ok_or_else(|| crate::convert::unreadable("equipment"))
}

async fn profile(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Option<AssetProfile>> {
    row(db, "SELECT to_jsonb(x) AS j FROM maint_asset_profiles x WHERE asset_id = $1", vec![id.into()]).await
}

/// The newest approved limits (what the card shows and new readings use).
async fn current_limits(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Vec<ReadingLimit>> {
    rows(
        db,
        "SELECT to_jsonb(x) AS j FROM maint_reading_limits x WHERE asset_id = $1 AND version = (SELECT max(version) FROM maint_reading_limits WHERE asset_id = $1) ORDER BY parameter",
        vec![id.into()],
    )
    .await
}

/// The limits in force when a reading was taken: the newest set approved by
/// then. A reading encoded after a later approval is still checked against
/// the limits that applied at the time.
async fn limits_at(db: &impl ConnectionTrait, id: Uuid, at: DateTime<Utc>) -> AppResult<Vec<ReadingLimit>> {
    rows(
        db,
        "SELECT to_jsonb(x) AS j FROM maint_reading_limits x WHERE asset_id = $1 \
         AND version = (SELECT max(version) FROM maint_reading_limits WHERE asset_id = $1 AND approved_at <= $2) ORDER BY parameter",
        vec![id.into(), at.into()],
    )
    .await
}

async fn build_card(db: &impl ConnectionTrait, scope: &Scope, a: Asset, history: i64) -> AppResult<AssetCard> {
    let id = a.id;
    Ok(AssetCard {
        area_label: scope.label(a.current_area_id),
        profile: profile(db, id).await?,
        limits: current_limits(db, id).await?,
        readings: rows(db, "SELECT to_jsonb(x) AS j FROM maint_readings x WHERE asset_id = $1 ORDER BY taken_at DESC LIMIT $2", vec![id.into(), history.into()]).await?,
        services: rows(db, "SELECT to_jsonb(x) AS j FROM maint_service_records x WHERE asset_id = $1 ORDER BY on_date DESC, recorded_at DESC LIMIT $2", vec![id.into(), history.into()]).await?,
        asset: a,
    })
}

async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<AssetCard>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let all: Vec<Asset> = Assets::find().all(&state.db).await?.into_iter().filter_map(crate::convert::asset).filter(|a| !a.is_retired && scope.sees(a.current_area_id)).collect();
    let mut out = cards(&state.db, &scope, all, 3).await?;
    out.sort_by(|x, y| (x.profile.is_none(), x.asset.name.clone()).cmp(&(y.profile.is_none(), y.asset.name.clone())));
    Ok(Json(out))
}

/// `build_card` for many assets in four queries (not four per asset): the
/// profile, the newest approved limits, and the last `history` readings and
/// service records of each, in the same order as one card at a time.
async fn cards(db: &impl ConnectionTrait, scope: &Scope, assets: Vec<Asset>, history: i64) -> AppResult<Vec<AssetCard>> {
    let ids = json!(assets.iter().map(|a| a.id).collect::<Vec<_>>());
    let of = "x.asset_id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)";
    let mut profiles: HashMap<Uuid, AssetProfile> =
        rows::<AssetProfile>(db, &format!("SELECT to_jsonb(x) AS j FROM maint_asset_profiles x WHERE {of}"), vec![ids.clone().into()]).await?.into_iter().map(|p| (p.asset_id, p)).collect();
    let mut limits: HashMap<Uuid, Vec<ReadingLimit>> = HashMap::new();
    let newest = "x.version = (SELECT max(version) FROM maint_reading_limits m WHERE m.asset_id = x.asset_id)";
    for l in rows::<ReadingLimit>(db, &format!("SELECT to_jsonb(x) AS j FROM maint_reading_limits x WHERE {of} AND {newest} ORDER BY x.asset_id, x.parameter"), vec![ids.clone().into()]).await? {
        limits.entry(l.asset_id).or_default().push(l);
    }
    let mut readings: HashMap<Uuid, Vec<Reading>> = HashMap::new();
    let sql = format!(
        "SELECT j FROM (SELECT to_jsonb(x) AS j, x.asset_id, row_number() OVER (PARTITION BY x.asset_id ORDER BY x.taken_at DESC) AS n \
         FROM maint_readings x WHERE {of}) r WHERE n <= $2 ORDER BY asset_id, n"
    );
    for r in rows::<Reading>(db, &sql, vec![ids.clone().into(), history.into()]).await? {
        readings.entry(r.asset_id).or_default().push(r);
    }
    let mut services: HashMap<Uuid, Vec<ServiceRecord>> = HashMap::new();
    let sql = format!(
        "SELECT j FROM (SELECT to_jsonb(x) AS j, x.asset_id, row_number() OVER (PARTITION BY x.asset_id ORDER BY x.on_date DESC, x.recorded_at DESC) AS n \
         FROM maint_service_records x WHERE {of}) s WHERE n <= $2 ORDER BY asset_id, n"
    );
    for s in rows::<ServiceRecord>(db, &sql, vec![ids.into(), history.into()]).await? {
        services.entry(s.asset_id).or_default().push(s);
    }
    Ok(assets
        .into_iter()
        .map(|a| AssetCard {
            area_label: scope.label(a.current_area_id),
            profile: profiles.remove(&a.id),
            limits: limits.remove(&a.id).unwrap_or_default(),
            readings: readings.remove(&a.id).unwrap_or_default(),
            services: services.remove(&a.id).unwrap_or_default(),
            asset: a,
        })
        .collect())
}

async fn card(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<AssetCard>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let a = asset(&state.db, &scope, id).await?;
    Ok(Json(build_card(&state.db, &scope, a, 100).await?))
}

async fn save_profile(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(mut p): Json<AssetProfile>) -> AppResult<Json<AssetCard>> {
    need(&user, Permission::ManagePlans)?;
    let scope = Scope::load(&state.db, &user).await?;
    let a = asset(&state.db, &scope, id).await?;
    p.asset_id = id;
    if p.kind != AssetKind::Pool {
        p.indoor = false;
    }
    let txn = state.db.begin().await?;
    match profile(&txn, id).await? {
        Some(old) => {
            if old.version != p.version {
                return Err(AppError::Conflict("This profile was changed by someone else. Reload it and try again.".into()));
            }
            // Out-of-service status and certificates only change through their own records.
            p.out_of_service = old.out_of_service;
            p.out_of_service_reason = old.out_of_service_reason.clone();
            p.certificate_no = old.certificate_no.clone();
            p.certificate_expiry = old.certificate_expiry;
            let expect = p.version;
            p.version += 1;
            update_where(&txn, "maint_asset_profiles", "asset_id", id, &p, expect).await?;
        }
        None => {
            p.version = 0;
            p.out_of_service = false;
            p.out_of_service_reason.clear();
            insert(&txn, "maint_asset_profiles", &p).await?;
        }
    }
    let out = build_card(&txn, &scope, a, 100).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct LimitInput {
    parameter: String,
    #[serde(default)]
    unit: String,
    #[serde(default)]
    min: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
}

#[derive(Deserialize)]
struct LimitsRequest {
    approved_by_name: String,
    limits: Vec<LimitInput>,
}

/// A new approved set of limits; it applies to readings taken from now on.
/// The person who approved them (a qualified operator) is named.
async fn new_limits(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<LimitsRequest>) -> AppResult<Json<AssetCard>> {
    need(&user, Permission::ManagePlans)?;
    let scope = Scope::load(&state.db, &user).await?;
    let a = asset(&state.db, &scope, id).await?;
    if req.approved_by_name.trim().is_empty() {
        return Err(AppError::bad("Name the qualified operator who approved these limits."));
    }
    let limits: Vec<&LimitInput> = req.limits.iter().filter(|l| !l.parameter.trim().is_empty()).collect();
    if limits.is_empty() {
        return Err(AppError::bad("Add at least one parameter."));
    }
    let mut names = std::collections::HashSet::new();
    for l in &limits {
        if !names.insert(l.parameter.trim().to_lowercase()) {
            return Err(AppError::bad(format!("{} appears twice.", l.parameter.trim())));
        }
        if l.min.is_none() && l.max.is_none() {
            return Err(AppError::bad(format!("Give {} a minimum, a maximum, or both.", l.parameter.trim())));
        }
        if l.min.is_some_and(|v| !v.is_finite()) || l.max.is_some_and(|v| !v.is_finite()) {
            return Err(AppError::bad(format!("{}: the limits must be numbers.", l.parameter.trim())));
        }
        if let (Some(lo), Some(hi)) = (l.min, l.max) {
            if lo > hi {
                return Err(AppError::bad(format!("{}: the minimum is above the maximum.", l.parameter.trim())));
            }
        }
    }
    let txn = state.db.begin().await?;
    let version = count(&txn, "SELECT COALESCE(max(version), 0)::bigint AS n FROM maint_reading_limits WHERE asset_id = $1", vec![id.into()]).await? as i32 + 1;
    let now = Utc::now();
    for l in limits {
        let lim = ReadingLimit {
            id: Uuid::new_v4(),
            asset_id: id,
            parameter: l.parameter.trim().into(),
            unit: l.unit.trim().into(),
            min: l.min,
            max: l.max,
            version,
            approved_by_name: req.approved_by_name.trim().into(),
            approved_at: now,
            recorded_by: Some(user.0.id),
        };
        insert(&txn, "maint_reading_limits", &lim).await?;
    }
    let out = build_card(&txn, &scope, a, 100).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct ReadingRequest {
    taken_at: DateTime<Utc>,
    operator_name: String,
    #[serde(default)]
    operator_worker_id: Option<Uuid>,
    #[serde(default)]
    form_serial: String,
    values: Value,
    #[serde(default)]
    observations: String,
    #[serde(default)]
    chemical_additions: String,
    #[serde(default)]
    retest_of: Option<Uuid>,
}

/// A reading as written on the paper log: measured values (numbers) and
/// observation checks (short text such as OK, Not OK, N/A). Numbers outside
/// the limits in force when it was taken are flagged for a retest and
/// follow-up, never corrected.
async fn add_reading(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReadingRequest>) -> AppResult<Json<Reading>> {
    need(&user, Permission::RecordReadings)?;
    let scope = Scope::load(&state.db, &user).await?;
    asset(&state.db, &scope, id).await?;
    if req.operator_name.trim().is_empty() {
        return Err(AppError::bad("Record the operator who took the reading."));
    }
    if req.taken_at > Utc::now() + Duration::minutes(5) {
        return Err(AppError::bad("A reading can't be in the future."));
    }
    let Some(values) = req.values.as_object() else { return Err(AppError::bad("Readings are parameter: value pairs.")) };
    for (k, v) in values {
        let ok = match v {
            Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
            Value::String(t) => !t.trim().is_empty() && t.chars().count() <= 120,
            _ => false,
        };
        if !ok || k.trim().is_empty() || k.chars().count() > 80 {
            return Err(AppError::bad(format!("{k}: a reading is a number, or a short check result such as OK or Not OK.")));
        }
    }
    if values.is_empty() && req.observations.trim().is_empty() {
        return Err(AppError::bad("Record at least one value or observation."));
    }
    if let Some(w) = req.operator_worker_id {
        if !exists(&state.db, "workers", w).await? {
            return Err(AppError::bad("Pick the operator from Personnel, or type the name."));
        }
    }
    if let Some(r) = req.retest_of {
        if count(&state.db, "SELECT count(*) AS n FROM maint_readings WHERE id = $1 AND asset_id = $2", vec![r.into(), id.into()]).await? == 0 {
            return Err(AppError::bad("The retest must follow a reading of the same equipment."));
        }
    }
    let limits = limits_at(&state.db, id, req.taken_at).await?;
    // Text is never checked against the limits, so it would always pass.
    if let Some(l) = limits.iter().find(|l| values.get(&l.parameter).is_some_and(|v| !v.is_number())) {
        return Err(AppError::bad(format!("{}: it has approved limits; record it as a number.", l.parameter)));
    }
    let r = Reading {
        id: Uuid::new_v4(),
        asset_id: id,
        taken_at: req.taken_at,
        operator_name: req.operator_name.trim().into(),
        operator_worker_id: req.operator_worker_id,
        form_serial: req.form_serial.trim().to_uppercase(),
        out_of_limit: out_of_limits(&req.values, &limits),
        limits_version: limits.first().map(|l| l.version).unwrap_or(0),
        values: req.values,
        observations: req.observations.trim().into(),
        chemical_additions: req.chemical_additions.trim().into(),
        retest_of: req.retest_of,
        recorded_by: Some(user.0.id),
        recorded_at: Utc::now(),
    };
    insert(&state.db, "maint_readings", &r).await?;
    notify(&state).await;
    Ok(Json(r))
}

/// Service, inspection, breakdown, return to service or a certificate. A
/// breakdown takes the equipment out of service; only a return to service
/// with a named authorizer puts it back.
async fn add_service(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(mut s): Json<ServiceRecord>) -> AppResult<Json<AssetCard>> {
    need(&user, Permission::RecordReadings)?;
    let scope = Scope::load(&state.db, &user).await?;
    let a = asset(&state.db, &scope, id).await?;
    if s.description.trim().is_empty() {
        return Err(AppError::bad("Describe what was done or found."));
    }
    if s.on_date > today() {
        return Err(AppError::bad("The date can't be in the future."));
    }
    if s.kind == ServiceKind::ReturnToService && s.authorized_by_name.trim().is_empty() {
        return Err(AppError::bad("Name the person who authorized the return to service."));
    }
    let txn = state.db.begin().await?;
    let mut p = profile(&txn, id).await?.ok_or_else(|| AppError::bad("Set up this equipment's maintenance profile first."))?;
    s.id = Uuid::new_v4();
    s.asset_id = id;
    s.recorded_by = Some(user.0.id);
    s.recorded_at = Utc::now();
    insert(&txn, "maint_service_records", &s).await?;
    let expect = p.version;
    match s.kind {
        ServiceKind::Breakdown => {
            p.out_of_service = true;
            p.out_of_service_reason = s.description.trim().into();
        }
        ServiceKind::ReturnToService => {
            p.out_of_service = false;
            p.out_of_service_reason.clear();
        }
        ServiceKind::Certificate => {
            if !s.certificate_no.trim().is_empty() {
                p.certificate_no = s.certificate_no.trim().into();
            }
            p.certificate_expiry = s.certificate_expiry.or(p.certificate_expiry);
        }
        _ => {}
    }
    if s.next_service_due.is_some() {
        p.next_service_due = s.next_service_due;
    }
    p.version += 1;
    update_where(&txn, "maint_asset_profiles", "asset_id", id, &p, expect).await?;
    let out = build_card(&txn, &scope, a, 100).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ preventive plans

async fn list_plans(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<PmPlan>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let all: Vec<PmPlan> = rows(&state.db, "SELECT to_jsonb(x) AS j FROM maint_pm_plans x ORDER BY created_at DESC", vec![]).await?;
    Ok(Json(all.into_iter().filter(|p| scope.sees(p.area_id)).collect()))
}

async fn create_plan(State(state): State<AppState>, user: CurrentUser, Json(mut p): Json<PmPlan>) -> AppResult<Json<PmPlan>> {
    need(&user, Permission::ManagePlans)?;
    let scope = Scope::load(&state.db, &user).await?;
    scope.writable(p.area_id)?;
    if p.title.trim().is_empty() || p.every_days < 1 || p.window_days < 0 {
        return Err(AppError::bad("A plan needs a title, how often (days) and a window of zero or more days."));
    }
    if p.every_days > 3660 {
        return Err(AppError::bad("Use at most ten years between occurrences."));
    }
    if p.window_days > p.every_days.min(366) {
        return Err(AppError::bad("The window can't be longer than the time between tasks (or a year)."));
    }
    if let Some(a) = p.asset_id {
        asset(&state.db, &scope, a).await?;
    }
    p.id = Uuid::new_v4();
    p.title = p.title.trim().into();
    p.ended_on = None;
    p.approved_by = Some(user.0.id);
    p.created_by = Some(user.0.id);
    p.created_at = Utc::now();
    insert(&state.db, "maint_pm_plans", &p).await?;
    notify(&state).await;
    Ok(Json(p))
}

#[derive(Deserialize)]
struct EndPlan {
    ended_on: NaiveDate,
}

/// Ends a plan going forward: tasks up to the end stay (done, missed or due);
/// tasks generated for later days that nobody did are removed, so they never
/// turn into missed work.
async fn end_plan(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<EndPlan>) -> AppResult<Json<PmPlan>> {
    need(&user, Permission::ManagePlans)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut p: PmPlan = row(&txn, "SELECT to_jsonb(x) AS j FROM maint_pm_plans x WHERE id = $1 FOR UPDATE", vec![id.into()])
        .await?
        .filter(|p: &PmPlan| scope.sees(p.area_id))
        .ok_or_else(|| AppError::not_found("plan"))?;
    if req.ended_on < p.starts_on {
        return Err(AppError::bad("A plan can't end before it starts."));
    }
    p.ended_on = Some(req.ended_on);
    update(&txn, "maint_pm_plans", &p, None).await?;
    txn.execute(st(
        "DELETE FROM maint_pm_occurrences WHERE plan_id = $1 AND due_on > $2::date AND status IN ('Due', 'Deferred')",
        vec![id.into(), req.ended_on.to_string().into()],
    ))
    .await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(p))
}

#[derive(Deserialize)]
struct Range {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

/// Quiet Days are the owner's booked occasions: disruptive work on those days
/// is flagged for a new date (emergencies are handled outside plans).
async fn quiet_days(db: &impl ConnectionTrait) -> AppResult<Vec<(DateTime<Utc>, DateTime<Utc>)>> {
    Ok(db
        .query_all(st("SELECT start_time, end_time FROM estate_agenda_items WHERE event_type = 'VipSpecialOccasion'", vec![]))
        .await?
        .into_iter()
        .filter_map(|r| Some((r.try_get("", "start_time").ok()?, r.try_get("", "end_time").ok()?)))
        .collect())
}

fn on_quiet_day(day: NaiveDate, quiet: &[(DateTime<Utc>, DateTime<Utc>)]) -> bool {
    let start = Local.from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map(|t| t.with_timezone(&Utc));
    let Some(start) = start else { return false };
    let end = start + Duration::days(1);
    quiet.iter().any(|(s, e)| *s < end && *e > start)
}

/// Creates each plan's tasks in a period exactly once (unique key per plan
/// and day). `scope` limits it to what a person may plan; the scheduler passes
/// None and covers every plan. Returns (created, created on a Quiet Day).
pub(crate) async fn generate_all<C: ConnectionTrait + TransactionTrait>(db: &C, scope: Option<&Scope>, from: NaiveDate, to: NaiveDate) -> AppResult<(u64, u64)> {
    let plans: Vec<PmPlan> = rows(db, "SELECT to_jsonb(x) AS j FROM maint_pm_plans x", vec![]).await?;
    let quiet = quiet_days(db).await?;
    let txn = db.begin().await?;
    let (mut created, mut conflicts) = (0u64, 0u64);
    for p in plans.iter().filter(|p| scope.is_none_or(|s| s.sees(p.area_id))) {
        for day in p.due_dates(from, to) {
            let conflict = p.disruptive && on_quiet_day(day, &quiet);
            let o = PmOccurrence {
                id: Uuid::new_v4(),
                plan_id: p.id,
                occurrence_key: format!("{}:{}", p.id, day),
                due_on: day,
                window_end: day + Duration::days(p.window_days as i64),
                status: PmStatus::Due,
                quiet_day_conflict: conflict,
                done_at: None,
                done_by_worker_id: None,
                notes: String::new(),
                tasks: String::new(),
                exceptions: String::new(),
                verified_by_name: String::new(),
                recorded_by: None,
            };
            let j = serde_json::to_value(&o).map_err(super::internal)?;
            let n = txn
                .execute(st(
                    "INSERT INTO maint_pm_occurrences SELECT * FROM jsonb_populate_record(NULL::maint_pm_occurrences, $1) ON CONFLICT (occurrence_key) DO NOTHING",
                    vec![j.clone().into()],
                ))
                .await?
                .rows_affected();
            created += n;
            if n > 0 { super::classification::register(&txn, "maint_pm_occurrences", &j).await?; }
            if n > 0 && conflict {
                conflicts += 1;
            }
        }
    }
    txn.commit().await?;
    Ok((created, conflicts))
}

/// Generates each plan's tasks once (unique key per plan and day).
async fn generate(State(state): State<AppState>, user: CurrentUser, Json(req): Json<Range>) -> AppResult<Json<Value>> {
    need(&user, Permission::ManagePlans)?;
    let scope = Scope::load(&state.db, &user).await?;
    let from = req.from.unwrap_or_else(today);
    let to = req.to.unwrap_or(from + Duration::days(30));
    if to < from || (to - from).num_days() > 366 {
        return Err(AppError::bad("Generate up to a year at a time."));
    }
    let (created, conflicts) = generate_all(&state.db, Some(&scope), from, to).await?;
    notify(&state).await;
    Ok(Json(json!({ "created": created, "quiet_day_conflicts": conflicts })))
}

/// Past their window and not done: recorded as missed, and kept. A deferred
/// task is missed once its new date passes.
pub(crate) async fn mark_missed(db: &impl ConnectionTrait) -> AppResult<u64> {
    Ok(db
        .execute(st("UPDATE maint_pm_occurrences SET status = 'Missed' WHERE status IN ('Due', 'Deferred') AND window_end < $1::date", vec![today().to_string().into()]))
        .await?
        .rows_affected())
}

/// A task as it stands on `day`: due or deferred past its window is missed,
/// and disruptive work is flagged against the Quiet Days booked now (a
/// deferred task on its new date), including ones booked after it was generated.
fn as_of(mut o: PmOccurrence, disruptive: bool, quiet: &[(DateTime<Utc>, DateTime<Utc>)], day: NaiveDate) -> PmOccurrence {
    if matches!(o.status, PmStatus::Due | PmStatus::Deferred) && o.window_end < day {
        o.status = PmStatus::Missed;
    }
    if matches!(o.status, PmStatus::Due | PmStatus::Deferred) {
        let on = if o.status == PmStatus::Deferred { o.window_end } else { o.due_on };
        o.quiet_day_conflict = disruptive && on_quiet_day(on, quiet);
    }
    o
}

#[derive(Deserialize)]
struct PlannedTask {
    o: PmOccurrence,
    disruptive: bool,
}

/// Stores what the task list shows (missed tasks, Quiet Day flags), so reading
/// the list writes nothing. The scheduler runs it every 5 minutes. Returns
/// the tasks changed.
pub(crate) async fn refresh_tasks(db: &impl ConnectionTrait) -> AppResult<u64> {
    let missed = mark_missed(db).await?;
    let open: Vec<PlannedTask> = rows(
        db,
        "SELECT jsonb_build_object('o', to_jsonb(x), 'disruptive', p.disruptive) AS j \
         FROM maint_pm_occurrences x JOIN maint_pm_plans p ON p.id = x.plan_id WHERE x.status IN ('Due', 'Deferred')",
        vec![],
    )
    .await?;
    let (quiet, day) = (quiet_days(db).await?, today());
    let changed: Vec<Value> = open
        .into_iter()
        .filter_map(|t| {
            let was = t.o.quiet_day_conflict;
            let now = as_of(t.o, t.disruptive, &quiet, day);
            (now.quiet_day_conflict != was).then(|| json!({ "id": now.id, "c": now.quiet_day_conflict }))
        })
        .collect();
    if changed.is_empty() {
        return Ok(missed);
    }
    let flagged = db
        .execute(st(
            "UPDATE maint_pm_occurrences o SET quiet_day_conflict = v.c FROM jsonb_to_recordset($1::jsonb) AS v(id uuid, c boolean) WHERE o.id = v.id",
            vec![json!(changed).into()],
        ))
        .await?
        .rows_affected();
    Ok(missed + flagged)
}

async fn list_occurrences(State(state): State<AppState>, user: CurrentUser, Query(q): Query<Range>) -> AppResult<Json<Vec<PmOccurrence>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let day = today();
    let from = q.from.unwrap_or_else(|| day - Duration::days(30));
    let to = q.to.unwrap_or_else(|| day + Duration::days(30));
    // Open tasks due before the range stay listed, so they can still be done.
    let found: Vec<PlannedTask> = rows(
        &state.db,
        "SELECT jsonb_build_object('o', to_jsonb(x), 'disruptive', p.disruptive) AS j FROM maint_pm_occurrences x JOIN maint_pm_plans p ON p.id = x.plan_id \
         WHERE (x.due_on BETWEEN $1::date AND $2::date OR (x.status IN ('Due', 'Deferred', 'Missed') AND x.due_on < $1::date)) \
         AND ($3::jsonb IS NULL OR p.area_id IN (SELECT jsonb_array_elements_text($3::jsonb)::uuid)) ORDER BY x.due_on",
        vec![from.to_string().into(), to.to_string().into(), scope.sql()],
    )
    .await?;
    let quiet = quiet_days(&state.db).await?;
    Ok(Json(found.into_iter().map(|t| as_of(t.o, t.disruptive, &quiet, day)).collect()))
}

async fn occurrence_for(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<(PmOccurrence, PmPlan)> {
    let o: PmOccurrence = row(db, "SELECT to_jsonb(x) AS j FROM maint_pm_occurrences x WHERE id = $1 FOR UPDATE", vec![id.into()]).await?.ok_or_else(|| AppError::not_found("task"))?;
    let p: PmPlan = row(db, "SELECT to_jsonb(x) AS j FROM maint_pm_plans x WHERE id = $1", vec![o.plan_id.into()]).await?.ok_or_else(|| AppError::not_found("plan"))?;
    if !scope.sees(p.area_id) {
        return Err(AppError::not_found("task"));
    }
    Ok((o, p))
}

fn append(notes: &str, more: &str) -> String {
    match (notes.trim(), more.trim()) {
        ("", m) => m.into(),
        (n, "") => n.into(),
        (n, m) => format!("{n}\n{m}"),
    }
}

#[derive(Deserialize)]
struct DoneRequest {
    done_by_worker_id: Uuid,
    #[serde(default)]
    done_at: Option<DateTime<Utc>>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    tasks: String,
    #[serde(default)]
    exceptions: String,
    #[serde(default)]
    verified_by_name: String,
}

/// Done (SM-F11): by whom and when, the tasks done, exceptions found and who
/// verified it. A missed or deferred task can still be recorded as done late;
/// it keeps its real date, and earlier notes (such as the deferral reason) stay.
async fn done(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DoneRequest>) -> AppResult<Json<PmOccurrence>> {
    need(&user, Permission::RecordReadings)?;
    let scope = Scope::load(&state.db, &user).await?;
    if !exists(&state.db, "workers", req.done_by_worker_id).await? {
        return Err(AppError::bad("Pick who did it from Personnel."));
    }
    let at = req.done_at.unwrap_or_else(Utc::now);
    if at > Utc::now() + Duration::minutes(5) {
        return Err(AppError::bad("It can't be done in the future."));
    }
    let txn = state.db.begin().await?;
    let (mut o, _) = occurrence_for(&txn, &scope, id).await?;
    if o.status == PmStatus::Done {
        return Err(AppError::Conflict("This task is already recorded as done.".into()));
    }
    o.status = PmStatus::Done;
    o.done_at = Some(at);
    o.done_by_worker_id = Some(req.done_by_worker_id);
    o.notes = append(&o.notes, &req.notes);
    o.tasks = req.tasks.trim().into();
    o.exceptions = req.exceptions.trim().into();
    o.verified_by_name = req.verified_by_name.trim().into();
    o.recorded_by = Some(user.0.id);
    update(&txn, "maint_pm_occurrences", &o, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(o))
}

#[derive(Deserialize)]
struct DeferRequest {
    reason: String,
    to: Option<NaiveDate>,
}

/// Moves a due task to a new date, with the reason. It stays tracked: if it
/// isn't done by the new date, it is missed.
async fn defer(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DeferRequest>) -> AppResult<Json<PmOccurrence>> {
    need(&user, Permission::ManagePlans)?;
    let scope = Scope::load(&state.db, &user).await?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why it is deferred."));
    }
    let to = req.to.ok_or_else(|| AppError::bad("Pick the new date."))?;
    if to < today() {
        return Err(AppError::bad("The new date can't be in the past."));
    }
    let txn = state.db.begin().await?;
    let (mut o, plan) = occurrence_for(&txn, &scope, id).await?;
    // Past its window it is missed, even before the scheduler stores that.
    if o.status != PmStatus::Due || o.window_end < today() {
        return Err(AppError::bad("Only a task that is due can be deferred."));
    }
    if to < o.due_on || to > o.due_on + Duration::days(366) {
        return Err(AppError::bad("The new date must be after the due date and within a year."));
    }
    o.status = PmStatus::Deferred;
    o.window_end = to;
    o.quiet_day_conflict = plan.disruptive && on_quiet_day(to, &quiet_days(&txn).await?);
    o.notes = append(&o.notes, &format!("Deferred to {to}: {}", req.reason.trim()));
    o.recorded_by = Some(user.0.id);
    update(&txn, "maint_pm_occurrences", &o, None).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(o))
}
