//! Phase 12A: replacement requests, from a person's request to a verified installation. Each stage is its own
//! fact: approval is not a purchase, a confirmed purchase order is not an installation (`check_replacement_move`).
//! Imported requests are read-only history with a stage derived from what the export holds. Installing may create
//! the new equipment record and retire the old one (which keeps its history and points to the new one), in one
//! transaction. Submitters, responders and installers are sealed names; reasons and notes open for anyone who can
//! see the record.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential_assets::*;
use shared::financial::PurchaseLinkRequest;
use shared::ws::DataScope;
use shared::Permission;
use uuid::Uuid;

use super::residential::{audit, plain, require_reach, seal_text, writable_zone, VISIBLE};
use super::residential_assets::{insert_native, page_args, record_event, retire_row};
use super::residential_work::changed;
use super::{count, need, notify, row, rows, st, Scope};
use crate::error::{AppError, AppResult};
use crate::services::{financial_links as links, vault};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/replacements", get(list).post(create))
        .route("/maintenance/residential/replacements/{id}", get(detail))
        .route("/maintenance/residential/replacements/{id}/decide", post(decide))
        .route("/maintenance/residential/replacements/{id}/forward", post(forward))
        .route("/maintenance/residential/replacements/{id}/po", post(po))
        .route("/maintenance/residential/replacements/{id}/installed", post(installed))
        .route("/maintenance/residential/replacements/{id}/verify", post(verify))
        .route("/maintenance/residential/replacements/{id}/cancel", post(cancel))
        .route("/maintenance/residential/replacements/{id}/purchase-link", put(purchase_link))
        .route("/maintenance/residential/replacements/{id}/followups", post(add_followup))
        .route("/maintenance/residential/followups/{id}/done", post(followup_done))
}

/// A request's zone is its own, or its device's (imported requests have only the device).
pub(crate) const FROM: &str = "res_replacement_requests q LEFT JOIN res_equipment e ON e.id = q.device_id LEFT JOIN res_zones z ON z.id = COALESCE(q.zone_id, e.zone_id)";

/// The stage of a request: the stored one for native requests, derived for imported ones (the SQL twin of
/// `imported_stage`; NULL for decision text this version doesn't know).
pub(crate) const STAGE_SQL: &str = "CASE WHEN q.origin = 'native' THEN q.stage \
    WHEN q.decision IS NOT NULL AND btrim(q.decision) <> '' AND lower(btrim(q.decision)) NOT IN ('approved', 'rejected') THEN NULL \
    WHEN lower(btrim(coalesce(q.decision, ''))) = 'rejected' THEN 'Rejected' WHEN q.po_confirmed IS TRUE THEN 'PoConfirmed' WHEN q.forwarded_at IS NOT NULL THEN 'Forwarded' \
    WHEN lower(btrim(coalesce(q.decision, ''))) = 'approved' THEN 'Approved' ELSE 'Submitted' END";

fn cols() -> String {
    format!(
        "jsonb_build_object('id', q.id, 'origin', q.origin, 'device_id', q.device_id, 'device_label', e.label, 'zone_id', z.id, 'zone_name', z.name, 'scope', q.scope, 'part_name', q.part_name, \
         'stage', {STAGE_SQL}, 'submitted_at', q.submitted_at, 'responded_at', q.responded_at, 'forwarded_at', q.forwarded_at, 'po_confirmed', q.po_confirmed, 'po_confirmed_at', q.po_confirmed_at, \
         'po_reference', q.po_reference, 'installed_at', q.installed_at, 'installed_by', q.installed_by, 'verified_at', q.verified_at, 'new_equipment_id', q.new_equipment_id, 'purchase_ref', NULL::text, \
         'version', q.version, 'reason', q.reason_sealed)"
    )
}

fn shown(mut j: Value) -> AppResult<ReplacementRow> {
    j["reason"] = Value::String(plain(j["reason"].take())?);
    serde_json::from_value(j).map_err(super::internal)
}

/// `fetch` for a caller: the linked Financial purchase is filled in only when they may see it (D-95).
async fn fetch_for(db: &impl ConnectionTrait, scope: &Scope, user: &CurrentUser, id: Uuid) -> AppResult<ReplacementRow> {
    let mut r = fetch(db, scope, id).await?;
    links::fill_replacements(db, user, std::slice::from_mut(&mut r)).await?;
    Ok(r)
}

pub(crate) async fn fetch(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<ReplacementRow> {
    let j: Value = row(db, &format!("SELECT {} AS j FROM {FROM} WHERE q.id = $2 AND {VISIBLE}", cols()), vec![scope.sql(), id.into()]).await?.ok_or_else(|| AppError::not_found("replacement request"))?;
    shown(j)
}

/// The requests of one device (the caller has already checked the device is in reach).
pub(crate) async fn for_device(db: &impl ConnectionTrait, device: Uuid) -> AppResult<Vec<ReplacementRow>> {
    rows::<Value>(db, &format!("SELECT {} AS j FROM {FROM} WHERE q.device_id = $1 ORDER BY q.submitted_at DESC NULLS LAST, q.id", cols()), vec![device.into()]).await?.into_iter().map(shown).collect()
}

async fn followups(db: &impl ConnectionTrait, request: Uuid) -> AppResult<Vec<FollowupRow>> {
    rows::<Value>(
        db,
        "SELECT jsonb_build_object('id', f.id, 'request_id', f.request_id, 'responsible_user_id', f.responsible_user_id, 'due_date', f.due_date, 'note', f.note_sealed, 'done_at', f.done_at, 'version', f.version) AS j \
         FROM res_replacement_followups f WHERE f.request_id = $1 ORDER BY f.due_date NULLS LAST, f.created_at NULLS LAST, f.id",
        vec![request.into()],
    )
    .await?
    .into_iter()
    .map(followup)
    .collect()
}

fn followup(mut j: Value) -> AppResult<FollowupRow> {
    j["note"] = Value::String(plain(j["note"].take())?);
    serde_json::from_value(j).map_err(super::internal)
}

// ------------------------------------------------------------------ reads

#[derive(Deserialize, Default)]
pub(crate) struct ListQuery {
    stage: Option<String>,
    zone: Option<Uuid>,
    limit: Option<i64>,
    offset: Option<i64>,
}

pub(crate) async fn list_in(db: &impl ConnectionTrait, scope: &Scope, q: &ListQuery) -> AppResult<Paged<ReplacementRow>> {
    let mut params = vec![scope.sql()];
    let mut filter = String::new();
    if let Some(s) = q.stage.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let stage = ReplacementStage::ALL.iter().find(|v| v.key().eq_ignore_ascii_case(s)).ok_or_else(|| AppError::bad("stage must be one of Submitted, Approved, Rejected, Forwarded, PoConfirmed, Installed, Verified or Cancelled."))?;
        filter.push_str(&format!(" AND ({STAGE_SQL}) = '{}'", stage.key()));
    }
    if let Some(z) = q.zone {
        params.push(z.into());
        filter.push_str(&format!(" AND z.id = ${}", params.len()));
    }
    let (limit, offset) = page_args(q.limit, q.offset);
    let total = count(db, &format!("SELECT count(*) AS n FROM {FROM} WHERE {VISIBLE}{filter}"), params.clone()).await?;
    let items = rows::<Value>(db, &format!("SELECT {} AS j FROM {FROM} WHERE {VISIBLE}{filter} ORDER BY q.submitted_at DESC NULLS LAST, q.id LIMIT {limit} OFFSET {offset}", cols()), params)
        .await?
        .into_iter()
        .map(shown)
        .collect::<AppResult<_>>()?;
    Ok(Paged { items, total })
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Paged<ReplacementRow>>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let mut page = list_in(&state.db, &scope, &q).await?;
    links::fill_replacements(&state.db, &user, &mut page.items).await?;
    Ok(Json(page))
}

async fn detail(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ReplacementDetail>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let request = fetch_for(&state.db, &scope, &user, id).await?;
    Ok(Json(ReplacementDetail { followups: followups(&state.db, id).await?, request }))
}

// ------------------------------------------------------------------ the pipeline

async fn actor_sealed(db: &impl ConnectionTrait, actor: Uuid) -> AppResult<Option<Value>> {
    let name: Option<String> = db.query_one(st("SELECT name FROM users WHERE id = $1", vec![actor.into()])).await?.map(|r| r.try_get("", "name")).transpose()?;
    name.map(|n| vault::seal(&Value::String(n))).transpose()
}

#[derive(Deserialize)]
pub(crate) struct Locked {
    zone_id: Option<Uuid>,
    origin: String,
    pub(crate) stage: Option<ReplacementStage>,
    version: i32,
    device_id: Option<Uuid>,
    scope: Option<String>,
    part_name: Option<String>,
    installed_by: Option<Uuid>,
    po_confirmed_at: Option<DateTime<Utc>>,
}

pub(crate) async fn lock(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<Locked> {
    let l: Locked = row(
        db,
        "SELECT jsonb_build_object('zone_id', COALESCE(q.zone_id, e.zone_id), 'origin', q.origin, 'stage', q.stage, 'version', q.version, 'device_id', q.device_id, 'scope', q.scope, \
         'part_name', q.part_name, 'installed_by', q.installed_by, 'po_confirmed_at', q.po_confirmed_at) AS j \
         FROM res_replacement_requests q LEFT JOIN res_equipment e ON e.id = q.device_id WHERE q.id = $1 FOR UPDATE OF q",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("replacement request"))?;
    require_reach(db, scope, l.zone_id, "replacement request").await?;
    Ok(l)
}

/// The locked, version-checked, move-checked request of a native pipeline step.
async fn begin(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, version: i32, to: ReplacementStage, reason: &str) -> AppResult<Locked> {
    let l = lock(db, scope, id).await?;
    if l.origin != "native" {
        return Err(AppError::bad("An imported request is read-only history; its stage can't be changed here."));
    }
    if l.version != version {
        return Err(changed("replacement request"));
    }
    let from = l.stage.ok_or_else(|| AppError::bad("This request has no stage."))?;
    check_replacement_move(from, to, reason, actor, l.installed_by).map_err(AppError::bad)?;
    Ok(l)
}

/// Moves the stage and sets the step's own columns (`set` uses `$4` onwards), bumping the version, then audits.
async fn finish(db: &impl ConnectionTrait, actor: Uuid, id: Uuid, l: &Locked, to: ReplacementStage, set: &str, mut extra: Vec<sea_orm::Value>, action: &str, after: Value) -> AppResult<()> {
    let mut params: Vec<sea_orm::Value> = vec![id.into(), to.key().into(), l.version.into()];
    params.append(&mut extra);
    let done = db.execute(st(&format!("UPDATE res_replacement_requests SET stage = $2, version = version + 1, {set} WHERE id = $1 AND version = $3"), params)).await?;
    if done.rows_affected() == 0 {
        return Err(changed("replacement request"));
    }
    let from = l.stage.map(|s| s.key());
    audit(db, actor, "res_replacement_requests", id, action, json!({ "stage": from, "version": l.version }), after, "").await
}

pub(crate) async fn create_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, req: &ReplacementNew, now: DateTime<Utc>) -> AppResult<Uuid> {
    #[derive(Deserialize)]
    struct Dev {
        zone_id: Option<Uuid>,
        retired: bool,
    }
    let d: Dev = row(db, "SELECT jsonb_build_object('zone_id', zone_id, 'retired', retired_at IS NOT NULL) AS j FROM res_equipment WHERE id = $1 FOR SHARE", vec![req.device_id.into()])
        .await?
        .ok_or_else(|| AppError::not_found("equipment"))?;
    require_reach(db, scope, d.zone_id, "equipment").await?;
    let zone = d.zone_id.ok_or_else(|| AppError::bad("This equipment has no zone."))?;
    writable_zone(db, scope, zone).await?;
    if d.retired {
        return Err(AppError::bad("Retired equipment can't be replaced again."));
    }
    let reason = req.reason.trim();
    if reason.is_empty() || reason.chars().count() > 2000 {
        return Err(AppError::bad("Say why it needs replacing (at most 2000 characters)."));
    }
    let part = req.part_name.as_deref().map(str::trim).filter(|p| !p.is_empty());
    match (req.scope, part) {
        (ReplacementScope::Part, None) => return Err(AppError::bad("Name the part to replace.")),
        (ReplacementScope::Whole, Some(_)) => return Err(AppError::bad("A whole-device request names no part.")),
        (ReplacementScope::Part, Some(p)) if p.chars().count() > 120 => return Err(AppError::bad("The part name is too long (at most 120 characters).")),
        _ => {}
    }
    let open = count(
        db,
        "SELECT count(*) AS n FROM res_replacement_requests WHERE device_id = $1 AND origin = 'native' AND stage NOT IN ('Rejected', 'Verified', 'Cancelled') \
         AND (scope = 'Whole' OR $2 = 'Whole' OR lower(part_name) = lower($3))",
        vec![req.device_id.into(), req.scope.key().into(), part.unwrap_or_default().to_string().into()],
    )
    .await?;
    if open > 0 {
        return Err(AppError::Conflict("This equipment already has an open replacement request for the same thing.".into()));
    }
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_replacement_requests (origin, stage, device_id, scope, part_name, reason_sealed, submitted_at, submitted_by_sealed, zone_id, created_by, created_at) \
             VALUES ('native', 'Submitted', $1, $2, $3, $4, $5, $6, $7, $8, $5) RETURNING id",
            vec![req.device_id.into(), req.scope.key().into(), part.map(str::to_string).into(), seal_text(reason)?.into(), now.into(), actor_sealed(db, actor).await?.into(), zone.into(), actor.into()],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The request could not be saved."))?
        .try_get("", "id")?;
    audit(db, actor, "res_replacement_requests", id, "create", Value::Null, json!({ "stage": "Submitted", "device_id": req.device_id, "scope": req.scope.key(), "reason_sealed": seal_text(reason)? }), "").await?;
    Ok(id)
}

async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<ReplacementNew>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let id = create_in(&txn, user.0.id, &scope, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

pub(crate) async fn decide_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &ReplacementDecide, now: DateTime<Utc>) -> AppResult<()> {
    let to = if req.approve { ReplacementStage::Approved } else { ReplacementStage::Rejected };
    let l = begin(db, actor, scope, id, req.version, to, &req.notes).await?;
    let (notes, who) = (seal_text(&req.notes)?, actor_sealed(db, actor).await?);
    // `decision` keeps the imported vocabulary, so the reports read native and imported requests alike.
    finish(
        db, actor, id, &l, to, "decision = $4, responded_at = $5, responded_by_sealed = $6, response_notes_sealed = $7",
        vec![(if req.approve { "approved" } else { "rejected" }).into(), now.into(), who.into(), notes.clone().into()], "decide", json!({ "stage": to.key(), "notes_sealed": notes }),
    )
    .await
}

pub(crate) async fn forward_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &StepRequest, now: DateTime<Utc>) -> AppResult<()> {
    let l = begin(db, actor, scope, id, req.version, ReplacementStage::Forwarded, "").await?;
    let who = actor_sealed(db, actor).await?;
    finish(db, actor, id, &l, ReplacementStage::Forwarded, "forwarded_at = $4, forwarded_by_sealed = $5", vec![now.into(), who.into()], "forward", json!({ "stage": "Forwarded" })).await
}

pub(crate) async fn po_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &PoRequest, now: DateTime<Utc>) -> AppResult<()> {
    let reference = req.po_reference.trim();
    if reference.is_empty() || reference.chars().count() > 80 {
        return Err(AppError::bad("Enter the purchase order reference (at most 80 characters)."));
    }
    if req.confirmed_at > now {
        return Err(AppError::bad("The confirmation can't be in the future."));
    }
    let l = begin(db, actor, scope, id, req.version, ReplacementStage::PoConfirmed, "").await?;
    // The purchase order is confirmed here as a fact. `purchase_ref` is never written: the Financial link (Phase 17) fills it per caller.
    finish(
        db, actor, id, &l, ReplacementStage::PoConfirmed, "po_confirmed = true, po_confirmed_at = $4, po_reference = $5", vec![req.confirmed_at.into(), reference.to_string().into()], "po",
        json!({ "stage": "PoConfirmed", "po_reference": reference, "confirmed_at": req.confirmed_at }),
    )
    .await
}

pub(crate) async fn installed_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &InstalledRequest, now: DateTime<Utc>) -> AppResult<()> {
    if req.installed_at > now {
        return Err(AppError::bad("The installation can't be in the future."));
    }
    let l = begin(db, actor, scope, id, req.version, ReplacementStage::Installed, "").await?;
    if l.po_confirmed_at.is_some_and(|p| req.installed_at < p) {
        return Err(AppError::bad("The installation can't be earlier than the purchase order confirmation."));
    }
    let device = l.device_id.ok_or_else(|| AppError::bad("This request has no equipment."))?;
    let whole = l.scope.as_deref() == Some(ReplacementScope::Whole.key());
    if req.new_equipment.is_some() && !whole {
        return Err(AppError::bad("A part replacement adds no new equipment record."));
    }
    #[derive(Deserialize)]
    struct Old {
        zone_id: Option<Uuid>,
        room_id: Option<Uuid>,
        version: i32,
        retired: bool,
    }
    let old: Old = row(db, "SELECT jsonb_build_object('zone_id', zone_id, 'room_id', room_id, 'version', version, 'retired', retired_at IS NOT NULL) AS j FROM res_equipment WHERE id = $1 FOR UPDATE", vec![device.into()])
        .await?
        .ok_or_else(|| AppError::not_found("equipment"))?;
    let note = seal_text(&format!("Replacement request {id}{}", l.part_name.as_deref().map(|p| format!(" (part: {p})")).unwrap_or_default()))?;
    let mut new_id = None;
    if let Some(spec) = &req.new_equipment {
        if old.retired {
            return Err(AppError::bad("The old equipment is already retired; record the new unit as new equipment instead."));
        }
        let zone = old.zone_id.ok_or_else(|| AppError::bad("This equipment has no zone."))?;
        // Same zone and room as the old unit; the raw room text comes along when the room wasn't matched.
        let new = insert_native(db, actor, zone, old.room_id, spec, req.installed_at).await?;
        db.execute(st("UPDATE res_equipment SET room_raw_sealed = COALESCE(room_raw_sealed, (SELECT room_raw_sealed FROM res_equipment WHERE id = $2)) WHERE id = $1", vec![new.into(), device.into()])).await?;
        retire_row(db, actor, device, old.version, "Replaced by a new unit", req.installed_at, Some(new)).await?;
        record_event(db, actor, new, "installed", None, note.clone(), None, req.installed_at).await?;
        new_id = Some(new);
    }
    record_event(db, actor, device, "replaced", None, note, None, req.installed_at).await?;
    finish(
        db, actor, id, &l, ReplacementStage::Installed, "installed_at = $4, installed_by = $5, new_equipment_id = $6", vec![req.installed_at.into(), actor.into(), new_id.into()], "installed",
        json!({ "stage": "Installed", "installed_at": req.installed_at, "new_equipment_id": new_id }),
    )
    .await
}

pub(crate) async fn verify_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &StepRequest, now: DateTime<Utc>) -> AppResult<()> {
    let l = begin(db, actor, scope, id, req.version, ReplacementStage::Verified, "").await?;
    finish(db, actor, id, &l, ReplacementStage::Verified, "verified_at = $4, verified_by = $5", vec![now.into(), actor.into()], "verify", json!({ "stage": "Verified" })).await
}

pub(crate) async fn cancel_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &CancelRequest, now: DateTime<Utc>) -> AppResult<()> {
    let l = begin(db, actor, scope, id, req.version, ReplacementStage::Cancelled, &req.reason).await?;
    let reason = seal_text(&req.reason)?;
    finish(db, actor, id, &l, ReplacementStage::Cancelled, "cancelled_at = $4, cancelled_reason_sealed = $5", vec![now.into(), reason.clone().into()], "cancel", json!({ "stage": "Cancelled", "reason_sealed": reason })).await
}

/// One pipeline step as a handler: its permission, its `_in` function; one transaction; answered with the request as it now stands.
async fn decide(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReplacementDecide>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    decide_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}
async fn forward(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<StepRequest>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    forward_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}
async fn po(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<PoRequest>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    po_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}
async fn installed(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<InstalledRequest>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    installed_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}
async fn verify(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<StepRequest>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    verify_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}
async fn cancel(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<CancelRequest>) -> AppResult<Json<ReplacementRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    cancel_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let out = fetch_for(&txn, &scope, &user, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// `PUT .../replacements/{id}/purchase-link` (Phase 17): names the Financial purchase this request is served by, or `null` to unlink.
/// A reference only. The rights of both sides, the zone and the states are checked in `financial_links::link_replacement`.
async fn purchase_link(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<PurchaseLinkRequest>) -> AppResult<axum::http::StatusCode> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    links::link_replacement(&txn, &user, &scope, id, req.purchase_id).await?;
    txn.commit().await?;
    notify(&state).await;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ follow-ups

pub(crate) async fn followup_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, request: Uuid, req: &FollowupNew, now: DateTime<Utc>) -> AppResult<FollowupRow> {
    let l = lock(db, scope, request).await?;
    let note = req.note.trim();
    if note.is_empty() || note.chars().count() > 2000 {
        return Err(AppError::bad("Say what has to be followed up (at most 2000 characters)."));
    }
    if l.stage.is_some_and(|s| s == ReplacementStage::Cancelled) {
        return Err(AppError::bad("A cancelled request takes no follow-ups."));
    }
    if let Some(u) = req.responsible_user_id {
        if count(db, "SELECT count(*) AS n FROM users WHERE id = $1 AND is_active", vec![u.into()]).await? == 0 {
            return Err(AppError::bad("The responsible person must be an active account."));
        }
    }
    let j: Value = row(
        db,
        "WITH ins AS (INSERT INTO res_replacement_followups (request_id, responsible_user_id, due_date, note_sealed, created_by, created_at) VALUES ($1, $2, $3, $4, $5, $6) RETURNING *) \
         SELECT jsonb_build_object('id', id, 'request_id', request_id, 'responsible_user_id', responsible_user_id, 'due_date', due_date, 'note', note_sealed, 'done_at', done_at, 'version', version) AS j FROM ins",
        vec![request.into(), req.responsible_user_id.into(), req.due_date.into(), seal_text(note)?.into(), actor.into(), now.into()],
    )
    .await?
    .ok_or_else(|| AppError::bad("The follow-up could not be saved."))?;
    let out = followup(j)?;
    audit(db, actor, "res_replacement_followups", out.id, "create", Value::Null, json!({ "request_id": request, "due_date": req.due_date, "responsible_user_id": req.responsible_user_id }), "").await?;
    Ok(out)
}

async fn add_followup(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<FollowupNew>) -> AppResult<Json<FollowupRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = followup_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

pub(crate) async fn followup_done_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &StepRequest, now: DateTime<Utc>) -> AppResult<FollowupRow> {
    #[derive(Deserialize)]
    struct F {
        request_id: Option<Uuid>,
        version: i32,
        done: bool,
    }
    let f: F = row(
        db,
        "SELECT jsonb_build_object('request_id', request_id, 'version', version, 'done', done_at IS NOT NULL) AS j FROM res_replacement_followups WHERE id = $1 AND request_id IS NOT NULL FOR UPDATE",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("follow-up"))?;
    lock(db, scope, f.request_id.ok_or_else(|| AppError::not_found("follow-up"))?).await?;
    if f.version != req.version {
        return Err(changed("follow-up"));
    }
    if f.done {
        return Err(AppError::Conflict("This follow-up is already done.".into()));
    }
    db.execute(st("UPDATE res_replacement_followups SET done_at = $2, done_by = $3, version = version + 1 WHERE id = $1", vec![id.into(), now.into(), actor.into()])).await?;
    audit(db, actor, "res_replacement_followups", id, "done", json!({ "done": false, "version": f.version }), json!({ "done": true }), "").await?;
    let j: Value = row(
        db,
        "SELECT jsonb_build_object('id', id, 'request_id', request_id, 'responsible_user_id', responsible_user_id, 'due_date', due_date, 'note', note_sealed, 'done_at', done_at, 'version', version) AS j FROM res_replacement_followups WHERE id = $1",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("follow-up"))?;
    followup(j)
}

async fn followup_done(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<StepRequest>) -> AppResult<Json<FollowupRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = followup_done_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::residential_assets::testkit::*;
    use super::*;

    #[test]
    fn the_stage_sql_names_every_stage_and_reads_the_imported_columns() {
        for s in ReplacementStage::ALL.iter().filter(|s| !matches!(s, ReplacementStage::Installed | ReplacementStage::Verified | ReplacementStage::Cancelled)) {
            assert!(STAGE_SQL.contains(&format!("'{}'", s.key())), "{s:?}");
        }
        assert!(STAGE_SQL.starts_with("CASE WHEN q.origin = 'native' THEN q.stage") && STAGE_SQL.contains("q.po_confirmed IS TRUE") && STAGE_SQL.contains("q.forwarded_at IS NOT NULL"));
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    fn new(device: Uuid, scope: ReplacementScope, part: Option<&str>) -> ReplacementNew {
        ReplacementNew { device_id: device, scope, part_name: part.map(str::to_string), reason: "Synthetic wear".into() }
    }

    #[tokio::test]
    async fn a_full_pipeline_retires_the_old_record_keeps_its_history_and_never_lets_the_installer_verify() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (a, b) = accounts(&txn).await;
        let scope = office();
        let now = chrono::Utc::now();
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let old = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e1'").await;
        // Imported requests are history with a derived stage, and can't be moved.
        let rq1 = id_of(&txn, "SELECT id FROM res_replacement_requests WHERE source_id = 'rq1'").await;
        let rq2 = id_of(&txn, "SELECT id FROM res_replacement_requests WHERE source_id = 'rq2'").await;
        let (r1, r2) = (fetch(&txn, &scope, rq1).await.unwrap(), fetch(&txn, &scope, rq2).await.unwrap());
        assert_eq!((r1.origin.as_str(), r1.stage, r2.origin.as_str(), r2.stage), ("import", Some(ReplacementStage::PoConfirmed), "import", Some(ReplacementStage::Submitted)));
        assert!(forward_in(&txn, a, &scope, rq2, &StepRequest { version: 1 }, now).await.is_err(), "imported history is read-only");
        // A request needs a reason, a named part for a part, and no second open request for the same thing.
        assert!(create_in(&txn, a, &scope, &ReplacementNew { reason: " ".into(), ..new(old, ReplacementScope::Whole, None) }, now).await.is_err());
        assert!(create_in(&txn, a, &scope, &new(old, ReplacementScope::Part, None), now).await.is_err() && create_in(&txn, a, &scope, &new(old, ReplacementScope::Whole, Some("Gasket")), now).await.is_err());
        let id = create_in(&txn, a, &scope, &new(old, ReplacementScope::Whole, None), now - chrono::Duration::days(3)).await.unwrap();
        assert!(matches!(create_in(&txn, a, &scope, &new(old, ReplacementScope::Part, Some("Gasket")), now).await, Err(AppError::Conflict(_))), "a whole request covers the parts");
        let stage = || async { fetch(&txn, &scope, id).await.unwrap() };
        assert_eq!((stage().await.stage, stage().await.version, stage().await.zone_id), (Some(ReplacementStage::Submitted), 1, Some(z1)));
        // Approval is not a purchase and a purchase is not an installation: no skipping.
        assert!(forward_in(&txn, a, &scope, id, &StepRequest { version: 1 }, now).await.is_err(), "not yet approved");
        let po = |v| PoRequest { po_reference: "PO-SYN-1".into(), confirmed_at: now - chrono::Duration::hours(1), version: v };
        assert!(po_in(&txn, a, &scope, id, &po(1), now).await.is_err());
        let spec = EquipmentSpec { brand: Some("Acme".into()), ..spec("Unit one (new)") };
        let inst = |v, spec: Option<EquipmentSpec>| InstalledRequest { installed_at: now, new_equipment: spec, version: v };
        assert!(installed_in(&txn, a, &scope, id, &inst(1, None), now).await.is_err(), "approval alone never installs");
        assert!(decide_in(&txn, b, &scope, id, &ReplacementDecide { approve: true, notes: String::new(), version: 9 }, now).await.is_err(), "a stale version is a 409");
        decide_in(&txn, b, &scope, id, &ReplacementDecide { approve: true, notes: "Go ahead".into(), version: 1 }, now - chrono::Duration::days(2)).await.unwrap();
        assert_eq!(stage().await.stage, Some(ReplacementStage::Approved));
        assert!(po_in(&txn, a, &scope, id, &po(2), now).await.is_err(), "approved is not forwarded");
        assert!(installed_in(&txn, a, &scope, id, &inst(2, None), now).await.is_err());
        forward_in(&txn, a, &scope, id, &StepRequest { version: 2 }, now - chrono::Duration::days(1)).await.unwrap();
        assert!(installed_in(&txn, a, &scope, id, &inst(3, None), now).await.is_err(), "forwarded is not purchased");
        assert!(po_in(&txn, a, &scope, id, &PoRequest { po_reference: " ".into(), ..po(3) }, now).await.is_err() && po_in(&txn, a, &scope, id, &PoRequest { confirmed_at: now + chrono::Duration::hours(1), ..po(3) }, now).await.is_err());
        po_in(&txn, a, &scope, id, &po(3), now).await.unwrap();
        let r = stage().await;
        assert_eq!((r.stage, r.po_confirmed, r.po_reference.as_deref(), r.purchase_ref.is_none(), r.installed_at.is_none()), (Some(ReplacementStage::PoConfirmed), Some(true), Some("PO-SYN-1"), true, true), "purchased, not installed");
        assert!(installed_in(&txn, a, &scope, id, &InstalledRequest { installed_at: now - chrono::Duration::days(1), ..inst(4, None) }, now).await.is_err(), "not before the purchase order");
        assert!(installed_in(&txn, a, &scope, id, &InstalledRequest { installed_at: now + chrono::Duration::hours(1), ..inst(4, None) }, now).await.is_err(), "not in the future");
        installed_in(&txn, a, &scope, id, &inst(4, Some(spec)), now).await.unwrap();
        let r = stage().await;
        let new_id = r.new_equipment_id.expect("the new record");
        assert_eq!(r.installed_by, Some(a), "the row names who installed it");
        assert_eq!((r.stage, r.verified_at.is_none()), (Some(ReplacementStage::Installed), true), "installed is not verified");
        // The old record is retired and points to the new one; its history stays; the new one is native in the same zone and room.
        let o = row::<Value>(&txn, "SELECT to_jsonb(e) AS j FROM res_equipment e WHERE id = $1", vec![old.into()]).await.unwrap().unwrap();
        assert!(o["retired_at"].is_string() && o["replaced_by"] == json!(new_id) && o["label"] == "Unit one" && o["status"] == "ok", "retired, not edited");
        let nw = row::<Value>(&txn, "SELECT to_jsonb(e) AS j FROM res_equipment e WHERE id = $1", vec![new_id.into()]).await.unwrap().unwrap();
        assert!(nw["origin"] == "native" && nw["zone_id"] == o["zone_id"] && nw["room_id"] == o["room_id"] && nw["retired_at"].is_null(), "{nw}");
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_asset_events WHERE equipment_id = '{old}' AND action = 'replaced' AND origin = 'native'")).await, 1, "an event on the old record");
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_asset_events WHERE equipment_id = '{new_id}' AND action = 'installed'")).await, 1, "and on the new one");
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_asset_events WHERE equipment_id = '{old}' AND origin = 'import'")).await, 2, "the imported history is still there");
        let seen = for_device(&txn, old).await.unwrap();
        assert!(seen.iter().any(|r| r.origin == "import") && seen.iter().any(|r| r.id == id), "the old record's requests are still readable");
        assert_eq!(super::super::residential_assets::detail_in(&txn, &scope, false, new_id).await.unwrap().replaces, Some(old), "the new unit points back");
        assert_eq!(super::super::residential_assets::detail_in(&txn, &scope, false, old).await.unwrap().replaces, None);
        // Cancelling is over once it is installed; the installer can't verify, someone else can.
        assert!(cancel_in(&txn, a, &scope, id, &CancelRequest { reason: "oops".into(), version: 5 }, now).await.is_err());
        assert!(verify_in(&txn, a, &scope, id, &StepRequest { version: 5 }, now).await.is_err(), "the installer can't verify");
        verify_in(&txn, b, &scope, id, &StepRequest { version: 5 }, now).await.unwrap();
        let r = stage().await;
        assert_eq!((r.stage, r.version, r.verified_at.is_some()), (Some(ReplacementStage::Verified), 6, true));
        assert!(forward_in(&txn, a, &scope, id, &StepRequest { version: 6 }, now).await.is_err() && cancel_in(&txn, a, &scope, id, &CancelRequest { reason: "late".into(), version: 6 }, now).await.is_err());
        // Cancelling before installation needs a reason.
        let dev2 = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e4'").await;
        let zone_of_dev2: Option<Uuid> = row(&txn, "SELECT to_jsonb(zone_id) AS j FROM res_equipment WHERE id = $1", vec![dev2.into()]).await.unwrap();
        assert!(zone_of_dev2.is_some());
        let part = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e2'").await;
        let c = create_in(&txn, a, &scope, &new(part, ReplacementScope::Part, Some("gasket")), now).await.unwrap();
        assert!(cancel_in(&txn, a, &scope, c, &CancelRequest { reason: " ".into(), version: 1 }, now).await.is_err());
        cancel_in(&txn, a, &scope, c, &CancelRequest { reason: "Not needed".into(), version: 1 }, now).await.unwrap();
        assert_eq!(fetch(&txn, &scope, c).await.unwrap().stage, Some(ReplacementStage::Cancelled));
        assert!(decide_in(&txn, b, &scope, c, &ReplacementDecide { approve: true, notes: String::new(), version: 2 }, now).await.is_err(), "cancelled is closed");
        // A part replacement records no new equipment.
        let p = create_in(&txn, a, &scope, &new(part, ReplacementScope::Part, Some("gasket")), now).await.unwrap();
        decide_in(&txn, b, &scope, p, &ReplacementDecide { approve: true, notes: String::new(), version: 1 }, now).await.unwrap();
        forward_in(&txn, a, &scope, p, &StepRequest { version: 2 }, now).await.unwrap();
        po_in(&txn, a, &scope, p, &PoRequest { po_reference: "PO-SYN-2".into(), confirmed_at: now, version: 3 }, now).await.unwrap();
        assert!(installed_in(&txn, a, &scope, p, &InstalledRequest { installed_at: now, new_equipment: Some(spec_for_part()), version: 4 }, now).await.is_err());
        installed_in(&txn, a, &scope, p, &InstalledRequest { installed_at: now, new_equipment: None, version: 4 }, now).await.unwrap();
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_equipment WHERE id = '{part}' AND retired_at IS NULL AND replaced_by IS NULL")).await, 1, "a part replacement leaves the device in service");
        // A rejection needs its notes and closes the request.
        let rj = create_in(&txn, a, &scope, &new(dev2, ReplacementScope::Whole, None), now).await.unwrap();
        assert!(decide_in(&txn, b, &scope, rj, &ReplacementDecide { approve: false, notes: " ".into(), version: 1 }, now).await.is_err());
        decide_in(&txn, b, &scope, rj, &ReplacementDecide { approve: false, notes: "Repair instead".into(), version: 1 }, now).await.unwrap();
        assert_eq!(fetch(&txn, &scope, rj).await.unwrap().stage, Some(ReplacementStage::Rejected));
        // Follow-ups: native, with their own version; done once.
        let f = followup_in(&txn, a, &scope, id, &FollowupNew { responsible_user_id: Some(b), due_date: Some("2026-12-31".parse().unwrap()), note: "Dispose of the old unit".into() }, now).await.unwrap();
        assert_eq!((f.request_id, f.version, f.done_at.is_none(), f.note.as_str()), (Some(id), 1, true, "Dispose of the old unit"));
        assert!(followup_in(&txn, a, &scope, id, &FollowupNew { responsible_user_id: None, due_date: None, note: " ".into() }, now).await.is_err());
        assert!(followup_in(&txn, a, &scope, id, &FollowupNew { responsible_user_id: Some(Uuid::new_v4()), due_date: None, note: "x".into() }, now).await.is_err());
        assert!(matches!(followup_done_in(&txn, a, &scope, f.id, &StepRequest { version: 4 }, now).await, Err(AppError::Conflict(_))));
        assert!(followup_done_in(&txn, a, &scope, f.id, &StepRequest { version: 1 }, now).await.unwrap().done_at.is_some());
        assert!(matches!(followup_done_in(&txn, a, &scope, f.id, &StepRequest { version: 2 }, now).await, Err(AppError::Conflict(_))));
        assert_eq!(followups(&txn, id).await.unwrap().len(), 1);
        // Every write left an audit row, and the reasons and notes sit there sealed.
        for action in ["create", "decide", "forward", "po", "installed", "verify", "cancel"] {
            assert!(audits(&txn, "res_replacement_requests", action).await >= 1, "{action}");
        }
        assert!(audits(&txn, "res_replacement_followups", "create").await == 1 && audits(&txn, "res_replacement_followups", "done").await == 1);
        assert_eq!(audits(&txn, "res_equipment", "retire").await, 1);
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_audit_events WHERE after::text LIKE '%Synthetic wear%' OR after::text LIKE '%Not needed%' OR after::text LIKE '%Repair instead%' OR after::text LIKE '%Dispose of%'").await, 0);
        txn.rollback().await.unwrap();
    }

    fn spec_for_part() -> EquipmentSpec {
        spec("Should not exist")
    }

    #[tokio::test]
    async fn the_list_filters_by_stage_and_zone_and_a_scoped_account_sees_only_its_zones() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (a, _) = accounts(&txn).await;
        let now = chrono::Utc::now();
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let e2 = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e2'").await;
        let native = create_in(&txn, a, &office(), &new(e2, ReplacementScope::Whole, None), now).await.unwrap();
        let all = list_in(&txn, &office(), &ListQuery::default()).await.unwrap();
        assert_eq!((all.total, all.items.len() as i64), (3, 3), "two imported and one native");
        let by_stage = |s: &'static str| {
            let txn = &txn;
            async move { list_in(txn, &office(), &ListQuery { stage: Some(s.into()), ..Default::default() }).await.unwrap() }
        };
        assert_eq!(by_stage("Verified").await.total, 0, "a stage nobody has");
        assert_eq!((by_stage("POCONFIRMED").await.total, by_stage("Submitted").await.total), (1, 2), "the imported PO, and the imported and native submitted ones");
        assert!(list_in(&txn, &office(), &ListQuery { stage: Some("later".into()), ..Default::default() }).await.is_err());
        assert_eq!(list_in(&txn, &office(), &ListQuery { zone: Some(z1), ..Default::default() }).await.unwrap().total, 2, "rq1 (e1) and the native one (e2); rq2 has no matched device");
        // Scoped to a zone linked to a map area: the unmatched imported request and other zones are invisible (404 for one record).
        let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
        txn.execute(st("INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ($1, 'Test map', '/x.svg')", vec![map.into()])).await.unwrap();
        txn.execute(st("INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ($1, $2, 'Test zone', 'MajorResidential')", vec![area.into(), map.into()])).await.unwrap();
        txn.execute(st("UPDATE res_zones SET spatial_area_id = $2 WHERE id = $1", vec![z1.into(), area.into()])).await.unwrap();
        let scoped = Scope { areas: vec![], allowed: Some(HashSet::from([area])) };
        let mine = list_in(&txn, &scoped, &ListQuery { limit: Some(1), ..Default::default() }).await.unwrap();
        assert_eq!((mine.total, mine.items.len()), (2, 1), "the limit applies after the scope");
        let rq2 = id_of(&txn, "SELECT id FROM res_replacement_requests WHERE source_id = 'rq2'").await;
        assert!(matches!(fetch(&txn, &scoped, rq2).await, Err(AppError::NotFound(_))));
        assert!(matches!(forward_in(&txn, a, &scoped, rq2, &StepRequest { version: 1 }, now).await, Err(AppError::NotFound(_))));
        assert!(fetch(&txn, &scoped, native).await.is_ok());
        txn.rollback().await.unwrap();
    }

    // ---- Phase 17: the link to a Financial purchase ----

    async fn purchase_in(txn: &sea_orm::DatabaseTransaction, project: Uuid, name: &str) -> Uuid {
        txn.query_one(st("INSERT INTO bmp_purchases (origin, project_id, item_name, stage, actual_cents, full_includes_charges) VALUES ('native', $1, $2, 'quote', 100, false) RETURNING id", vec![project.into(), name.into()]))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap()
    }

    /// An empty Financial side inside the transaction.
    #[tokio::test]
    async fn a_replacement_links_to_a_purchase_by_reference_only_and_only_the_financial_side_can_see_it() {
        use crate::services::financial_links as links;
        use crate::services::financial_write::tests::{project, who};
        use crate::services::financial_write::create_project;
        use shared::UserRole;
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture_with_financial(&db).await;
        let (a, _) = accounts(&txn).await;
        let (scope, now) = (office(), chrono::Utc::now());
        let e2 = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e2'").await;
        let rq = create_in(&txn, a, &scope, &new(e2, ReplacementScope::Whole, None), now).await.unwrap();
        let all = [Permission::ViewFinancial, Permission::EditFinancial, Permission::WorkResidential, Permission::ViewResidential, Permission::AccessMaintenance];
        let editor = who(UserRole::OfficeAdmin, &all, a);
        let pr = create_project(&txn, &editor, &project("Tower")).await.unwrap();
        let (cement, paint) = (purchase_in(&txn, pr, "Cement").await, purchase_in(&txn, pr, "Paint").await);
        let without = |drop: Permission| who(UserRole::OfficeAdmin, &all.iter().copied().filter(|p| *p != drop).collect::<Vec<_>>(), a);
        // Rights on both sides, each one needed.
        assert!(matches!(links::link_replacement(&txn, &without(Permission::EditFinancial), &scope, rq, Some(cement)).await, Err(AppError::Forbidden(_))), "no EditFinancial");
        assert!(matches!(links::link_replacement(&txn, &without(Permission::WorkResidential), &scope, rq, Some(cement)).await, Err(AppError::Forbidden(_))), "no WorkResidential");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_replacement_links").await, 0);
        links::link_replacement(&txn, &editor, &scope, rq, Some(cement)).await.unwrap();
        let seen = |me: &CurrentUser| {
            let (txn, scope) = (&txn, &scope);
            let me = CurrentUser(me.0.clone());
            async move {
                let mut r = fetch(txn, scope, rq).await.unwrap();
                links::fill_replacements(txn, &me, std::slice::from_mut(&mut r)).await.unwrap();
                r
            }
        };
        let r = seen(&editor).await;
        assert_eq!((r.purchase_ref.as_deref(), r.purchase_id), (Some("Cement \u{b7} Tower"), Some(cement)));
        // The stored column is never written, and the typed PO reference is untouched.
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_replacement_requests WHERE id = '{rq}' AND purchase_ref IS NOT NULL")).await, 0);
        assert!(r.po_reference.is_none());
        // D-95: no Financial View, no sign that a link exists.
        let blind = CurrentUser(shared::User { permissions: editor.0.permissions.iter().copied().filter(|p| !matches!(p, Permission::ViewFinancial | Permission::AccessFinancial)).collect(), ..editor.0.clone() });
        let r = seen(&blind).await;
        assert_eq!((r.purchase_ref, r.purchase_id), (None, None));
        // Relinking replaces; unlinking twice is fine; the history holds ids only.
        links::link_replacement(&txn, &editor, &scope, rq, Some(cement)).await.unwrap();
        links::link_replacement(&txn, &editor, &scope, rq, Some(paint)).await.unwrap();
        assert_eq!((n(&txn, "SELECT count(*) AS n FROM fin_replacement_links").await, seen(&editor).await.purchase_id), (1, Some(paint)));
        links::link_replacement(&txn, &editor, &scope, rq, None).await.unwrap();
        links::link_replacement(&txn, &editor, &scope, rq, None).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_replacement_links").await, 0);
        assert_eq!((audits(&txn, "res_replacement_requests", "link_purchase").await, audits(&txn, "res_replacement_requests", "unlink_purchase").await), (2, 1), "a repeat changes nothing, so it writes nothing");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_audit_events WHERE action IN ('link_purchase', 'unlink_purchase') AND (before::text LIKE '%Cement%' OR after::text LIKE '%Paint%' OR after::text LIKE '%Tower%')").await, 0);
        assert_eq!(n(&txn, &format!("SELECT count(*) AS n FROM res_audit_events WHERE action = 'link_purchase' AND after::text LIKE '%{paint}%'")).await, 1);
        // A missing purchase is a 404 in words.
        assert!(matches!(links::link_replacement(&txn, &editor, &scope, rq, Some(Uuid::new_v4())).await, Err(AppError::NotFound(m)) if m == links::NO_PURCHASE));
        // A cancelled request can't be linked, but can always be unlinked.
        links::link_replacement(&txn, &editor, &scope, rq, Some(cement)).await.unwrap();
        cancel_in(&txn, a, &scope, rq, &CancelRequest { reason: "Not needed".into(), version: 1 }, now).await.unwrap();
        assert!(matches!(links::link_replacement(&txn, &editor, &scope, rq, Some(paint)).await, Err(AppError::Conflict(m)) if m == "A cancelled request can't be linked."));
        links::link_replacement(&txn, &editor, &scope, rq, None).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_replacement_links").await, 0);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_linked_purchase_cannot_be_deleted_and_the_purchase_read_lists_only_what_the_caller_can_open() {
        use crate::services::financial_links as links;
        use crate::services::financial_purchase::delete_purchases;
        use crate::services::financial_write::tests::{project, who};
        use crate::services::financial_write::create_project;
        use shared::financial::{BulkDeleteRequest, VersionedId};
        use shared::UserRole;
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture_with_financial(&db).await;
        let (a, _) = accounts(&txn).await;
        let (scope, now) = (office(), chrono::Utc::now());
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let e2 = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e2'").await;
        let rq = create_in(&txn, a, &scope, &new(e2, ReplacementScope::Whole, None), now).await.unwrap();
        let all = [Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial, Permission::WorkResidential, Permission::ViewResidential, Permission::AccessMaintenance];
        let editor = who(UserRole::OfficeAdmin, &all, a);
        let pr = create_project(&txn, &editor, &project("Tower")).await.unwrap();
        let (linked, free) = (purchase_in(&txn, pr, "Cement").await, purchase_in(&txn, pr, "Paint").await);
        links::link_replacement(&txn, &editor, &scope, rq, Some(linked)).await.unwrap();
        // D-96: the whole request is refused, naming the linked purchase, and nothing is deleted.
        let both = BulkDeleteRequest { items: vec![VersionedId { id: free, version: 1 }, VersionedId { id: linked, version: 1 }], reason: "Mistake".into() };
        assert!(matches!(delete_purchases(&txn, &editor, pr, &both).await, Err(AppError::Conflict(m)) if m == "Cement is linked to a replacement request. Unlink it there first."));
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM bmp_purchases").await, 2, "nothing was deleted");
        // The read: the office sees the request; someone without Residential View, or in another zone, sees an empty list.
        let found = links::purchase_links(&txn, &editor, &scope, linked).await.unwrap().replacements;
        assert_eq!(found.iter().map(|r| (r.id, r.label.as_deref(), r.stage)).collect::<Vec<_>>(), vec![(rq, Some("Filters"), Some(ReplacementStage::Submitted))]);
        let no_residential = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::AccessMaintenance], a);
        assert!(links::purchase_links(&txn, &no_residential, &scope, linked).await.unwrap().replacements.is_empty());
        let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
        txn.execute(st("INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ($1, 'Test map', '/x.svg')", vec![map.into()])).await.unwrap();
        txn.execute(st("INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ($1, $2, 'Other zone', 'MajorResidential')", vec![area.into(), map.into()])).await.unwrap();
        let elsewhere = Scope { areas: vec![], allowed: Some(HashSet::from([area])) };
        assert!(links::purchase_links(&txn, &editor, &elsewhere, linked).await.unwrap().replacements.is_empty(), "outside its zones");
        txn.execute(st("UPDATE res_zones SET spatial_area_id = $2 WHERE id = $1", vec![z1.into(), area.into()])).await.unwrap();
        assert_eq!(links::purchase_links(&txn, &editor, &elsewhere, linked).await.unwrap().replacements.len(), 1, "inside its zone");
        assert!(matches!(links::purchase_links(&txn, &editor, &scope, Uuid::new_v4()).await, Err(AppError::NotFound(_))));
        // A Site Monitor outside the request's zone can't link it (the zone scope answers 404).
        let outside = Scope { areas: vec![], allowed: Some(HashSet::from([Uuid::new_v4()])) };
        assert!(matches!(links::link_replacement(&txn, &editor, &outside, rq, Some(free)).await, Err(AppError::NotFound(_))));
        // Unlinked, the purchase deletes; and deleting a request removes its link.
        links::link_replacement(&txn, &editor, &scope, rq, None).await.unwrap();
        delete_purchases(&txn, &editor, pr, &BulkDeleteRequest { items: vec![VersionedId { id: linked, version: 1 }], reason: "Mistake".into() }).await.unwrap();
        links::link_replacement(&txn, &editor, &scope, rq, Some(free)).await.unwrap();
        txn.execute(st("DELETE FROM res_replacement_requests WHERE id = $1", vec![rq.into()])).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_replacement_links").await, 0, "the link goes with the request");
        txn.rollback().await.unwrap();
    }
}
