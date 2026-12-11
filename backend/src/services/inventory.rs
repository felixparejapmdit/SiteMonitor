//! The materials ledger (Phase 29 / B4): stock movements, balances, reservations, and the reads the
//! Materials page needs (stock, requirements with their plans, the lookahead).
//!
//! - `post` is the only writer of `inv_balances`. It runs in the caller's transaction, locks the balance rows
//!   it touches in a fixed order, and writes the movement and the balances together.
//! - Reserved stock stays put: every exit from OnHand (issue, transfer, count correction) may take only what is
//!   free (on hand − held by active reservations), unless it is an issue against that reservation.
//! - Reserving locks the same OnHand row, so two reservations racing for the last stock are serialised and the
//!   second one is told its shortfall.
//! - Price-free: nothing here reads a price column (checked by a test).

use std::collections::HashMap;

use chrono::NaiveDate;
use sea_orm::{ConnectionTrait, QueryResult};
use shared::materials::*;
use shared::money::Qty;
use uuid::Uuid;

use crate::convert::{self, enc, try_dec};
use crate::error::{AppError, AppResult};
use crate::services::construction::st;

/// The project key of pooled stock (OnHand, Quarantine and Rejected belong to the location, not a project).
const POOLED: Uuid = Uuid::nil();

fn text(r: &QueryResult, c: &str) -> AppResult<String> {
    Ok(r.try_get::<String>("", c)?)
}

fn qty(r: &QueryResult, c: &str) -> AppResult<Qty> {
    Ok(Qty(r.try_get::<i64>("", c)?))
}

fn dec<T: serde::de::DeserializeOwned>(r: &QueryResult, c: &str, what: &str) -> AppResult<T> {
    try_dec(&text(r, c)?).ok_or_else(|| convert::unreadable(what))
}

fn bucket(r: &QueryResult, c: &str) -> AppResult<Option<Bucket>> {
    r.try_get::<Option<String>>("", c)?.map(|b| try_dec(&b).ok_or_else(|| convert::unreadable("stock movement"))).transpose()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Key {
    location: Uuid,
    bucket: Bucket,
    project: Uuid,
}

/// Creates the balance row at zero if needed, locks it and returns its quantity.
async fn lock<C: ConnectionTrait>(db: &C, item: Uuid, k: Key) -> AppResult<i64> {
    let vals = || vec![item.into(), k.location.into(), enc(&k.bucket).into(), k.project.into()];
    db.execute(st(
        "INSERT INTO inv_balances (item_id, location_id, bucket, work_item_id) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        vals(),
    ))
    .await?;
    let row = db
        .query_one(st(
            "SELECT qty_e4 FROM inv_balances WHERE item_id = $1 AND location_id = $2 AND bucket = $3 AND work_item_id = $4 FOR UPDATE",
            vals(),
        ))
        .await?
        .ok_or_else(|| AppError::not_found("stock balance"))?;
    Ok(row.try_get("", "qty_e4")?)
}

async fn add<C: ConnectionTrait>(db: &C, item: Uuid, k: Key, delta: i64) -> AppResult<()> {
    db.execute(st(
        "UPDATE inv_balances SET qty_e4 = qty_e4 + $5 WHERE item_id = $1 AND location_id = $2 AND bucket = $3 AND work_item_id = $4",
        vec![item.into(), k.location.into(), enc(&k.bucket).into(), k.project.into(), delta.into()],
    ))
    .await?;
    Ok(())
}

/// What active reservations hold of an item at a location (call with its OnHand row locked).
async fn held<C: ConnectionTrait>(db: &C, item: Uuid, location: Uuid) -> AppResult<i64> {
    let row = db
        .query_one(st(
            "SELECT COALESCE(SUM(qty_e4 - issued_e4), 0)::bigint AS n FROM inv_reservations WHERE item_id = $1 AND location_id = $2 AND state = 'Active'",
            vec![item.into(), location.into()],
        ))
        .await?;
    Ok(row.map(|r| r.try_get::<i64>("", "n")).transpose()?.unwrap_or(0))
}

/// The item's unit; refuses an item taken out of use.
pub async fn unit<C: ConnectionTrait>(db: &C, item: Uuid) -> AppResult<String> {
    let row = db
        .query_one(st("SELECT unit, active FROM inv_items WHERE id = $1", vec![item.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("item"))?;
    if !row.try_get::<bool>("", "active")? {
        return Err(AppError::bad("That item is no longer in use. Turn it back on in the catalogue first."));
    }
    text(&row, "unit")
}

async fn active_location<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<()> {
    let row = db.query_one(st("SELECT active FROM inv_locations WHERE id = $1", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("location"))?;
    if !row.try_get::<bool>("", "active")? {
        return Err(AppError::bad("That location is closed. Reopen it in the catalogue first."));
    }
    Ok(())
}

fn short(free: i64, wanted: i64, unit: &str) -> AppError {
    AppError::Conflict(format!(
        "Only {} {unit} is free here, so this is short by {} {unit}. Reserved stock stays with its project.",
        Qty(free.max(0)),
        Qty(wanted - free.max(0))
    ))
}

/// Records one movement and moves the balances with it. Returns the movement's id and whether it is new
/// (a repeated `client_event_id` returns the first one and changes nothing).
pub async fn post<C: ConnectionTrait>(db: &C, m: &MovementInput, actor: Uuid) -> AppResult<(Uuid, bool)> {
    if !m.qty.is_positive() {
        return Err(AppError::bad("Enter a quantity above zero."));
    }
    let reason = m.reason.trim();
    if m.kind.needs_reason() && reason.is_empty() {
        return Err(AppError::bad("Say why: a rejection or count correction needs a reason."));
    }
    if m.kind.needs_project() && m.work_item_id.is_none() {
        return Err(AppError::bad("Choose the project this stock is for."));
    }
    if (m.kind == MovementKind::Transfer) != m.to_location_id.is_some() || m.to_location_id == Some(m.location_id) {
        return Err(AppError::bad("A move needs another location to go to."));
    }
    if m.reservation_id.is_some() && m.kind != MovementKind::Issue {
        return Err(AppError::bad("Only an issue can use reserved stock."));
    }
    if (m.plan_id.is_some() || m.bmp_batch_id.is_some()) && m.kind != MovementKind::Receipt {
        return Err(AppError::bad("Only a receipt can count against an order or a delivery."));
    }
    let unit = unit(db, m.item_id).await?;
    active_location(db, m.location_id).await?;
    if let Some(to) = m.to_location_id {
        active_location(db, to).await?;
    }

    let (from_b, to_b) = m.kind.buckets();
    let project = |b: Bucket| if b.per_project() { m.work_item_id.unwrap_or(POOLED) } else { POOLED };
    let from = from_b.map(|b| Key { location: m.location_id, bucket: b, project: project(b) });
    let to = to_b.map(|b| Key { location: m.to_location_id.unwrap_or(m.location_id), bucket: b, project: project(b) });
    // A fixed lock order, so two movements touching the same rows can't deadlock.
    let mut keys: Vec<Key> = from.into_iter().chain(to).collect();
    keys.sort();
    let mut have = HashMap::new();
    for k in &keys {
        have.insert(*k, lock(db, m.item_id, *k).await?);
    }

    // Checked under the locks, so a retried request waits for the first one and then finds it.
    if let Some(row) = db.query_one(st("SELECT id FROM inv_movements WHERE client_event_id = $1", vec![m.client_event_id.into()])).await? {
        return Ok((row.try_get("", "id")?, false));
    }

    if let Some(k) = from {
        let mut free = have[&k];
        if k.bucket == Bucket::OnHand {
            free -= held(db, m.item_id, m.location_id).await?;
        }
        if let Some(rid) = m.reservation_id {
            let r = db
                .query_one(st(
                    "SELECT item_id, location_id, work_item_id, qty_e4 - issued_e4 AS left_e4, state FROM inv_reservations WHERE id = $1 FOR UPDATE",
                    vec![rid.into()],
                ))
                .await?
                .ok_or_else(|| AppError::not_found("reservation"))?;
            let same = r.try_get::<Uuid>("", "item_id")? == m.item_id
                && r.try_get::<Uuid>("", "location_id")? == m.location_id
                && Some(r.try_get::<Uuid>("", "work_item_id")?) == m.work_item_id;
            if !same || text(&r, "state")? != "Active" {
                return Err(AppError::Conflict("That reservation is no longer open for this item, place and project.".into()));
            }
            let left: i64 = r.try_get("", "left_e4")?;
            if m.qty.0 > left {
                return Err(AppError::Conflict(format!("Only {} {unit} is left on that reservation.", Qty(left))));
            }
            free += left;
        }
        if m.qty.0 > free {
            return Err(short(free, m.qty.0, &unit));
        }
        if let Some(rid) = m.reservation_id {
            db.execute(st(
                "UPDATE inv_reservations SET issued_e4 = issued_e4 + $2, state = CASE WHEN issued_e4 + $2 = qty_e4 THEN 'Issued' ELSE 'Active' END WHERE id = $1",
                vec![rid.into(), m.qty.0.into()],
            ))
            .await?;
        }
        add(db, m.item_id, k, -m.qty.0).await?;
    }
    if let Some(k) = to {
        add(db, m.item_id, k, m.qty.0).await?;
    }

    let row = db
        .query_one(st(
            "INSERT INTO inv_movements (kind, item_id, location_id, to_location_id, from_bucket, to_bucket, work_item_id, activity_id, plan_id,
                                        reservation_id, bmp_batch_id, qty_e4, reason, client_event_id, actor)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) RETURNING id",
            vec![
                enc(&m.kind).into(),
                m.item_id.into(),
                m.location_id.into(),
                m.to_location_id.into(),
                from_b.map(|b| enc(&b)).into(),
                to_b.map(|b| enc(&b)).into(),
                m.work_item_id.into(),
                m.activity_id.into(),
                m.plan_id.into(),
                m.reservation_id.into(),
                m.bmp_batch_id.into(),
                m.qty.0.into(),
                reason.to_string().into(),
                m.client_event_id.into(),
                actor.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("movement"))?;
    Ok((row.try_get("", "id")?, true))
}

/// Holds free on-hand stock for a project. Short: 409 with the shortfall.
pub async fn reserve<C: ConnectionTrait>(db: &C, r: &ReservationInput, work_item_id: Uuid, by: Uuid) -> AppResult<Uuid> {
    if !r.qty.is_positive() {
        return Err(AppError::bad("Enter a quantity above zero."));
    }
    let unit = unit(db, r.item_id).await?;
    active_location(db, r.location_id).await?;
    if let Some(req) = r.requirement_id {
        let ok = db
            .query_one(st(
                "SELECT 1 AS n FROM cp_material_requirements WHERE id = $1 AND work_item_id = $2 AND item_id = $3 AND archived_at IS NULL",
                vec![req.into(), work_item_id.into(), r.item_id.into()],
            ))
            .await?
            .is_some();
        if !ok {
            return Err(AppError::bad("That requirement is for another project or item."));
        }
    }
    let on_hand = lock(db, r.item_id, Key { location: r.location_id, bucket: Bucket::OnHand, project: POOLED }).await?;
    let free = on_hand - held(db, r.item_id, r.location_id).await?;
    if r.qty.0 > free {
        return Err(short(free, r.qty.0, &unit));
    }
    let row = db
        .query_one(st(
            "INSERT INTO inv_reservations (item_id, location_id, work_item_id, requirement_id, qty_e4, created_by) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            vec![r.item_id.into(), r.location_id.into(), work_item_id.into(), r.requirement_id.into(), r.qty.0.into(), by.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("reservation"))?;
    Ok(row.try_get("", "id")?)
}

/// Lets go of what is left on a reservation (what was issued stays issued).
pub async fn release<C: ConnectionTrait>(db: &C, id: Uuid, version: i32) -> AppResult<Reservation> {
    let r = one_reservation(db, id).await?;
    lock(db, r.item_id, Key { location: r.location_id, bucket: Bucket::OnHand, project: POOLED }).await?;
    let n = db
        .execute(st(
            "UPDATE inv_reservations SET state = 'Released' WHERE id = $1 AND version = $2 AND state = 'Active'",
            vec![id.into(), version.into()],
        ))
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Conflict("This reservation was changed or already closed. Reload it and try again.".into()));
    }
    one_reservation(db, id).await
}

// ------------------------------------------------------------------ reads

const RESERVATION_SELECT: &str = "
    SELECT r.id, r.item_id, i.code AS item_code, i.unit, r.location_id, l.name AS location_name, r.work_item_id, r.requirement_id,
           r.qty_e4, r.issued_e4, r.state, r.version
    FROM inv_reservations r JOIN inv_items i ON i.id = r.item_id JOIN inv_locations l ON l.id = r.location_id";

fn reservation(r: &QueryResult) -> AppResult<Reservation> {
    Ok(Reservation {
        id: r.try_get("", "id")?,
        item_id: r.try_get("", "item_id")?,
        item_code: text(r, "item_code")?,
        unit: text(r, "unit")?,
        location_id: r.try_get("", "location_id")?,
        location_name: text(r, "location_name")?,
        work_item_id: r.try_get("", "work_item_id")?,
        requirement_id: r.try_get("", "requirement_id")?,
        qty: qty(r, "qty_e4")?,
        issued: qty(r, "issued_e4")?,
        state: dec(r, "state", "reservation")?,
        version: r.try_get("", "version")?,
    })
}

pub async fn one_reservation<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<Reservation> {
    let row = db.query_one(st(&format!("{RESERVATION_SELECT} WHERE r.id = $1"), vec![id.into()])).await?.ok_or_else(|| AppError::not_found("reservation"))?;
    reservation(&row)
}

/// A project's open reservations.
pub async fn reservations<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<Reservation>> {
    db.query_all(st(&format!("{RESERVATION_SELECT} WHERE r.work_item_id = $1 AND r.state = 'Active' ORDER BY i.code, l.name"), vec![work_item_id.into()]))
        .await?
        .iter()
        .map(reservation)
        .collect()
}

/// Every item at every location that holds stock.
pub async fn stock<C: ConnectionTrait>(db: &C) -> AppResult<Vec<StockRow>> {
    let rows = db
        .query_all(st(
            "WITH incoming AS (
                 SELECT p.item_id, l.id AS location_id,
                        SUM(GREATEST(p.qty_e4 - COALESCE((SELECT SUM(m.qty_e4) FROM inv_movements m
                                                          WHERE m.plan_id = p.id AND m.kind = 'Receipt'), 0), 0))::bigint AS qty
                 FROM cp_procurement_plans p JOIN inv_locations l ON l.work_item_id = p.work_item_id AND l.kind = 'Site'
                 WHERE p.state = 'Ordered' GROUP BY p.item_id, l.id),
             keys AS (SELECT item_id, location_id FROM inv_balances UNION SELECT item_id, location_id FROM incoming)
             SELECT i.id AS item_id, i.code, i.name, i.unit, l.id AS location_id, l.name AS location_name,
                    COALESCE(MAX(inc.qty), 0)::bigint AS incoming,
                    COALESCE(SUM(b.qty_e4) FILTER (WHERE b.bucket = 'Quarantine'), 0)::bigint AS quarantine,
                    COALESCE(SUM(b.qty_e4) FILTER (WHERE b.bucket = 'OnHand'), 0)::bigint AS on_hand,
                    COALESCE(SUM(b.qty_e4) FILTER (WHERE b.bucket = 'Issued'), 0)::bigint AS issued,
                    COALESCE(SUM(b.qty_e4) FILTER (WHERE b.bucket = 'Consumed'), 0)::bigint AS consumed,
                    COALESCE(SUM(b.qty_e4) FILTER (WHERE b.bucket = 'Rejected'), 0)::bigint AS rejected,
                    COALESCE((SELECT SUM(r.qty_e4 - r.issued_e4) FROM inv_reservations r
                              WHERE r.item_id = i.id AND r.location_id = l.id AND r.state = 'Active'), 0)::bigint AS reserved
             FROM keys k JOIN inv_items i ON i.id = k.item_id JOIN inv_locations l ON l.id = k.location_id
             LEFT JOIN inv_balances b ON b.item_id = k.item_id AND b.location_id = k.location_id
             LEFT JOIN incoming inc ON inc.item_id = k.item_id AND inc.location_id = k.location_id
             GROUP BY i.id, i.code, i.name, i.unit, l.id, l.name
             HAVING COALESCE(SUM(b.qty_e4), 0) > 0 OR COALESCE(MAX(inc.qty), 0) > 0
             ORDER BY i.code, l.name",
            vec![],
        ))
        .await?;
    rows.iter()
        .map(|r| {
            let (on_hand, reserved) = (qty(r, "on_hand")?, qty(r, "reserved")?);
            Ok(StockRow {
                item_id: r.try_get("", "item_id")?,
                item_code: text(r, "code")?,
                item_name: text(r, "name")?,
                unit: text(r, "unit")?,
                location_id: r.try_get("", "location_id")?,
                location_name: text(r, "location_name")?,
                quarantine: qty(r, "quarantine")?,
                on_hand,
                reserved,
                free: Qty(on_hand.0 - reserved.0),
                incoming: qty(r, "incoming")?,
                issued: qty(r, "issued")?,
                consumed: qty(r, "consumed")?,
                rejected: qty(r, "rejected")?,
            })
        })
        .collect()
}

const MOVEMENT_SELECT: &str = "
    SELECT m.id, m.seq, m.kind, m.item_id, i.code AS item_code, i.unit, l.name AS location_name, tl.name AS to_location_name,
           m.from_bucket, m.to_bucket, m.work_item_id, m.plan_id, m.bmp_batch_id, m.qty_e4, m.reason, u.name AS actor_name, m.at
    FROM inv_movements m JOIN inv_items i ON i.id = m.item_id JOIN inv_locations l ON l.id = m.location_id
    LEFT JOIN inv_locations tl ON tl.id = m.to_location_id JOIN users u ON u.id = m.actor";

/// The latest movements, newest first, optionally of one item.
pub async fn movements<C: ConnectionTrait>(db: &C, item: Option<Uuid>, limit: u64) -> AppResult<Vec<Movement>> {
    let rows = db
        .query_all(st(
            &format!("{MOVEMENT_SELECT} WHERE ($1::uuid IS NULL OR m.item_id = $1) ORDER BY m.seq DESC LIMIT $2"),
            vec![item.into(), (limit.min(500) as i64).into()],
        ))
        .await?;
    rows.iter()
        .map(|r| {
            Ok(Movement {
                id: r.try_get("", "id")?,
                seq: r.try_get("", "seq")?,
                kind: dec(r, "kind", "stock movement")?,
                item_id: r.try_get("", "item_id")?,
                item_code: text(r, "item_code")?,
                unit: text(r, "unit")?,
                location_name: text(r, "location_name")?,
                to_location_name: r.try_get("", "to_location_name")?,
                from_bucket: bucket(r, "from_bucket")?,
                to_bucket: bucket(r, "to_bucket")?,
                work_item_id: r.try_get("", "work_item_id")?,
                plan_id: r.try_get("", "plan_id")?,
                bmp_batch_id: r.try_get("", "bmp_batch_id")?,
                qty: qty(r, "qty_e4")?,
                reason: text(r, "reason")?,
                actor_name: text(r, "actor_name")?,
                at: r.try_get("", "at")?,
            })
        })
        .collect()
}

pub const PLAN_SELECT: &str = "
    SELECT p.id, p.requirement_id, p.qty_e4, p.lead_time_days, p.inspection_days, p.buffer_days, p.state, p.requested_by,
           ru.name AS requested_by_name, au.name AS approved_by_name, p.expected_on, p.bmp_purchase_id,
           bp.item_name || COALESCE(' (' || bp.stage || ')', '') AS purchase_label, p.reason, p.version, r.required_on,
           COALESCE((SELECT SUM(m.qty_e4) FROM inv_movements m WHERE m.plan_id = p.id AND m.kind = 'Receipt'), 0)::bigint AS delivered,
           cal.weekdays AS cal_weekdays,
           (SELECT string_agg(h.day::text, ',') FROM cp_holidays h WHERE h.work_item_id IS NULL OR h.work_item_id = p.work_item_id) AS cal_holidays
    FROM cp_procurement_plans p LEFT JOIN cp_calendars cal ON cal.work_item_id = p.work_item_id JOIN cp_material_requirements r ON r.id = p.requirement_id
    LEFT JOIN users ru ON ru.id = p.requested_by LEFT JOIN users au ON au.id = p.approved_by
    LEFT JOIN bmp_purchases bp ON bp.id = p.bmp_purchase_id";

pub fn plan(r: &QueryResult) -> AppResult<Plan> {
    let required_on: NaiveDate = r.try_get("", "required_on")?;
    let (lead, inspection, buffer): (i32, i32, i32) = (r.try_get("", "lead_time_days")?, r.try_get("", "inspection_days")?, r.try_get("", "buffer_days")?);
    // With a saved project calendar (B5) the order-by date counts back working days and is firm.
    let on_calendar = match r.try_get::<Option<i16>>("", "cal_weekdays")? {
        Some(days) => {
            let holidays: Option<String> = r.try_get("", "cal_holidays")?;
            let holidays = holidays.unwrap_or_default().split(',').filter_map(|d| d.parse::<NaiveDate>().ok()).collect::<Vec<_>>();
            shared::schedule::WorkCalendar::new(days, holidays).ok().and_then(|c| c.sub(required_on, (lead + inspection + buffer) as i64).ok())
        }
        None => None,
    };
    Ok(Plan {
        id: r.try_get("", "id")?,
        requirement_id: r.try_get("", "requirement_id")?,
        qty: qty(r, "qty_e4")?,
        lead_time_days: lead,
        inspection_days: inspection,
        buffer_days: buffer,
        state: dec(r, "state", "procurement plan")?,
        requested_by: r.try_get("", "requested_by")?,
        requested_by_name: r.try_get("", "requested_by_name")?,
        approved_by_name: r.try_get("", "approved_by_name")?,
        expected_on: r.try_get("", "expected_on")?,
        bmp_purchase_id: r.try_get("", "bmp_purchase_id")?,
        purchase_label: r.try_get("", "purchase_label")?,
        delivered: qty(r, "delivered")?,
        reason: text(r, "reason")?,
        order_by: on_calendar.unwrap_or_else(|| order_by(required_on, lead, inspection, buffer)),
        conditional: on_calendar.is_none(),
        version: r.try_get("", "version")?,
    })
}

fn uuid_list(ids: &[Uuid]) -> sea_orm::Value {
    let vals: Vec<sea_orm::Value> = ids.iter().map(|u| (*u).into()).collect();
    sea_orm::Value::Array(sea_orm::sea_query::ArrayType::Uuid, Some(Box::new(vals)))
}

/// Requirements of these projects (not archived), each with its plans. `reserved` counts what is held or
/// already issued for the requirement at the project's own site.
pub async fn requirements<C: ConnectionTrait>(db: &C, projects: &[Uuid]) -> AppResult<Vec<Requirement>> {
    if projects.is_empty() {
        return Ok(vec![]);
    }
    let rows = db
        .query_all(st(
            "SELECT r.id, r.work_item_id, r.activity_id, a.code AS activity_code, r.item_id, i.code AS item_code, i.name AS item_name, i.unit,
                    r.qty_e4, r.required_on, r.bmp_boq_item_id, b.item_name AS boq_name, r.notes, r.version,
                    COALESCE((SELECT SUM(CASE v.state WHEN 'Released' THEN v.issued_e4 ELSE v.qty_e4 END)
                              FROM inv_reservations v JOIN inv_locations l ON l.id = v.location_id
                              WHERE v.requirement_id = r.id AND l.kind = 'Site' AND l.work_item_id = r.work_item_id), 0)::bigint AS held
             FROM cp_material_requirements r JOIN inv_items i ON i.id = r.item_id
             LEFT JOIN cp_activities a ON a.id = r.activity_id LEFT JOIN bmp_boq_items b ON b.id = r.bmp_boq_item_id
             WHERE r.work_item_id = ANY($1) AND r.archived_at IS NULL
             ORDER BY r.required_on, i.code",
            vec![uuid_list(projects)],
        ))
        .await?;
    let mut plans: HashMap<Uuid, Vec<Plan>> = HashMap::new();
    for r in db.query_all(st(&format!("{PLAN_SELECT} WHERE p.work_item_id = ANY($1) ORDER BY p.created_at"), vec![uuid_list(projects)])).await? {
        let p = plan(&r)?;
        plans.entry(p.requirement_id).or_default().push(p);
    }
    rows.iter()
        .map(|r| {
            let id: Uuid = r.try_get("", "id")?;
            Ok(Requirement {
                id,
                work_item_id: r.try_get("", "work_item_id")?,
                activity_id: r.try_get("", "activity_id")?,
                activity_code: r.try_get("", "activity_code")?,
                item_id: r.try_get("", "item_id")?,
                item_code: text(r, "item_code")?,
                item_name: text(r, "item_name")?,
                unit: text(r, "unit")?,
                qty: qty(r, "qty_e4")?,
                required_on: r.try_get("", "required_on")?,
                bmp_boq_item_id: r.try_get("", "bmp_boq_item_id")?,
                boq_name: r.try_get("", "boq_name")?,
                notes: text(r, "notes")?,
                reserved: qty(r, "held")?,
                plans: plans.remove(&id).unwrap_or_default(),
                version: r.try_get("", "version")?,
            })
        })
        .collect()
}

/// One requirement's standing: what is ordered and due in time, its readiness, and the earliest order-by
/// date of its plans not yet ordered. Pure, so it is tested without a database.
pub fn assess(req: &Requirement, today: NaiveDate) -> (Qty, Readiness, Option<NaiveDate>) {
    let live: Vec<&Plan> = req.plans.iter().filter(|p| p.state != PlanState::Cancelled).collect();
    let incoming: i64 = live
        .iter()
        .filter(|p| p.state == PlanState::Ordered && p.expected_on.is_some_and(|d| d <= req.required_on))
        .map(|p| (p.qty.0 - p.delivered.0).max(0))
        .sum();
    let under_way = live.iter().any(|p| p.state == PlanState::Ordered || p.order_by >= today);
    let order_by = live.iter().filter(|p| p.state != PlanState::Ordered).map(|p| p.order_by).min();
    (Qty(incoming), readiness(req.qty, req.reserved, Qty(incoming), under_way), order_by)
}

/// The next `days` days for these projects: needs falling due, and long-lead orders that must go out within
/// the window. Overdue needs that aren't ready stay on the list.
pub async fn lookahead<C: ConnectionTrait>(db: &C, projects: &[(Uuid, String)], today: NaiveDate, days: i64) -> AppResult<Vec<LookaheadRow>> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.0).collect();
    let titles: HashMap<Uuid, &str> = projects.iter().map(|(id, t)| (*id, t.as_str())).collect();
    let end = today + chrono::Duration::days(days);
    let mut out = vec![];
    for req in requirements(db, &ids).await? {
        let (incoming, readiness, order_by) = assess(&req, today);
        let due = req.required_on <= end && (req.required_on >= today || readiness != Readiness::Ready);
        let long_lead = req.required_on > end && readiness != Readiness::Ready && order_by.is_some_and(|d| d <= end);
        if !(due || long_lead) {
            continue;
        }
        out.push(LookaheadRow {
            requirement_id: req.id,
            work_item_id: req.work_item_id,
            project_title: titles.get(&req.work_item_id).copied().unwrap_or("").to_string(),
            shortfall: Qty((req.qty.0 - req.reserved.0 - incoming.0).max(0)),
            item_code: req.item_code,
            item_name: req.item_name,
            unit: req.unit,
            required_on: req.required_on,
            qty: req.qty,
            reserved: req.reserved,
            incoming,
            readiness,
            order_by,
            conditional: req.plans.is_empty() || req.plans.iter().any(|p| p.conditional),
            long_lead,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;
