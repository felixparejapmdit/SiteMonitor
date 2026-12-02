//! SM-F03 zone consolidation: for a zone and period, the forms expected,
//! received and missing, the concern references from those inspections and
//! the zone's open risks. The zone monitor checks it, writes the unresolved
//! risks and the endorsement, and the office records when it was submitted;
//! the counts and references are frozen with it.

use std::collections::HashSet;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sea_orm::ConnectionTrait;
use serde::Deserialize;
use serde_json::Value;
use shared::maintenance::*;
use shared::Permission;
use uuid::Uuid;

use super::alerts::local_start;
use super::concerns::concern_for;
use super::foundation::READERS;
use super::{exists, insert, need_any, notify, rows, st, today, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/consolidation", get(summary))
        .route("/maintenance/consolidations", get(list).post(create))
}

#[derive(Deserialize)]
struct Period {
    area_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
}

fn check_period(from: NaiveDate, to: NaiveDate) -> AppResult<()> {
    if to < from || (to - from).num_days() > 31 {
        return Err(AppError::bad("Pick a period of up to a month."));
    }
    if from > today() {
        return Err(AppError::bad("A consolidation covers days that have started."));
    }
    Ok(())
}

fn defect_ref(c: &Concern) -> DefectRef {
    DefectRef { issue_id: c.id, title: c.title.clone(), f02_serial: c.detail.f02_serial.clone(), priority: c.detail.priority, status: c.detail.status }
}

fn id_of(v: &Value) -> Option<Uuid> {
    v.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

/// The register's picture of a zone (and everything inside it) for a period.
async fn build(db: &impl ConnectionTrait, scope: &Scope, area: Uuid, from: NaiveDate, to: NaiveDate) -> AppResult<ConsolidationSummary> {
    let within = scope.subtree(area);
    let occ: Vec<Value> = db
        .query_all(st(
            "SELECT jsonb_build_object('id', o.id, 'area', o.area_id, 'due', o.due_on, 'status', o.status, \
               'serial', (SELECT f.serial FROM maint_forms f WHERE f.occurrence_id = o.id AND f.status <> 'Void' ORDER BY f.issued_at DESC LIMIT 1)) AS j \
             FROM maint_occurrences o WHERE o.due_on BETWEEN $1::date AND $2::date AND o.status <> 'Excepted' ORDER BY o.due_on",
            vec![from.to_string().into(), to.to_string().into()],
        ))
        .await?
        .into_iter()
        .filter_map(|r| r.try_get::<Value>("", "j").ok())
        .filter(|o| id_of(&o["area"]).is_some_and(|a| within.contains(&a) && scope.sees(a)))
        .collect();
    let mut s = ConsolidationSummary { area_label: scope.label(area), ..Default::default() };
    let mut ids = vec![];
    for o in &occ {
        let status = o["status"].as_str().unwrap_or("");
        let due = o["due"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        s.expected += 1;
        if matches!(status, "Returned" | "Encoded") {
            s.received += 1;
        } else if status == "Missing" || due.is_some_and(|d| d < today()) {
            s.missing += 1;
        }
        s.forms.push(ConsolidationForm {
            serial: o["serial"].as_str().unwrap_or("(no form issued)").to_string(),
            due_on: due,
            status: status.to_string(),
            area_label: scope.label(id_of(&o["area"]).unwrap_or_default()),
        });
        ids.extend(id_of(&o["id"]));
    }
    // Concerns raised from these inspections, and slips recorded in the zone during the period.
    let mut seen = HashSet::new();
    let linked: Vec<Uuid> = db
        .query_all(st(
            "SELECT DISTINCT a.issue_id FROM maint_inspection_answers a JOIN maint_inspections i ON i.id = a.inspection_id \
             WHERE a.issue_id IS NOT NULL AND i.occurrence_id IN (SELECT jsonb_array_elements_text($1)::uuid)",
            vec![serde_json::json!(ids).into()],
        ))
        .await?
        .into_iter()
        .filter_map(|r| r.try_get::<Uuid>("", "issue_id").ok())
        .collect();
    for id in linked {
        if seen.insert(id) {
            if let Ok(c) = concern_for(db, scope, id).await {
                s.defect_refs.push(defect_ref(&c));
            }
        }
    }
    let recorded: Vec<Value> = db
        .query_all(st(
            "SELECT jsonb_build_object('id', d.issue_id, 'area', a.area_id) AS j FROM maint_concern_details d JOIN decision_alerts a ON a.id = d.issue_id \
             WHERE d.encoded_at >= $1 AND d.encoded_at < $2",
            vec![local_start(from).into(), local_start(to + Duration::days(1)).into()],
        ))
        .await?
        .into_iter()
        .filter_map(|r| r.try_get::<Value>("", "j").ok())
        .collect();
    for r in recorded {
        let (Some(id), Some(a)) = (id_of(&r["id"]), id_of(&r["area"])) else { continue };
        if within.contains(&a) && seen.insert(id) {
            if let Ok(c) = concern_for(db, scope, id).await {
                s.defect_refs.push(defect_ref(&c));
            }
        }
    }
    // Open P1 and P2 concerns anywhere in the zone: the risks to carry forward.
    let open: Vec<Value> = db
        .query_all(st(
            "SELECT jsonb_build_object('id', d.issue_id, 'area', a.area_id) AS j FROM maint_concern_details d JOIN decision_alerts a ON a.id = d.issue_id \
             WHERE d.status NOT IN ('Closed', 'Cancelled') AND d.priority IN ('P1', 'P2')",
            vec![],
        ))
        .await?
        .into_iter()
        .filter_map(|r| r.try_get::<Value>("", "j").ok())
        .collect();
    for r in open {
        let (Some(id), Some(a)) = (id_of(&r["id"]), id_of(&r["area"])) else { continue };
        if within.contains(&a) {
            if let Ok(c) = concern_for(db, scope, id).await {
                s.open_risks.push(defect_ref(&c));
            }
        }
    }
    Ok(s)
}

async fn summary(State(state): State<AppState>, user: CurrentUser, Query(p): Query<Period>) -> AppResult<Json<ConsolidationSummary>> {
    need_any(&user, READERS)?;
    check_period(p.from, p.to)?;
    let scope = Scope::load(&state.db, &user).await?;
    if !scope.sees(p.area_id) {
        return Err(AppError::not_found("zone"));
    }
    Ok(Json(build(&state.db, &scope, p.area_id, p.from, p.to).await?))
}

#[derive(Deserialize)]
struct ListQuery {
    area_id: Option<Uuid>,
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Consolidation>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    // Zones are filtered before the limit, so a zone's older records stay listed.
    let allowed = scope.allowed.as_ref().map(|a| serde_json::json!(a));
    let all: Vec<Consolidation> = rows(
        &state.db,
        "SELECT to_jsonb(x) AS j FROM maint_consolidations x WHERE ($1::uuid IS NULL OR area_id = $1) \
         AND ($2::jsonb IS NULL OR area_id IN (SELECT jsonb_array_elements_text($2)::uuid)) ORDER BY period_from DESC, submitted_at DESC LIMIT 300",
        vec![q.area_id.into(), allowed.into()],
    )
    .await?;
    Ok(Json(all.into_iter().filter(|c| scope.sees(c.area_id) && q.area_id.is_none_or(|a| a == c.area_id)).collect()))
}

#[derive(Deserialize)]
struct NewConsolidation {
    area_id: Uuid,
    period_from: NaiveDate,
    period_to: NaiveDate,
    zone_monitor_name: String,
    #[serde(default)]
    zone_monitor_worker_id: Option<Uuid>,
    #[serde(default)]
    unresolved_risks: String,
    #[serde(default)]
    endorsement: String,
    submitted_at: DateTime<Utc>,
}

/// Records the SM-F03 the zone monitor signed and submitted. The counts and
/// references are worked out from the register now and frozen with it.
async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<NewConsolidation>) -> AppResult<Json<Consolidation>> {
    need_any(&user, &[Permission::ReviewInspections, Permission::IssueForms])?;
    check_period(req.period_from, req.period_to)?;
    let scope = Scope::load(&state.db, &user).await?;
    scope.writable(req.area_id)?;
    if req.zone_monitor_name.trim().is_empty() {
        return Err(AppError::bad("Name the zone monitor who signed it."));
    }
    if req.submitted_at > Utc::now() + Duration::minutes(5) {
        return Err(AppError::bad("The submission time can't be in the future."));
    }
    if let Some(w) = req.zone_monitor_worker_id {
        if !exists(&state.db, "workers", w).await? {
            return Err(AppError::bad("Pick the zone monitor from Personnel, or type the name."));
        }
    }
    let s = build(&state.db, &scope, req.area_id, req.period_from, req.period_to).await?;
    let c = Consolidation {
        id: Uuid::new_v4(),
        area_id: req.area_id,
        period_from: req.period_from,
        period_to: req.period_to,
        zone_monitor_name: req.zone_monitor_name.trim().into(),
        zone_monitor_worker_id: req.zone_monitor_worker_id,
        expected: s.expected,
        received: s.received,
        missing: s.missing,
        forms: s.forms,
        defect_refs: s.defect_refs,
        unresolved_risks: req.unresolved_risks.trim().into(),
        endorsement: req.endorsement.trim().into(),
        submitted_at: req.submitted_at,
        recorded_by: Some(user.0.id),
        recorded_at: Utc::now(),
    };
    insert(&state.db, "maint_consolidations", &c).await?;
    notify(&state).await;
    Ok(Json(c))
}
