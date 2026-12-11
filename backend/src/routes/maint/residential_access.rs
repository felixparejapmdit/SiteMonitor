//! Phase 12A: access permissions for Residential work. A request names a work order or a whole zone; a person
//! records the guard's answer; a manager can revoke an approval. An approval is a record of what the guard said,
//! never proof that anyone entered. Native work can start only under a current approval (`has_current_access`).
//! Imported requests stay read-only history. Names are sealed and shown only with ManageResidential.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, DurationRound, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential_assets::*;
use shared::residential_work::WorkLifecycle;
use shared::Permission;
use uuid::Uuid;

use super::residential::{audit, plain, require_reach, seal_text, writable_zone, zone_filter, VISIBLE};
use super::residential_work::changed;
use super::{need, notify, row, rows, st, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/access-requests", get(list).post(create))
        .route("/maintenance/residential/access-requests/{id}/respond", post(respond))
        .route("/maintenance/residential/access-requests/{id}/revoke", post(revoke))
}

/// A request's zone is its own (a zone permission, or the zone of its work order) or that of the order an imported one names.
const FROM: &str = "res_access_requests r LEFT JOIN res_work_orders o ON o.id = r.work_order_id LEFT JOIN res_zones z ON z.id = COALESCE(r.zone_id, o.zone_id) LEFT JOIN res_people g ON g.id = r.guard_id";

/// The state of a request at `$2` (the SQL twin of `AccessTerms::state`; a DB test holds them together).
pub(crate) const STATE_SQL: &str = "CASE WHEN r.origin = 'import' THEN 'Imported' WHEN r.revoked_at IS NOT NULL THEN 'Revoked' WHEN r.decision = 'Pending' THEN 'Pending' \
    WHEN r.decision = 'Denied' THEN 'Denied' WHEN (r.expires_at IS NOT NULL AND r.expires_at <= $2) OR (r.window_end IS NOT NULL AND r.window_end < $2) THEN 'Expired' \
    WHEN r.window_start IS NOT NULL AND r.window_start > $2 THEN 'Scheduled' ELSE 'Current' END";

fn cols() -> String {
    format!(
        "jsonb_build_object('id', r.id, 'origin', r.origin, 'scope', r.scope, 'state', {STATE_SQL}, 'imported_approved', CASE WHEN r.origin = 'import' THEN r.approved END, \
         'work_order_id', r.work_order_id, 'zone_id', z.id, 'zone_name', z.name, 'guard', COALESCE(g.name_sealed, r.requested_guard_sealed), 'requested_at', r.requested_at, \
         'responded_at', r.responded_at, 'window_start', r.window_start, 'window_end', r.window_end, 'expires_at', r.expires_at, 'revoked_at', r.revoked_at, \
         'notes', r.notes_sealed, 'version', r.version)"
    )
}

#[derive(Deserialize)]
struct Rec {
    id: Uuid,
    origin: String,
    scope: Option<AccessScope>,
    state: AccessState,
    imported_approved: Option<bool>,
    work_order_id: Option<Uuid>,
    zone_id: Option<Uuid>,
    zone_name: Option<String>,
    guard: Value,
    requested_at: Option<DateTime<Utc>>,
    responded_at: Option<DateTime<Utc>>,
    window_start: Option<DateTime<Utc>>,
    window_end: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
    notes: Value,
    version: i32,
}

fn shown(r: Rec, manager: bool) -> AppResult<AccessRow> {
    Ok(AccessRow {
        id: r.id,
        origin: r.origin,
        scope: r.scope,
        state: r.state,
        imported_approved: r.imported_approved,
        work_order_id: r.work_order_id,
        zone_id: r.zone_id,
        zone_name: r.zone_name,
        guard: super::residential_assets::person(manager, r.guard)?,
        requested_at: r.requested_at,
        responded_at: r.responded_at,
        window_start: r.window_start,
        window_end: r.window_end,
        expires_at: r.expires_at,
        revoked_at: r.revoked_at,
        notes: plain(r.notes)?,
        version: r.version,
    })
}

/// One request in reach, as shown; a hidden one is a 404.
async fn fetch(db: &impl ConnectionTrait, scope: &Scope, manager: bool, id: Uuid, now: DateTime<Utc>) -> AppResult<AccessRow> {
    let sql = format!("SELECT {} AS j FROM {FROM} WHERE r.id = $3 AND {VISIBLE}", cols());
    let rec: Rec = row(db, &sql, vec![scope.sql(), now.into(), id.into()]).await?.ok_or_else(|| AppError::not_found("access request"))?;
    shown(rec, manager)
}

// ------------------------------------------------------------------ the work-start check

/// Native work may start under a current approval for that order, or a zone-wide one for its zone.
pub(crate) async fn has_current_access(db: &impl ConnectionTrait, order: Uuid, zone: Option<Uuid>, now: DateTime<Utc>) -> AppResult<bool> {
    let terms: Vec<AccessTerms> = rows(
        db,
        "SELECT jsonb_build_object('decision', decision, 'revoked', revoked_at IS NOT NULL, 'expires_at', expires_at, 'window_start', window_start, 'window_end', window_end) AS j \
         FROM res_access_requests WHERE origin = 'native' AND ((scope = 'WorkOrder' AND work_order_id = $1) OR (scope = 'Zone' AND zone_id = $2))",
        vec![order.into(), zone.into()],
    )
    .await?;
    Ok(terms.iter().any(|t| t.is_current(now)))
}

// ------------------------------------------------------------------ list

#[derive(Deserialize)]
struct ListQuery {
    zone: Option<String>,
    state: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Paged<AccessRow>>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let now = Utc::now();
    let mut filter = zone_filter(q.zone.as_deref())?;
    if let Some(s) = q.state.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let s = AccessState::from_filter(s).ok_or_else(|| AppError::bad("state must be current, pending, denied, expired, revoked, scheduled or imported."))?;
        filter.push_str(&format!(" AND ({STATE_SQL}) = '{}'", s.key()));
    }
    let (limit, offset) = super::residential_assets::page_args(q.limit, q.offset);
    let total = super::count(&state.db, &format!("SELECT count(*) AS n FROM {FROM} WHERE {VISIBLE}{filter}"), vec![scope.sql(), now.into()]).await?;
    let recs: Vec<Rec> = rows(
        &state.db,
        &format!("SELECT {} AS j FROM {FROM} WHERE {VISIBLE}{filter} ORDER BY r.requested_at DESC NULLS LAST, r.id LIMIT {limit} OFFSET {offset}", cols()),
        vec![scope.sql(), now.into()],
    )
    .await?;
    let manager = user.0.can(Permission::ManageResidential);
    Ok(Json(Paged { items: recs.into_iter().map(|r| shown(r, manager)).collect::<AppResult<_>>()?, total }))
}

// ------------------------------------------------------------------ writes

async fn guard_exists(db: &impl ConnectionTrait, id: Uuid) -> AppResult<()> {
    if super::count(db, "SELECT count(*) AS n FROM res_people WHERE id = $1 AND kind = 'Guard'", vec![id.into()]).await? == 0 {
        return Err(AppError::bad("That guard isn't on the Residential roster."));
    }
    Ok(())
}

pub(crate) async fn create_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, req: &AccessNew, now: DateTime<Utc>) -> AppResult<Uuid> {
    let zone: Uuid = match req.scope {
        AccessScope::WorkOrder => {
            if req.zone_id.is_some() {
                return Err(AppError::bad("A work-order permission names the order, not a zone."));
            }
            let order = req.work_order_id.ok_or_else(|| AppError::bad("Name the work order this permission is for."))?;
            #[derive(Deserialize)]
            struct O {
                zone_id: Option<Uuid>,
                origin: String,
                lifecycle: Option<String>,
            }
            let o: O = row(db, "SELECT jsonb_build_object('zone_id', zone_id, 'origin', origin, 'lifecycle', lifecycle) AS j FROM res_work_orders WHERE id = $1", vec![order.into()])
                .await?
                .ok_or_else(|| AppError::not_found("work order"))?;
            require_reach(db, scope, o.zone_id, "work order").await?;
            if o.origin != "native" {
                return Err(AppError::bad("Imported work is read-only history; it needs no permission."));
            }
            if o.lifecycle.as_deref().and_then(WorkLifecycle::parse).is_none_or(|l| !l.is_open()) {
                return Err(AppError::bad("This work order is no longer open."));
            }
            o.zone_id.ok_or_else(|| AppError::bad("This work order has no zone."))?
        }
        AccessScope::Zone => {
            if req.work_order_id.is_some() {
                return Err(AppError::bad("A zone permission names the zone, not a work order."));
            }
            let zone = req.zone_id.ok_or_else(|| AppError::bad("Name the zone this permission is for."))?;
            writable_zone(db, scope, zone).await?;
            zone
        }
    };
    if let Some(g) = req.guard_id {
        guard_exists(db, g).await?;
    }
    if let (Some(a), Some(b)) = (req.window_start, req.window_end) {
        if b < a {
            return Err(AppError::bad("The window can't end before it starts."));
        }
    }
    if req.window_end.is_some_and(|e| e < now) || req.expires_at.is_some_and(|e| e <= now) {
        return Err(AppError::bad("The window or expiry has already passed."));
    }
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_access_requests (origin, decision, scope, work_order_id, zone_id, guard_id, requested_at, window_start, window_end, expires_at, notes_sealed, created_by, created_at) \
             VALUES ('native', 'Pending', $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $5) RETURNING id",
            vec![
                req.scope.key().into(), req.work_order_id.into(), zone.into(), req.guard_id.into(), now.into(), req.window_start.into(), req.window_end.into(), req.expires_at.into(),
                seal_text(&req.notes)?.into(), actor.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The access request could not be saved."))?
        .try_get("", "id")?;
    audit(db, actor, "access_request", id, "create", Value::Null, json!({ "decision": "Pending", "scope": req.scope.key(), "work_order_id": req.work_order_id, "zone_id": zone, "guard_id": req.guard_id }), "").await?;
    Ok(id)
}

async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<AccessNew>) -> AppResult<Json<AccessRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let (txn, now) = (state.db.begin().await?, Utc::now());
    let id = create_in(&txn, user.0.id, &scope, &req, now).await?;
    let out = fetch(&txn, &scope, user.0.can(Permission::ManageResidential), id, now).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct Locked {
    zone_id: Option<Uuid>,
    origin: String,
    decision: Option<AccessDecision>,
    revoked: bool,
    version: i32,
    guard_id: Option<Uuid>,
    requested_at: Option<DateTime<Utc>>,
}

async fn lock(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<Locked> {
    let l: Locked = row(
        db,
        "SELECT jsonb_build_object('zone_id', COALESCE(r.zone_id, o.zone_id), 'origin', r.origin, 'decision', r.decision, 'revoked', r.revoked_at IS NOT NULL, 'version', r.version, \
         'guard_id', r.guard_id, 'requested_at', r.requested_at) AS j FROM res_access_requests r LEFT JOIN res_work_orders o ON o.id = r.work_order_id WHERE r.id = $1 FOR UPDATE OF r",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("access request"))?;
    require_reach(db, scope, l.zone_id, "access request").await?;
    if l.origin != "native" {
        return Err(AppError::bad("An imported access request is read-only history."));
    }
    Ok(l)
}

pub(crate) async fn respond_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &AccessRespond, now: DateTime<Utc>) -> AppResult<()> {
    let l = lock(db, scope, id).await?;
    if l.version != req.version {
        return Err(changed("access request"));
    }
    if req.decision == AccessDecision::Pending {
        return Err(AppError::bad("Record the guard's answer: Approved or Denied."));
    }
    if l.decision != Some(AccessDecision::Pending) {
        return Err(AppError::Conflict("This request already has an answer. Ask for a new permission instead.".into()));
    }
    if req.responded_at > now {
        return Err(AppError::bad("The answer can't be in the future."));
    }
    // The answer form records whole minutes, so an answer in the request's own minute is not earlier.
    if l.requested_at.is_some_and(|r| req.responded_at < r.duration_trunc(chrono::Duration::minutes(1)).unwrap_or(r)) {
        return Err(AppError::bad("The answer can't be earlier than the request."));
    }
    let guard = req.guard_id.or(l.guard_id).ok_or_else(|| AppError::bad("Say which guard gave the answer."))?;
    guard_exists(db, guard).await?;
    let done = db
        .execute(st(
            "UPDATE res_access_requests SET decision = $2, responded_at = $3, guard_id = $4, responder_sealed = (SELECT name_sealed FROM res_people WHERE id = $4), \
             notes_sealed = CASE WHEN $5::jsonb IS NULL THEN notes_sealed ELSE $5::jsonb END, recorded_by = $6, version = version + 1 WHERE id = $1 AND version = $7",
            vec![id.into(), req.decision.key().into(), req.responded_at.into(), guard.into(), seal_text(&req.notes)?.into(), actor.into(), req.version.into()],
        ))
        .await?;
    if done.rows_affected() == 0 {
        return Err(changed("access request"));
    }
    // The guard's answer is a record, not proof of entry; the notes stay sealed in the history.
    audit(
        db, actor, "access_request", id, "respond", json!({ "decision": "Pending", "version": l.version }),
        json!({ "decision": req.decision.key(), "guard_id": guard, "responded_at": req.responded_at, "notes_sealed": seal_text(&req.notes)? }), "",
    )
    .await
}

async fn respond(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AccessRespond>) -> AppResult<Json<AccessRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let (txn, now) = (state.db.begin().await?, Utc::now());
    respond_in(&txn, user.0.id, &scope, id, &req, now).await?;
    let out = fetch(&txn, &scope, user.0.can(Permission::ManageResidential), id, now).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

pub(crate) async fn revoke_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &AccessRevoke, now: DateTime<Utc>) -> AppResult<()> {
    let reason = req.reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why the permission is revoked."));
    }
    let l = lock(db, scope, id).await?;
    if l.version != req.version {
        return Err(changed("access request"));
    }
    if l.decision != Some(AccessDecision::Approved) {
        return Err(AppError::bad("Only an approval can be revoked."));
    }
    if l.revoked {
        return Err(AppError::Conflict("This permission is already revoked.".into()));
    }
    let done = db
        .execute(st(
            "UPDATE res_access_requests SET revoked_at = $2, revoked_by = $3, revoked_reason_sealed = $4, version = version + 1 WHERE id = $1 AND version = $5",
            vec![id.into(), now.into(), actor.into(), seal_text(reason)?.into(), req.version.into()],
        ))
        .await?;
    if done.rows_affected() == 0 {
        return Err(changed("access request"));
    }
    audit(db, actor, "access_request", id, "revoke", json!({ "revoked": false, "version": l.version }), json!({ "revoked": true, "reason_sealed": seal_text(reason)? }), "").await
}

async fn revoke(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AccessRevoke>) -> AppResult<Json<AccessRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let (txn, now) = (state.db.begin().await?, Utc::now());
    revoke_in(&txn, user.0.id, &scope, id, &req, now).await?;
    let out = fetch(&txn, &scope, true, id, now).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// Tests: a zone-wide approval, recorded the real way (a request, then the guard's answer).
#[cfg(test)]
pub(crate) async fn grant_zone_in(db: &impl ConnectionTrait, actor: Uuid, zone: Uuid, now: DateTime<Utc>) -> Uuid {
    let scope = Scope { areas: vec![], allowed: None };
    let guard: Uuid = db
        .query_one(st("INSERT INTO res_people (kind, source_key, name_sealed, active) VALUES ('Guard', $1, to_jsonb('Synthetic guard'::text), true) RETURNING id", vec![Uuid::new_v4().to_string().into()]))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    let id = create_in(db, actor, &scope, &AccessNew { scope: AccessScope::Zone, work_order_id: None, zone_id: Some(zone), guard_id: Some(guard), window_start: None, window_end: None, expires_at: None, notes: String::new() }, now)
        .await
        .unwrap();
    respond_in(db, actor, &scope, id, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: now, notes: String::new(), version: 1 }, now).await.unwrap();
    id
}

#[cfg(test)]
mod tests {
    use super::super::residential_assets::testkit::*;
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn the_state_sql_names_every_state_the_shared_rule_knows() {
        for s in AccessState::ALL {
            assert!(STATE_SQL.contains(&format!("'{}'", s.key())), "{s:?}");
        }
        assert!(STATE_SQL.contains("expires_at <= $2") && STATE_SQL.contains("window_end < $2") && STATE_SQL.contains("window_start > $2"), "the same boundaries as AccessTerms");
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    #[tokio::test]
    async fn an_approval_is_current_only_while_it_is_and_the_sql_agrees_with_the_shared_rule() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (a, b) = accounts(&txn).await;
        let scope = office();
        let now = Utc::now();
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let order = native_order(&txn, a, z1, None).await;
        assert!(!has_current_access(&txn, order, Some(z1), now).await.unwrap(), "no request: no permission");
        // A work-order request: Pending is no permission, an approval is, a revocation takes it away.
        let guard = id_of(&txn, "INSERT INTO res_people (kind, source_key, name_sealed, active) VALUES ('Guard', 'g-test', to_jsonb('Guard Q'::text), true) RETURNING id").await;
        let new = AccessNew { scope: AccessScope::WorkOrder, work_order_id: Some(order), zone_id: None, guard_id: Some(guard), window_start: None, window_end: None, expires_at: Some(now + chrono::Duration::hours(2)), notes: "Synthetic gate note".into() };
        let req = create_in(&txn, a, &scope, &new, now).await.unwrap();
        assert!(!has_current_access(&txn, order, Some(z1), now).await.unwrap(), "pending");
        assert!(respond_in(&txn, a, &scope, req, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: now + chrono::Duration::hours(1), notes: String::new(), version: 1 }, now).await.is_err(), "not in the future");
        assert!(respond_in(&txn, a, &scope, req, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: now, notes: String::new(), version: 7 }, now).await.is_err(), "a stale version is a 409");
        assert!(respond_in(&txn, a, &scope, req, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: now - chrono::Duration::minutes(1), notes: String::new(), version: 1 }, now).await.is_err(), "not before the request");
        // The form records whole minutes: the start of the request's own minute is accepted.
        let same_minute = now.duration_trunc(chrono::Duration::minutes(1)).unwrap();
        respond_in(&txn, a, &scope, req, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: same_minute, notes: "Gate open".into(), version: 1 }, now).await.unwrap();
        assert!(has_current_access(&txn, order, Some(z1), now).await.unwrap(), "approved");
        assert!(matches!(respond_in(&txn, a, &scope, req, &AccessRespond { decision: AccessDecision::Denied, guard_id: None, responded_at: now, notes: String::new(), version: 2 }, now).await, Err(AppError::Conflict(_))), "answered once");
        assert!(!has_current_access(&txn, order, Some(z1), now + chrono::Duration::hours(2)).await.unwrap(), "expired at its expiry");
        // The SQL state and the shared rule agree at the same instants.
        for t in [now, now + chrono::Duration::hours(2), now - chrono::Duration::hours(1)] {
            let sql: String = txn.query_one(st(&format!("SELECT {STATE_SQL} AS s FROM res_access_requests r WHERE r.id = $1"), vec![req.into(), t.into()])).await.unwrap().unwrap().try_get("", "s").unwrap();
            let terms = AccessTerms { decision: AccessDecision::Approved, revoked: false, expires_at: Some(now + chrono::Duration::hours(2)), window_start: None, window_end: None };
            assert_eq!(sql, terms.state(t).key());
        }
        // Revoking needs a reason and ManageResidential's decision; after it the permission is gone.
        assert!(revoke_in(&txn, b, &scope, req, &AccessRevoke { version: 2, reason: " ".into() }, now).await.is_err());
        revoke_in(&txn, b, &scope, req, &AccessRevoke { version: 2, reason: "Gate closed".into() }, now).await.unwrap();
        assert!(!has_current_access(&txn, order, Some(z1), now).await.unwrap(), "revoked");
        assert!(matches!(revoke_in(&txn, b, &scope, req, &AccessRevoke { version: 3, reason: "again".into() }, now).await, Err(AppError::Conflict(_))));
        // A zone-wide approval covers the order; it does not cover another zone.
        let zone_req = grant_zone_in(&txn, a, z1, now).await;
        assert!(has_current_access(&txn, order, Some(z1), now).await.unwrap(), "the zone permission");
        let other = id_of(&txn, "SELECT id FROM res_zones WHERE source_id <> 'z1' AND NOT historical LIMIT 1").await;
        assert!(!has_current_access(&txn, order, Some(other), now).await.unwrap(), "another zone's order is not covered");
        // Every write left an audit row of its own kind; the notes and reasons are sealed there.
        for action in ["create", "respond", "revoke"] {
            assert!(super::super::count(&txn, &format!("SELECT count(*) AS n FROM res_audit_events WHERE entity = 'access_request' AND action = '{action}'"), vec![]).await.unwrap() >= 1, "{action}");
        }
        assert_eq!(super::super::count(&txn, "SELECT count(*) AS n FROM res_audit_events WHERE after::text LIKE '%Gate closed%' OR after::text LIKE '%Gate open%'", vec![]).await.unwrap(), 0);
        let _ = zone_req;
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn requests_validate_their_target_and_the_list_filters_by_state() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (a, _) = accounts(&txn).await;
        let scope = office();
        let now = at("2026-12-07T08:00:00Z");
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let order = native_order(&txn, a, z1, None).await;
        let base = AccessNew { scope: AccessScope::Zone, work_order_id: None, zone_id: Some(z1), guard_id: None, window_start: None, window_end: None, expires_at: None, notes: String::new() };
        assert!(create_in(&txn, a, &scope, &AccessNew { zone_id: None, ..base.clone() }, now).await.is_err(), "a zone permission names a zone");
        assert!(create_in(&txn, a, &scope, &AccessNew { work_order_id: Some(order), ..base.clone() }, now).await.is_err(), "not both");
        assert!(create_in(&txn, a, &scope, &AccessNew { scope: AccessScope::WorkOrder, zone_id: None, work_order_id: None, ..base.clone() }, now).await.is_err());
        let imported = id_of(&txn, "SELECT id FROM res_work_orders WHERE source_id = 'w1'").await;
        assert!(create_in(&txn, a, &scope, &AccessNew { scope: AccessScope::WorkOrder, zone_id: None, work_order_id: Some(imported), ..base.clone() }, now).await.is_err(), "imported work needs none");
        assert!(create_in(&txn, a, &scope, &AccessNew { window_start: Some(now), window_end: Some(now - chrono::Duration::hours(1)), ..base.clone() }, now).await.is_err());
        assert!(create_in(&txn, a, &scope, &AccessNew { expires_at: Some(now), ..base.clone() }, now).await.is_err(), "already passed");
        assert!(create_in(&txn, a, &scope, &AccessNew { guard_id: Some(Uuid::new_v4()), ..base.clone() }, now).await.is_err(), "unknown guard");
        let id = create_in(&txn, a, &scope, &base, now).await.unwrap();
        assert!(respond_in(&txn, a, &scope, id, &AccessRespond { decision: AccessDecision::Approved, guard_id: None, responded_at: now, notes: String::new(), version: 1 }, now).await.is_err(), "no guard named");
        // The list: states filter before the page, imported rows are history, a hidden zone is a 404.
        let n = |state: &'static str| {
            let txn = &txn;
            async move { super::super::count(txn, &format!("SELECT count(*) AS n FROM {FROM} WHERE {VISIBLE} AND ({STATE_SQL}) = '{state}'"), vec![scope_null(), now.into()]).await.unwrap() }
        };
        assert_eq!((n("Pending").await, n("Imported").await), (1, 4), "the fixture's four imported requests are history");
        let one = fetch(&txn, &scope, false, id, now).await.unwrap();
        assert_eq!((one.state, one.guard.as_str(), one.origin.as_str()), (AccessState::Pending, "Restricted", "native"));
        let hidden = Scope { areas: vec![], allowed: Some(Default::default()) };
        assert!(matches!(fetch(&txn, &hidden, true, id, now).await, Err(AppError::NotFound(_))));
        txn.rollback().await.unwrap();
    }

    fn scope_null() -> sea_orm::Value {
        Scope { areas: vec![], allowed: None }.sql()
    }
}
