//! Phase 12A: the Residential equipment register and its asset events. Imported equipment is read-only history:
//! it can be retired (or replaced, see `residential_replace`) but never edited. Native equipment is editable with
//! a version check. Every write leaves an audit row. Zone scope is applied in SQL before any limit; a record
//! outside the person's zones is a 404. Installers, actors and the retirement reason are personal text: names
//! show only with ManageResidential, notes and reasons open for anyone who can see the record.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential::{manila_today, EOL_WARNING_DAYS};
use shared::residential_assets::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::{audit, plain, require_reach, seal_text, writable_zone, EQUIPMENT, VISIBLE};
use super::residential_work::changed;
use super::{count, need, notify, row, rows, st, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/equipment", get(list).post(create))
        .route("/maintenance/residential/equipment/categories", get(categories))
        .route("/maintenance/residential/equipment/{id}", get(detail).patch(update))
        .route("/maintenance/residential/equipment/{id}/retire", post(retire))
        .route("/maintenance/residential/equipment/{id}/events", post(add_event))
}

/// A person's name from sealed text: only ManageResidential sees it.
pub(crate) fn person(manager: bool, v: Value) -> AppResult<String> {
    Ok(if !manager {
        "Restricted".into()
    } else {
        Some(plain(v)?).filter(|s| !s.is_empty()).unwrap_or_else(|| "\u{2014}".into())
    })
}

pub(crate) fn page_args(limit: Option<i64>, offset: Option<i64>) -> (i64, i64) {
    (limit.unwrap_or(100).clamp(1, 500), offset.unwrap_or(0).max(0))
}

const FROM: &str = "res_equipment r LEFT JOIN res_zones z ON z.id = r.zone_id LEFT JOIN res_rooms rm ON rm.id = r.room_id";
const COLS: &str = "jsonb_build_object('id', r.id, 'zone_id', z.id, 'zone_name', z.name, 'room_id', r.room_id, 'room_label', COALESCE(rm.label_sealed, r.room_raw_sealed), 'label', r.label, \
    'category', r.category, 'brand', r.brand, 'serial_or_batch', r.serial_or_batch, 'quantity', r.quantity, 'tracked', r.tracked, 'status', r.status, 'install_date', r.install_date, \
    'eol_date', r.eol_date, 'origin', r.origin, 'version', r.version, 'retired_at', r.retired_at, 'replaced_by', r.replaced_by)";

/// The row as the API shows it: the room's sealed label opened (rooms are named for anyone who can see the record).
fn shown(mut j: Value) -> AppResult<EquipmentRow> {
    j["room_label"] = Value::String(plain(j["room_label"].take())?);
    serde_json::from_value(j).map_err(super::internal)
}

pub(crate) async fn fetch(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<EquipmentRow> {
    let j: Value = row(db, &format!("SELECT {COLS} AS j FROM {FROM} WHERE r.id = $2 AND {VISIBLE}"), vec![scope.sql(), id.into()]).await?.ok_or_else(|| AppError::not_found("equipment"))?;
    shown(j)
}

// ------------------------------------------------------------------ list

#[derive(Deserialize, Default)]
pub struct ListQuery {
    zone: Option<Uuid>,
    room: Option<Uuid>,
    /// `?category=` is taken by the Maintenance gate (General or Residential), so this filter has its own name.
    #[serde(rename = "equipment_category")]
    category: Option<String>,
    status: Option<String>,
    /// past, soon or none.
    eol: Option<String>,
    brand: Option<String>,
    serial: Option<String>,
    tracked: Option<bool>,
    retired: Option<bool>,
    q: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

/// The WHERE for a list query (after the zone-scope clause) and its parameters, `$1` being the scope.
fn filters(q: &ListQuery, scope: &Scope, today: NaiveDate) -> AppResult<(String, Vec<sea_orm::Value>)> {
    let mut p: Vec<sea_orm::Value> = vec![scope.sql()];
    let mut sql = String::new();
    let mut add = |cond: &str, vs: Vec<sea_orm::Value>| {
        let mut c = cond.to_string();
        for v in vs {
            p.push(v);
            c = c.replacen("{}", &format!("${}", p.len()), 1);
        }
        sql.push_str(&format!(" AND ({c})"));
    };
    let text = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    if let Some(z) = q.zone {
        add("z.id = {}", vec![z.into()]);
    }
    if let Some(r) = q.room {
        add("r.room_id = {}", vec![r.into()]);
    }
    if let Some(c) = text(&q.category) {
        add("lower(coalesce(r.category, '')) = lower({})", vec![c.into()]);
    }
    if let Some(s) = text(&q.status) {
        add("lower(coalesce(r.status, '')) = lower({})", vec![s.into()]);
    }
    match text(&q.eol).as_deref() {
        None => {}
        Some("past") => add("r.eol_date < {}", vec![today.into()]),
        Some("soon") => add("r.eol_date >= {} AND r.eol_date <= {}", vec![today.into(), (today + chrono::Duration::days(EOL_WARNING_DAYS)).into()]),
        Some("none") => add("r.eol_date IS NULL", vec![]),
        Some(_) => return Err(AppError::bad("eol must be past, soon or none.")),
    }
    if let Some(b) = text(&q.brand) {
        add("position(lower({}) in lower(coalesce(r.brand, ''))) > 0", vec![b.into()]);
    }
    if let Some(s) = text(&q.serial) {
        add("position(lower({}) in lower(coalesce(r.serial_or_batch, ''))) > 0", vec![s.into()]);
    }
    if let Some(t) = q.tracked {
        add("r.tracked = {}", vec![t.into()]);
    }
    if let Some(t) = q.retired {
        add(if t { "r.retired_at IS NOT NULL" } else { "r.retired_at IS NULL" }, vec![]);
    }
    if let Some(t) = text(&q.q) {
        add("position(lower({}) in lower(concat_ws(' ', r.label, r.category, r.brand, r.serial_or_batch))) > 0", vec![t.into()]);
    }
    Ok((sql, p))
}

pub(crate) async fn list_in(db: &impl ConnectionTrait, scope: &Scope, q: &ListQuery, today: NaiveDate) -> AppResult<Paged<EquipmentRow>> {
    let (filter, params) = filters(q, scope, today)?;
    let (limit, offset) = page_args(q.limit, q.offset);
    let total = count(db, &format!("SELECT count(*) AS n FROM {FROM} WHERE {VISIBLE}{filter}"), params.clone()).await?;
    let sql = format!("SELECT {COLS} AS j FROM {FROM} WHERE {VISIBLE}{filter} ORDER BY z.sort_order NULLS LAST, z.name, r.label, r.id LIMIT {limit} OFFSET {offset}");
    let items = rows::<Value>(db, &sql, params).await?.into_iter().map(shown).collect::<AppResult<_>>()?;
    Ok(Paged { items, total })
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Paged<EquipmentRow>>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(list_in(&state.db, &scope, &q, manila_today(Utc::now())).await?))
}

async fn categories(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<CategoryCount>>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let out = rows(
        &state.db,
        &format!("SELECT jsonb_build_object('category', r.category, 'count', count(*)) AS j FROM {EQUIPMENT} WHERE {VISIBLE} GROUP BY r.category ORDER BY lower(coalesce(r.category, '')), r.category"),
        vec![scope.sql()],
    )
    .await?;
    Ok(Json(out))
}

// ------------------------------------------------------------------ one record

pub(crate) async fn detail_in(db: &impl ConnectionTrait, scope: &Scope, manager: bool, id: Uuid) -> AppResult<EquipmentDetail> {
    let equipment = fetch(db, scope, id).await?;
    #[derive(Deserialize)]
    struct Extra {
        lifespan_days: Option<i32>,
        installed_by: Value,
        notes: Value,
        retired_reason: Value,
        parts: Vec<Value>,
    }
    let x: Extra = row(
        db,
        "SELECT jsonb_build_object('lifespan_days', lifespan_days, 'installed_by', installed_by_sealed, 'notes', notes_sealed, 'retired_reason', retired_reason_sealed, 'parts', parts) AS j FROM res_equipment WHERE id = $1",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("equipment"))?;
    let events: Vec<Value> = rows(
        db,
        "SELECT jsonb_build_object('id', e.id, 'equipment_id', e.equipment_id, 'label', COALESCE(e.label, q.label), 'action', e.action, 'custom_action', e.custom_action, 'work_order_id', e.work_order_id, \
         'task_id', e.task_id, 'at', e.at, 'at_raw', e.at_raw, 'origin', e.origin, 'actor', u.name, 'note', e.note_sealed) AS j \
         FROM res_asset_events e LEFT JOIN res_equipment q ON q.id = e.equipment_id LEFT JOIN users u ON u.id = e.actor WHERE e.equipment_id = $1 \
         ORDER BY e.at DESC NULLS LAST, e.created_at DESC, e.id LIMIT 200",
        vec![id.into()],
    )
    .await?;
    let events = events
        .into_iter()
        .map(|mut j| {
            j["actor"] = Value::String(match j["actor"].as_str() {
                None => "\u{2014}".into(),
                Some(n) if manager => n.to_string(),
                Some(_) => "Restricted".into(),
            });
            j["note"] = Value::String(plain(j["note"].take())?);
            serde_json::from_value(j).map_err(super::internal)
        })
        .collect::<AppResult<Vec<AssetEventRow>>>()?;
    let tasks: Vec<LinkedTask> = rows(
        db,
        "SELECT jsonb_build_object('id', t.id, 'label', t.label, 'status', t.status, 'work_order_id', t.work_order_id, \
         'order_date', COALESCE(o.scheduled_date, (o.completed_at AT TIME ZONE 'Asia/Manila')::date), 'equipment_action', t.equipment_action) AS j \
         FROM res_work_order_tasks t LEFT JOIN res_work_orders o ON o.id = t.work_order_id \
         WHERE t.equipment_id = $1 OR t.id IN (SELECT task_id FROM res_asset_events WHERE equipment_id = $1 AND task_id IS NOT NULL) ORDER BY o.scheduled_date DESC NULLS LAST, t.sort_order, t.id LIMIT 200",
        vec![id.into()],
    )
    .await?;
    let replacements = super::residential_replace::for_device(db, id).await?;
    let replaces: Option<Uuid> = row::<Value>(db, "SELECT jsonb_build_object('id', id) AS j FROM res_equipment WHERE replaced_by = $1 LIMIT 1", vec![id.into()]).await?.and_then(|j| j["id"].as_str().and_then(|s| s.parse().ok()));
    Ok(EquipmentDetail {
        equipment,
        lifespan_days: x.lifespan_days,
        installed_by: person(manager, x.installed_by)?,
        notes: plain(x.notes)?,
        retired_reason: plain(x.retired_reason)?,
        parts: x.parts,
        events,
        tasks,
        replacements,
        replaces,
    })
}

async fn detail(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<EquipmentDetail>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(detail_in(&state.db, &scope, user.0.can(Permission::ManageResidential), id).await?))
}

// ------------------------------------------------------------------ writes

fn blank(s: &Option<String>, what: &str, max: usize) -> AppResult<Option<String>> {
    let s = s.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if s.is_some_and(|s| s.chars().count() > max) {
        return Err(AppError::bad(format!("The {what} is too long (at most {max} characters).")));
    }
    Ok(s.map(str::to_string))
}

fn required(s: &str, what: &str, max: usize) -> AppResult<String> {
    blank(&Some(s.to_string()), what, max)?.ok_or_else(|| AppError::bad(format!("Give the equipment a {what}.")))
}

fn check_numbers(quantity: Option<i32>, lifespan: Option<i32>, install: Option<NaiveDate>, eol: Option<NaiveDate>) -> AppResult<()> {
    if quantity.is_some_and(|q| q < 1) || lifespan.is_some_and(|l| l < 1) {
        return Err(AppError::bad("The quantity and the lifespan must be at least 1."));
    }
    if let (Some(i), Some(e)) = (install, eol) {
        if e < i {
            return Err(AppError::bad("The end of life can't be before the install date."));
        }
    }
    Ok(())
}

fn parts_json(parts: &[String]) -> AppResult<Value> {
    let names: Vec<String> = parts.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    if names.len() > 100 || names.iter().any(|p| p.chars().count() > 120) {
        return Err(AppError::bad("A record lists at most 100 parts of 120 characters each."));
    }
    Ok(Value::Array(names.into_iter().map(|n| json!({ "name": n })).collect()))
}

async fn room_in_zone(db: &impl ConnectionTrait, room: Option<Uuid>, zone: Uuid) -> AppResult<()> {
    if let Some(r) = room {
        if count(db, "SELECT count(*) AS n FROM res_rooms WHERE id = $1 AND zone_id = $2", vec![r.into(), zone.into()]).await? == 0 {
            return Err(AppError::bad("That room isn't in the zone."));
        }
    }
    Ok(())
}

/// A new native record. `tracked` follows the quantity (a quantity above one is a batch, not one device).
pub(crate) async fn insert_native(db: &impl ConnectionTrait, actor: Uuid, zone: Uuid, room: Option<Uuid>, spec: &EquipmentSpec, now: DateTime<Utc>) -> AppResult<Uuid> {
    let label = required(&spec.label, "label", 200)?;
    let status = required(&spec.status, "status", 40)?;
    check_numbers(spec.quantity, spec.lifespan_days, spec.install_date, spec.eol_date)?;
    room_in_zone(db, room, zone).await?;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_equipment (origin, zone_id, room_id, room_raw_sealed, label, category, brand, serial_or_batch, quantity, tracked, status, install_date, eol_date, lifespan_days, \
             installed_by_sealed, notes_sealed, parts, created_by, created_at) \
             VALUES ('native', $1, $2, (SELECT label_sealed FROM res_rooms WHERE id = $2), $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) RETURNING id",
            vec![
                zone.into(), room.into(), label.clone().into(), blank(&spec.category, "category", 120)?.into(), blank(&spec.brand, "brand", 120)?.into(),
                blank(&spec.serial_or_batch, "serial or batch number", 120)?.into(), spec.quantity.into(), is_tracked(spec.quantity).into(), status.into(),
                spec.install_date.into(), spec.eol_date.into(), spec.lifespan_days.into(), seal_text(&spec.installed_by)?.into(), seal_text(&spec.notes)?.into(),
                parts_json(&spec.parts)?.into(), actor.into(), now.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The equipment could not be saved."))?
        .try_get("", "id")?;
    audit(db, actor, "res_equipment", id, "create", Value::Null, json!({ "zone_id": zone, "room_id": room, "label": label, "tracked": is_tracked(spec.quantity) }), "").await?;
    Ok(id)
}

async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<EquipmentNew>) -> AppResult<Json<EquipmentRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    writable_zone(&txn, &scope, req.zone_id).await?;
    let id = insert_native(&txn, user.0.id, req.zone_id, req.room_id, &req.spec, Utc::now()).await?;
    let out = fetch(&txn, &scope, id).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct Locked {
    zone_id: Option<Uuid>,
    origin: String,
    version: i32,
    retired: bool,
    quantity: Option<i32>,
    lifespan_days: Option<i32>,
    install_date: Option<NaiveDate>,
    eol_date: Option<NaiveDate>,
}

async fn lock(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<Locked> {
    let l: Locked = row(
        db,
        "SELECT jsonb_build_object('zone_id', zone_id, 'origin', origin, 'version', version, 'retired', retired_at IS NOT NULL, 'quantity', quantity, 'lifespan_days', lifespan_days, \
         'install_date', install_date, 'eol_date', eol_date) AS j FROM res_equipment WHERE id = $1 FOR UPDATE",
        vec![id.into()],
    )
    .await?
    .ok_or_else(|| AppError::not_found("equipment"))?;
    require_reach(db, scope, l.zone_id, "equipment").await?;
    Ok(l)
}

pub(crate) async fn update_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &EquipmentPatch) -> AppResult<EquipmentRow> {
    let l = lock(db, scope, id).await?;
    if l.origin != "native" {
        return Err(AppError::bad("Imported equipment is read-only history. Retire it or replace it instead."));
    }
    if l.version != req.version {
        return Err(changed("equipment record"));
    }
    if l.retired {
        return Err(AppError::bad("Retired equipment can't be edited."));
    }
    let zone = l.zone_id.ok_or_else(|| AppError::bad("This record has no zone."))?;
    let quantity = req.quantity.or(l.quantity);
    check_numbers(quantity, req.lifespan_days.or(l.lifespan_days), req.install_date.or(l.install_date), req.eol_date.or(l.eol_date))?;
    room_in_zone(db, req.room_id, zone).await?;
    let label = req.label.as_ref().map(|s| required(s, "label", 200)).transpose()?;
    let status = req.status.as_ref().map(|s| required(s, "status", 40)).transpose()?;
    let done = db
        .execute(st(
            "UPDATE res_equipment SET version = version + 1, room_id = COALESCE($3, room_id), room_raw_sealed = CASE WHEN $3::uuid IS NULL THEN room_raw_sealed ELSE (SELECT label_sealed FROM res_rooms WHERE id = $3) END, \
             label = COALESCE($4, label), category = COALESCE($5, category), brand = COALESCE($6, brand), serial_or_batch = COALESCE($7, serial_or_batch), quantity = COALESCE($8, quantity), \
             tracked = CASE WHEN $8::int IS NULL THEN tracked ELSE $9 END, status = COALESCE($10, status), install_date = COALESCE($11, install_date), eol_date = COALESCE($12, eol_date), \
             lifespan_days = COALESCE($13, lifespan_days), installed_by_sealed = CASE WHEN $14::jsonb IS NULL THEN installed_by_sealed ELSE $14::jsonb END, \
             notes_sealed = CASE WHEN $15::jsonb IS NULL THEN notes_sealed ELSE $15::jsonb END, parts = COALESCE($16::jsonb, parts) WHERE id = $1 AND version = $2",
            vec![
                id.into(), req.version.into(), req.room_id.into(), label.into(), blank(&req.category, "category", 120)?.into(), blank(&req.brand, "brand", 120)?.into(),
                blank(&req.serial_or_batch, "serial or batch number", 120)?.into(), req.quantity.into(), is_tracked(quantity).into(), status.into(), req.install_date.into(),
                req.eol_date.into(), req.lifespan_days.into(), req.installed_by.as_deref().map(seal_text).transpose()?.flatten().into(),
                req.notes.as_deref().map(seal_text).transpose()?.flatten().into(), req.parts.as_ref().map(|p| parts_json(p)).transpose()?.into(),
            ],
        ))
        .await?;
    if done.rows_affected() == 0 {
        return Err(changed("equipment record"));
    }
    audit(db, actor, "res_equipment", id, "update", json!({ "version": l.version }), json!({ "version": l.version + 1 }), "").await?;
    fetch(db, scope, id).await
}

async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<EquipmentPatch>) -> AppResult<Json<EquipmentRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = update_in(&txn, user.0.id, &scope, id, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// One thing that happened to an asset: an event row and its audit row. `note_sealed` is sealed by the caller.
pub(crate) async fn record_event(
    db: &impl ConnectionTrait, actor: Uuid, equipment: Uuid, action: &str, custom: Option<&str>, note_sealed: Option<Value>, order: Option<Uuid>, at: DateTime<Utc>,
) -> AppResult<Uuid> {
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO res_asset_events (equipment_id, label, action, custom_action, work_order_id, at, origin, actor, note_sealed) \
             VALUES ($1, (SELECT label FROM res_equipment WHERE id = $1), $2, $3, $4, $5, 'native', $6, $7) RETURNING id",
            vec![equipment.into(), action.into(), custom.map(str::to_string).into(), order.into(), at.into(), actor.into(), note_sealed.clone().into()],
        ))
        .await?
        .ok_or_else(|| AppError::bad("The event could not be saved."))?
        .try_get("", "id")?;
    audit(db, actor, "res_asset_events", id, "create", Value::Null, json!({ "equipment_id": equipment, "action": action, "work_order_id": order, "note_sealed": note_sealed }), "").await?;
    Ok(id)
}

pub(crate) async fn event_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &EventNew, now: DateTime<Utc>) -> AppResult<Uuid> {
    let l = lock(db, scope, id).await?;
    if l.retired {
        return Err(AppError::bad("Retired equipment takes no new events."));
    }
    let (action, custom) = check_asset_action(&req.action, &req.custom_action).map_err(AppError::bad)?;
    if let Some(order) = req.work_order_id {
        let ok = count(db, "SELECT count(*) AS n FROM res_work_orders WHERE id = $1 AND origin = 'native' AND zone_id IS NOT DISTINCT FROM $2", vec![order.into(), l.zone_id.into()]).await?;
        if ok == 0 {
            return Err(AppError::bad("That work order isn't native work in the equipment's zone."));
        }
    }
    record_event(db, actor, id, &action, custom.as_deref(), seal_text(&req.note)?, req.work_order_id, now).await
}

async fn add_event(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<EventNew>) -> AppResult<Json<AssetEventRow>> {
    need(&user, Permission::WorkResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let event = event_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    let d = detail_in(&txn, &scope, user.0.can(Permission::ManageResidential), id).await?;
    let out = d.events.into_iter().find(|e| e.id == event).ok_or_else(|| AppError::not_found("event"))?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// Retires a record (imported or native): it stays, with its history, and takes no new events.
pub(crate) async fn retire_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &RetireRequest, at: DateTime<Utc>) -> AppResult<EquipmentRow> {
    let reason = req.reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why the equipment is retired."));
    }
    let l = lock(db, scope, id).await?;
    if l.version != req.version {
        return Err(changed("equipment record"));
    }
    if l.retired {
        return Err(AppError::Conflict("This equipment is already retired.".into()));
    }
    retire_row(db, actor, id, l.version, reason, at, None).await?;
    record_event(db, actor, id, "retired", None, seal_text(reason)?, None, at).await?;
    fetch(db, scope, id).await
}

/// The retirement itself (no checks): used by `retire_in` and by a replacement's installation, which names the new record.
pub(crate) async fn retire_row(db: &impl ConnectionTrait, actor: Uuid, id: Uuid, version: i32, reason: &str, at: DateTime<Utc>, replaced_by: Option<Uuid>) -> AppResult<()> {
    let done = db
        .execute(st(
            "UPDATE res_equipment SET retired_at = $2, retired_by = $3, retired_reason_sealed = $4, replaced_by = $5, version = version + 1 WHERE id = $1 AND version = $6",
            vec![id.into(), at.into(), actor.into(), seal_text(reason)?.into(), replaced_by.into(), version.into()],
        ))
        .await?;
    if done.rows_affected() == 0 {
        return Err(changed("equipment record"));
    }
    audit(db, actor, "res_equipment", id, "retire", json!({ "retired": false, "version": version }), json!({ "retired": true, "replaced_by": replaced_by, "reason_sealed": seal_text(reason)? }), "").await

}

async fn retire(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<RetireRequest>) -> AppResult<Json<EquipmentRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let out = retire_in(&txn, user.0.id, &scope, id, &req, Utc::now()).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

/// Shared by the tests of this phase: the synthetic fixture in a rolled-back transaction, and real accounts to act as.
#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use crate::services::residential_import::{import_in, Options};
    use sea_orm::DatabaseTransaction;
    use sha2::{Digest, Sha256};

    pub const FIXTURE: &str = include_str!("../../../tests/fixtures/residential_synthetic.json");

    pub async fn fixture(db: &sea_orm::DatabaseConnection) -> DatabaseTransaction {
        fixture_emptying(db, false).await
    }

    /// The same, with the Financial tables emptied too. One TRUNCATE in `tables::ALL` order: two in a row lock the
    /// link table before the BMP tables and deadlock with the Financial tests running alongside.
    pub async fn fixture_with_financial(db: &sea_orm::DatabaseConnection) -> DatabaseTransaction {
        fixture_emptying(db, true).await
    }

    async fn fixture_emptying(db: &sea_orm::DatabaseConnection, financial: bool) -> DatabaseTransaction {
        let txn = db.begin().await.unwrap();
        let all: Vec<&str> = crate::tables::ALL
            .iter()
            .map(|(t, _)| *t)
            .filter(|t| t.starts_with("res_") || *t == "fin_replacement_links" || (financial && (t.starts_with("bmp_") || t.starts_with("fin_"))))
            .collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", all.join(", "))).await.unwrap();
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        txn
    }

    pub fn office() -> Scope {
        Scope { areas: vec![], allowed: None }
    }

    /// Two real, active accounts (they are foreign keys of `created_by` and friends). Asserted, never skipped.
    pub async fn accounts(txn: &DatabaseTransaction) -> (Uuid, Uuid) {
        let ids: Vec<Uuid> = txn.query_all(st("SELECT id FROM users WHERE is_active ORDER BY username LIMIT 2", vec![])).await.unwrap().iter().map(|r| r.try_get("", "id").unwrap()).collect();
        assert_eq!(ids.len(), 2, "the test database needs at least two active accounts (backend reset-sample makes them)");
        (ids[0], ids[1])
    }

    pub async fn id_of(txn: &DatabaseTransaction, sql: &str) -> Uuid {
        txn.query_one(st(sql, vec![])).await.unwrap().unwrap_or_else(|| panic!("fixture row missing: {sql}")).try_get("", "id").unwrap()
    }

    pub async fn n(db: &impl ConnectionTrait, sql: &str) -> i64 {
        count(db, sql, vec![]).await.unwrap()
    }

    pub async fn audits(txn: &DatabaseTransaction, entity: &str, action: &str) -> i64 {
        n(txn, &format!("SELECT count(*) AS n FROM res_audit_events WHERE entity = '{entity}' AND action = '{action}'")).await
    }

    pub async fn native_order(txn: &DatabaseTransaction, actor: Uuid, zone: Uuid, date: Option<NaiveDate>) -> Uuid {
        let new = shared::residential_work::WorkOrderNew {
            zone_id: zone, activity_type_id: None, scheduled_date: date, estimated_minutes: None, zone_wide: false, room_ids: vec![], task_labels: vec![], assignee_ids: vec![], notes: String::new(), reporter: String::new(),
        };
        super::super::residential_work::create_order_for_test(txn, actor, &new).await
    }

    pub fn spec(label: &str) -> EquipmentSpec {
        EquipmentSpec { label: label.into(), status: "ok".into(), category: Some("hvac".into()), ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::testkit::*;
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn the_list_filters_become_parameters_in_order_and_a_bad_eol_is_refused() {
        let scope = office();
        let today: NaiveDate = "2026-12-07".parse().unwrap();
        let q = ListQuery { category: Some(" HVAC ".into()), eol: Some("soon".into()), q: Some("x".into()), tracked: Some(false), ..Default::default() };
        let (sql, p) = filters(&q, &scope, today).unwrap();
        assert!(sql.contains("lower(coalesce(r.category, '')) = lower($2)") && sql.contains("r.eol_date >= $3 AND r.eol_date <= $4") && sql.contains("r.tracked = $5") && sql.contains("position(lower($6)"), "{sql}");
        assert_eq!(p.len(), 6, "the scope, the category, two dates, tracked and q, in order");
        assert!(filters(&ListQuery { eol: Some("later".into()), ..Default::default() }, &scope, today).is_err());
        assert_eq!(filters(&ListQuery::default(), &scope, today).unwrap().0, "");
        assert_eq!(page_args(Some(9999), Some(-4)), (500, 0));
        assert_eq!(page_args(None, None), (100, 0));
    }

    #[test]
    fn numbers_and_names_are_checked_before_they_are_saved() {
        let d = |s: &str| s.parse::<NaiveDate>().ok();
        assert!(check_numbers(Some(0), None, None, None).is_err() && check_numbers(None, Some(0), None, None).is_err());
        assert!(check_numbers(Some(1), Some(1), d("2026-01-02"), d("2026-01-01")).is_err() && check_numbers(None, None, d("2026-01-02"), d("2026-01-02")).is_ok());
        assert!(required("  ", "label", 10).is_err() && required("ok", "label", 10).is_ok() && required(&"x".repeat(11), "label", 10).is_err());
        assert_eq!(parts_json(&[" Gasket ".into(), "".into()]).unwrap(), json!([{ "name": "Gasket" }]));
        assert!(parts_json(&vec!["a".to_string(); 101]).is_err());
        assert_eq!(person(false, json!("Tech A")).unwrap(), "Restricted");
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    #[tokio::test]
    async fn the_import_projects_one_event_per_qualifying_task_once_and_keeps_unmatched_labels() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        // t1, t4, t6, t7 and t8 name equipment or an action; t2, t3 and the orphan t5 name neither.
        let qualifying = n(&txn, "SELECT count(*) AS n FROM res_work_order_tasks t WHERE t.equipment_action IS NOT NULL OR t.equipment_id IS NOT NULL OR t.equipment_label IS NOT NULL").await;
        assert_eq!(qualifying, 5, "the fixture has five such tasks");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_asset_events WHERE origin = 'import'").await, 5);
        assert_eq!(n(&txn, "SELECT count(DISTINCT task_id) AS n FROM res_asset_events WHERE origin = 'import'").await, 5, "exactly one each");
        // Unmatched equipment keeps its id and label; its time is the order's (none here: the order isn't completed).
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_asset_events e WHERE e.equipment_id IS NULL AND e.equipment_source_id = 'e404' AND e.label = 'Gone' AND e.action = 'replaced' AND e.at IS NULL").await, 1);
        // The time is the parent order's completion; an unreadable one keeps its raw text and no invented time.
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_asset_events e JOIN res_work_order_tasks t ON t.id = e.task_id JOIN res_work_orders o ON o.id = t.work_order_id WHERE t.source_id = 't1' AND e.at = o.completed_at AND e.at IS NOT NULL").await, 1);
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_asset_events e JOIN res_work_order_tasks t ON t.id = e.task_id WHERE t.source_id = '8' AND e.at IS NULL AND e.at_raw = 'not a time' AND e.action IS NULL").await, 1);
        // A second import changes nothing.
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        crate::services::residential_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &crate::services::residential_import::Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_asset_events WHERE origin = 'import'").await, 5, "idempotent across two imports");
        // The tracked flag follows the quantity, for imported rows too.
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_equipment WHERE tracked = (coalesce(quantity, 1) <= 1)").await, n(&txn, "SELECT count(*) AS n FROM res_equipment").await);
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_equipment WHERE source_id = 'e2' AND NOT tracked").await, 1);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_equipment_list_filters_and_totals_agree_and_a_scoped_account_sees_only_its_zones() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let today: NaiveDate = "2026-12-07".parse().unwrap();
        let all = list_in(&txn, &office(), &ListQuery::default(), today).await.unwrap();
        assert!(all.total >= 5 && all.items.len() as i64 == all.total, "five imported records at least");
        let ids: Vec<Uuid> = all.items.iter().map(|e| e.id).collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
        // Every filter: the total equals the rows when everything fits one page, and a one-row page keeps the total.
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let cases: Vec<(&str, ListQuery)> = vec![
            ("zone", ListQuery { zone: Some(z1), ..Default::default() }),
            ("category", ListQuery { category: Some("HVAC".into()), ..Default::default() }),
            ("status", ListQuery { status: Some("OK".into()), ..Default::default() }),
            ("eol past", ListQuery { eol: Some("past".into()), ..Default::default() }),
            ("eol none", ListQuery { eol: Some("none".into()), ..Default::default() }),
            ("brand", ListQuery { brand: Some("acm".into()), ..Default::default() }),
            ("serial", ListQuery { serial: Some("sn-".into()), ..Default::default() }),
            ("untracked", ListQuery { tracked: Some(false), ..Default::default() }),
            ("q", ListQuery { q: Some("unit".into()), ..Default::default() }),
        ];
        for (name, q) in cases {
            let page = list_in(&txn, &office(), &q, today).await.unwrap();
            assert_eq!(page.items.len() as i64, page.total, "{name}");
            let one = list_in(&txn, &office(), &ListQuery { limit: Some(1), ..q }, today).await.unwrap();
            assert_eq!((one.total, one.items.len() as i64), (page.total, page.total.min(1)), "{name}: the total ignores the page");
        }
        let by = |q: ListQuery| {
            let txn = &txn;
            async move { list_in(txn, &office(), &q, today).await.unwrap() }
        };
        assert_eq!(by(ListQuery { category: Some("hvac".into()), ..Default::default() }).await.total, n(&txn, "SELECT count(*) AS n FROM res_equipment WHERE lower(category) = 'hvac'").await);
        assert_eq!(by(ListQuery { serial: Some("sn-".into()), ..Default::default() }).await.items.len(), 1, "e1 only");
        assert_eq!(by(ListQuery { tracked: Some(false), ..Default::default() }).await.items.len(), 1, "the filters batch only");
        assert_eq!(by(ListQuery { eol: Some("none".into()), ..Default::default() }).await.items.len() as i64, n(&txn, "SELECT count(*) AS n FROM res_equipment WHERE eol_date IS NULL").await);
        // The order is zone, label, id: stable across two reads.
        assert_eq!(by(ListQuery::default()).await.items.iter().map(|e| e.id).collect::<Vec<_>>(), ids);
        // Categories count what the person can see.
        let cats: Vec<CategoryCount> = rows(&txn, &format!("SELECT jsonb_build_object('category', r.category, 'count', count(*)) AS j FROM {EQUIPMENT} WHERE {VISIBLE} GROUP BY r.category"), vec![office().sql()]).await.unwrap();
        assert_eq!(cats.iter().map(|c| c.count).sum::<i64>(), all.total);
        // A zone-scoped account sees only the equipment of the zones linked to its areas; the rest is a 404.
        let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
        txn.execute(st("INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ($1, 'Test map', '/x.svg')", vec![map.into()])).await.unwrap();
        txn.execute(st("INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ($1, $2, 'Test zone', 'MajorResidential')", vec![area.into(), map.into()])).await.unwrap();
        txn.execute(st("UPDATE res_zones SET spatial_area_id = $2 WHERE id = $1", vec![z1.into(), area.into()])).await.unwrap();
        let scoped = Scope { areas: vec![], allowed: Some(HashSet::from([area])) };
        let mine = list_in(&txn, &scoped, &ListQuery::default(), today).await.unwrap();
        assert!(mine.total >= 1 && mine.total < all.total && mine.items.iter().all(|e| e.zone_id == Some(z1)), "only z1");
        assert_eq!(list_in(&txn, &scoped, &ListQuery { limit: Some(1), ..Default::default() }, today).await.unwrap().total, mine.total, "scope is applied before the limit");
        let outside = all.items.iter().find(|e| e.zone_id != Some(z1)).expect("equipment in another zone").id;
        assert!(matches!(fetch(&txn, &scoped, outside).await, Err(AppError::NotFound(_))));
        assert!(matches!(detail_in(&txn, &scoped, false, outside).await, Err(AppError::NotFound(_))));
        let room = id_of(&txn, "SELECT id FROM res_rooms WHERE zone_id <> (SELECT id FROM res_zones WHERE source_id = 'z1') LIMIT 1").await;
        assert_eq!(list_in(&txn, &scoped, &ListQuery { room: Some(room), ..Default::default() }, today).await.unwrap().total, 0, "a room outside the scope shows nothing");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn native_equipment_is_edited_with_a_version_imported_equipment_is_only_retired_and_everything_is_audited() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (a, b) = accounts(&txn).await;
        let scope = office();
        let now = Utc::now();
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        let room = id_of(&txn, "SELECT id FROM res_rooms WHERE zone_id = (SELECT id FROM res_zones WHERE source_id = 'z1') LIMIT 1").await;
        let other_room = id_of(&txn, "SELECT id FROM res_rooms WHERE zone_id <> (SELECT id FROM res_zones WHERE source_id = 'z1') LIMIT 1").await;
        assert!(insert_native(&txn, a, z1, Some(other_room), &spec("Bad room"), now).await.is_err(), "the room must be in the zone");
        assert!(insert_native(&txn, a, z1, None, &EquipmentSpec { label: " ".into(), ..spec("x") }, now).await.is_err());
        assert!(insert_native(&txn, a, z1, None, &EquipmentSpec { status: "".into(), ..spec("x") }, now).await.is_err(), "a status is stated, not invented");
        let id = insert_native(&txn, a, z1, Some(room), &EquipmentSpec { quantity: Some(4), notes: "Synthetic note".into(), installed_by: "Installer Q".into(), parts: vec!["Gasket".into()], ..spec("Filter batch") }, now).await.unwrap();
        let d = detail_in(&txn, &scope, true, id).await.unwrap();
        assert_eq!((d.equipment.origin.as_str(), d.equipment.tracked, d.equipment.version, d.notes.as_str(), d.installed_by.as_str()), ("native", false, 1, "Synthetic note", "Installer Q"));
        assert_eq!(detail_in(&txn, &scope, false, id).await.unwrap().installed_by, "Restricted");
        assert_eq!(d.parts.len(), 1);
        // A stale version is a 409; a good one bumps; the quantity drives `tracked`.
        assert!(matches!(update_in(&txn, a, &scope, id, &EquipmentPatch { version: 9, ..Default::default() }).await, Err(AppError::Conflict(_))));
        let up = update_in(&txn, a, &scope, id, &EquipmentPatch { version: 1, quantity: Some(1), label: Some("Single unit".into()), ..Default::default() }).await.unwrap();
        assert_eq!((up.version, up.tracked, up.label.as_deref()), (2, true, Some("Single unit")));
        // Imported records are history: no edit, but a retirement (a manager's decision with a reason).
        let old = id_of(&txn, "SELECT id FROM res_equipment WHERE source_id = 'e1'").await;
        assert!(update_in(&txn, a, &scope, old, &EquipmentPatch { version: 1, label: Some("Renamed".into()), ..Default::default() }).await.is_err());
        assert!(retire_in(&txn, b, &scope, old, &RetireRequest { version: 1, reason: " ".into() }, now).await.is_err());
        let r = retire_in(&txn, b, &scope, old, &RetireRequest { version: 1, reason: "Removed from the unit".into() }, now).await.unwrap();
        assert!(r.retired_at.is_some() && r.version == 2 && r.label.as_deref() == Some("Unit one"), "the imported values are untouched");
        assert!(matches!(retire_in(&txn, b, &scope, old, &RetireRequest { version: 2, reason: "again".into() }, now).await, Err(AppError::Conflict(_))));
        assert!(event_in(&txn, a, &scope, old, &EventNew { action: "inspected".into(), custom_action: String::new(), note: String::new(), work_order_id: None }, now).await.is_err(), "retired takes no new events");
        // Events: a known action, `other` described, the order native and in the zone.
        let ev = |action: &str, custom: &str, order| EventNew { action: action.into(), custom_action: custom.into(), note: "Synthetic event note".into(), work_order_id: order };
        assert!(event_in(&txn, a, &scope, id, &ev("dance", "", None), now).await.is_err() && event_in(&txn, a, &scope, id, &ev("other", "", None), now).await.is_err());
        let order = native_order(&txn, a, z1, None).await;
        let imported_order = id_of(&txn, "SELECT id FROM res_work_orders WHERE source_id = 'w1'").await;
        assert!(event_in(&txn, a, &scope, id, &ev("serviced", "", Some(imported_order)), now).await.is_err(), "imported work is not linked to");
        let e = event_in(&txn, a, &scope, id, &ev("Serviced", "", Some(order)), now).await.unwrap();
        event_in(&txn, a, &scope, id, &ev("other", "cleaned the coil", None), now + chrono::Duration::seconds(1)).await.unwrap();
        let d = detail_in(&txn, &scope, false, id).await.unwrap();
        assert_eq!(d.events.len(), 2);
        assert_eq!((d.events[0].action.as_deref(), d.events[0].custom_action.as_deref(), d.events[0].actor.as_str(), d.events[0].note.as_str()), (Some("other"), Some("cleaned the coil"), "Restricted", "Synthetic event note"), "newest first, names restricted");
        assert_eq!(d.events[1].id, e);
        // The history of the retired record is still readable, imported events included.
        let h = detail_in(&txn, &scope, false, old).await.unwrap();
        assert!(h.equipment.retired_at.is_some() && h.events.iter().any(|e| e.origin == "import") && h.events.iter().any(|e| e.action.as_deref() == Some("retired")) && !h.tasks.is_empty());
        assert_eq!(h.retired_reason, "Removed from the unit");
        // Every write left an audit row; reasons and notes sit there sealed.
        assert_eq!(audits(&txn, "res_equipment", "create").await, 1);
        assert_eq!((audits(&txn, "res_equipment", "update").await, audits(&txn, "res_equipment", "retire").await), (1, 1));
        assert!(audits(&txn, "res_asset_events", "create").await >= 3, "two events and the retirement");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM res_audit_events WHERE after::text LIKE '%Removed from the unit%' OR after::text LIKE '%Synthetic event note%'").await, 0);
        txn.rollback().await.unwrap();
    }
}
