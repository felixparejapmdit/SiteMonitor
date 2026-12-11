//! `/api/construction/materials/*` and the per-project materials routes (Phase 29 / B4).
//!
//! - Reading needs `ViewConstructionProgress` and the Construction workspace.
//! - The catalogue and stock movements need `ManageStock` (store work isn't tied to a project's team).
//! - Requirements, procurement plans and reservations need `ManageMaterials` and the Supervisor role on the
//!   project's team; a stock keeper (`ManageStock`) may also reserve and release.
//! - Approving a plan needs `ApproveFinancial`, and never by the person who asked for it.
//! - Links into Financial (BOQ items, purchases, deliveries) need Financial access, stay inside the project's
//!   linked Financial project, and are read without amounts.
//! - Every write runs in one transaction with its audit row and tells other devices after the commit.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::json;
use shared::construction::ProjectRole;
use shared::materials::*;
use shared::money::Qty;
use shared::ws::DataScope;
use shared::{Domain, Permission};
use uuid::Uuid;

use crate::convert::{enc, try_dec};
use crate::error::{AppError, AppResult};
use crate::services::construction::{self as svc, st};
use crate::services::construction_daily as daily;
use crate::services::financial_links::sees_financial;
use crate::services::inventory as inv;
use crate::state::{AppState, CurrentUser};

const SCOPE: &[DataScope] = &[DataScope::Construction];
const STALE: &str = "This was changed by someone else. Reload it and try again.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/construction/materials/items", get(items).post(add_item))
        .route("/construction/materials/items/{id}", put(edit_item))
        .route("/construction/materials/locations", get(locations).post(add_location))
        .route("/construction/materials/locations/{id}", put(edit_location))
        .route("/construction/materials/stock", get(stock))
        .route("/construction/materials/movements", get(movements).post(post_movement))
        .route("/construction/materials/lookahead", get(lookahead))
        .route("/construction/projects/{id}/materials", get(project_materials))
        .route("/construction/projects/{id}/materials/financial/{kind}", get(financial_options))
        .route("/construction/projects/{id}/requirements", post(add_requirement))
        .route("/construction/requirements/{id}", put(edit_requirement))
        .route("/construction/requirements/{id}/archive", post(archive_requirement))
        .route("/construction/requirements/{id}/plans", post(add_plan))
        .route("/construction/plans/{id}", put(edit_plan))
        .route("/construction/plans/{id}/request", post(request_plan))
        .route("/construction/plans/{id}/approve", post(approve_plan))
        .route("/construction/plans/{id}/order", post(order_plan))
        .route("/construction/plans/{id}/cancel", post(cancel_plan))
        .route("/construction/projects/{id}/reservations", post(reserve))
        .route("/construction/reservations/{id}/release", post(release))
}

// ------------------------------------------------------------------ checks

fn reader(user: &CurrentUser) -> AppResult<()> {
    user.require(Permission::ViewConstructionProgress)?;
    user.require_workspace(Some(Domain::Construction))
}

fn stock_keeper(user: &CurrentUser) -> AppResult<()> {
    reader(user)?;
    user.require(Permission::ManageStock)
}

/// Planning a project's materials: `ManageMaterials` and Supervisor on its team.
async fn planner<C: ConnectionTrait>(db: &C, user: &CurrentUser, work_item_id: Uuid) -> AppResult<()> {
    reader(user)?;
    user.require(Permission::ManageMaterials)?;
    svc::require_project(db, user, work_item_id, ProjectRole::Supervisor).await.map(|_| ())
}

/// Holding stock for a project: a stock keeper, or its planner.
async fn holder<C: ConnectionTrait>(db: &C, user: &CurrentUser, work_item_id: Uuid) -> AppResult<()> {
    if user.0.can(Permission::ManageStock) {
        stock_keeper(user)?;
        return is_project(db, work_item_id).await;
    }
    planner(db, user, work_item_id).await
}

async fn is_project<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<()> {
    let found = db
        .query_one(st("SELECT 1 AS n FROM work_items WHERE id = $1 AND stream = 'CapitalProject'", vec![id.into()]))
        .await?
        .is_some();
    if found { Ok(()) } else { Err(AppError::not_found("project")) }
}

fn trimmed(s: &str, max: usize, what: &str, required: bool) -> AppResult<String> {
    let t = s.trim();
    if required && t.is_empty() {
        return Err(AppError::bad(format!("Enter the {what}.")));
    }
    if t.chars().count() > max {
        return Err(AppError::bad(format!("The {what} can be at most {max} characters.")));
    }
    Ok(t.to_string())
}

fn item_code(s: &str) -> AppResult<String> {
    let c = s.trim().to_uppercase();
    let first = c.chars().next().is_some_and(|ch| ch.is_ascii_alphanumeric());
    if !first || c.len() > 30 || !c.chars().all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch)) {
        return Err(AppError::bad("An item code is 1 to 30 letters, digits, dots, dashes or underscores, starting with a letter or digit."));
    }
    Ok(c)
}

fn positive(q: Qty) -> AppResult<()> {
    if q.is_positive() { Ok(()) } else { Err(AppError::bad("Enter a quantity above zero.")) }
}

fn same_unit(theirs: Option<String>, ours: &str, what: &str) -> AppResult<()> {
    match theirs.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()) {
        Some(u) if !u.eq_ignore_ascii_case(ours.trim()) => {
            Err(AppError::bad(format!("That {what} is counted in {u}, but this item is counted in {ours}. Choose a matching item.")))
        }
        _ => Ok(()),
    }
}

/// The Financial project linked to a Construction project, for someone who may see Financial.
async fn linked<C: ConnectionTrait>(db: &C, user: &CurrentUser, work_item_id: Uuid) -> AppResult<Uuid> {
    if !sees_financial(&user.0) {
        return Err(AppError::forbidden("Linking to Financial records needs access to the Financial workspace."));
    }
    let row = db
        .query_one(st("SELECT bmp_project_id FROM fin_work_links WHERE work_item_id = $1", vec![work_item_id.into()]))
        .await?
        .ok_or_else(|| AppError::bad("This project isn't linked to a Financial project yet."))?;
    Ok(row.try_get("", "bmp_project_id")?)
}

fn count(row: Option<sea_orm::QueryResult>) -> AppResult<i64> {
    Ok(row.map(|r| r.try_get::<i64>("", "n")).transpose()?.unwrap_or(0))
}

// ------------------------------------------------------------------ catalogue

fn item_row(r: &sea_orm::QueryResult) -> AppResult<Item> {
    Ok(Item {
        id: r.try_get("", "id")?,
        code: r.try_get("", "code")?,
        name: r.try_get("", "name")?,
        unit: r.try_get("", "unit")?,
        category: r.try_get("", "category")?,
        active: r.try_get("", "active")?,
        version: r.try_get("", "version")?,
    })
}

const ITEM_COLS: &str = "id, code, name, unit, category, active, version";

async fn items(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Item>>> {
    reader(&user)?;
    let rows = state.db.query_all(st(&format!("SELECT {ITEM_COLS} FROM inv_items ORDER BY code"), vec![])).await?;
    Ok(Json(rows.iter().map(item_row).collect::<AppResult<_>>()?))
}

async fn save_item(state: &AppState, user: &CurrentUser, id: Option<Uuid>, req: ItemInput) -> AppResult<Item> {
    stock_keeper(user)?;
    let code = item_code(&req.code)?;
    let name = trimmed(&req.name, 200, "item name", true)?;
    let unit = trimmed(&req.unit, 20, "unit", true)?;
    let category = trimmed(&req.category, 60, "category", false)?;
    let txn = state.db.begin().await?;
    let taken = txn
        .query_one(st("SELECT 1 AS n FROM inv_items WHERE code = $1 AND id IS DISTINCT FROM $2", vec![code.clone().into(), id.into()]))
        .await?
        .is_some();
    if taken {
        return Err(AppError::Conflict(format!("Another item already uses the code {code}.")));
    }
    let row = match id {
        None => txn
            .query_one(st(
                &format!("INSERT INTO inv_items (code, name, unit, category, active, created_by) VALUES ($1, $2, $3, $4, $5, $6) RETURNING {ITEM_COLS}"),
                vec![code.into(), name.into(), unit.into(), category.into(), req.active.into(), user.0.id.into()],
            ))
            .await?,
        Some(id) => {
            let version = req.version.ok_or_else(|| AppError::bad("Reload the item and try again."))?;
            let old = txn.query_one(st("SELECT unit FROM inv_items WHERE id = $1", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("item"))?;
            let used = count(txn.query_one(st("SELECT count(*) AS n FROM inv_movements WHERE item_id = $1", vec![id.into()])).await?)? > 0;
            if used && old.try_get::<String>("", "unit")? != unit {
                return Err(AppError::bad("This item already has stock movements, so its unit stays as it is."));
            }
            txn.query_one(st(
                &format!("UPDATE inv_items SET code = $3, name = $4, unit = $5, category = $6, active = $7 WHERE id = $1 AND version = $2 RETURNING {ITEM_COLS}"),
                vec![id.into(), version.into(), code.into(), name.into(), unit.into(), category.into(), req.active.into()],
            ))
            .await?
        }
    }
    .ok_or_else(|| AppError::Conflict(STALE.into()))?;
    let item = item_row(&row)?;
    let action = if id.is_some() { "update" } else { "create" };
    svc::audit(&txn, user.0.id, None, "inv_item", Some(item.id), action, format!("Item {} ({})", item.code, item.name), "", None, Some(json!(item))).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(item)
}

async fn add_item(State(state): State<AppState>, user: CurrentUser, Json(req): Json<ItemInput>) -> AppResult<Json<Item>> {
    Ok(Json(save_item(&state, &user, None, req).await?))
}

async fn edit_item(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ItemInput>) -> AppResult<Json<Item>> {
    Ok(Json(save_item(&state, &user, Some(id), req).await?))
}

const LOCATION_SELECT: &str =
    "SELECT l.id, l.name, l.kind, l.work_item_id, w.title AS project_title, l.active, l.version FROM inv_locations l LEFT JOIN work_items w ON w.id = l.work_item_id";

fn location_row(r: &sea_orm::QueryResult) -> AppResult<Location> {
    Ok(Location {
        id: r.try_get("", "id")?,
        name: r.try_get("", "name")?,
        kind: try_dec(&r.try_get::<String>("", "kind")?).ok_or_else(|| crate::convert::unreadable("location"))?,
        work_item_id: r.try_get("", "work_item_id")?,
        project_title: r.try_get("", "project_title")?,
        active: r.try_get("", "active")?,
        version: r.try_get("", "version")?,
    })
}

async fn one_location<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<Location> {
    let row = db.query_one(st(&format!("{LOCATION_SELECT} WHERE l.id = $1"), vec![id.into()])).await?.ok_or_else(|| AppError::not_found("location"))?;
    location_row(&row)
}

async fn locations(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Location>>> {
    reader(&user)?;
    let rows = state.db.query_all(st(&format!("{LOCATION_SELECT} ORDER BY l.kind DESC, l.name"), vec![])).await?;
    Ok(Json(rows.iter().map(location_row).collect::<AppResult<_>>()?))
}

async fn save_location(state: &AppState, user: &CurrentUser, id: Option<Uuid>, req: LocationInput) -> AppResult<Location> {
    stock_keeper(user)?;
    let name = trimmed(&req.name, 120, "location name", true)?;
    let project = match req.kind {
        LocationKind::Site => Some(req.work_item_id.ok_or_else(|| AppError::bad("Choose the project this site store belongs to."))?),
        LocationKind::Store => None,
    };
    let txn = state.db.begin().await?;
    if let Some(p) = project {
        is_project(&txn, p).await?;
        let other = txn
            .query_one(st(
                "SELECT 1 AS n FROM inv_locations WHERE kind = 'Site' AND work_item_id = $1 AND id IS DISTINCT FROM $2",
                vec![p.into(), id.into()],
            ))
            .await?
            .is_some();
        if other {
            return Err(AppError::Conflict("That project already has a site store.".into()));
        }
    }
    let taken = txn
        .query_one(st("SELECT 1 AS n FROM inv_locations WHERE name = $1 AND id IS DISTINCT FROM $2", vec![name.clone().into(), id.into()]))
        .await?
        .is_some();
    if taken {
        return Err(AppError::Conflict(format!("Another location is already called {name}.")));
    }
    let saved: Option<Uuid> = match id {
        None => txn
            .query_one(st(
                "INSERT INTO inv_locations (name, kind, work_item_id, active) VALUES ($1, $2, $3, $4) RETURNING id",
                vec![name.into(), enc(&req.kind).into(), project.into(), req.active.into()],
            ))
            .await?
            .map(|r| r.try_get("", "id"))
            .transpose()?,
        Some(id) => {
            let version = req.version.ok_or_else(|| AppError::bad("Reload the location and try again."))?;
            let used = count(
                txn.query_one(st("SELECT count(*) AS n FROM inv_movements WHERE location_id = $1 OR to_location_id = $1", vec![id.into()]))
                    .await?,
            )? > 0;
            let old = one_location(&txn, id).await?;
            if used && (old.kind != req.kind || old.work_item_id != project) {
                return Err(AppError::bad("This location already has stock movements, so its kind and project stay as they are."));
            }
            txn.query_one(st(
                "UPDATE inv_locations SET name = $3, kind = $4, work_item_id = $5, active = $6 WHERE id = $1 AND version = $2 RETURNING id",
                vec![id.into(), version.into(), name.into(), enc(&req.kind).into(), project.into(), req.active.into()],
            ))
            .await?
            .map(|r| r.try_get("", "id"))
            .transpose()?
        }
    };
    let loc = one_location(&txn, saved.ok_or_else(|| AppError::Conflict(STALE.into()))?).await?;
    let action = if id.is_some() { "update" } else { "create" };
    svc::audit(&txn, user.0.id, project, "inv_location", Some(loc.id), action, format!("Location {}", loc.name), "", None, Some(json!(loc))).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(loc)
}

async fn add_location(State(state): State<AppState>, user: CurrentUser, Json(req): Json<LocationInput>) -> AppResult<Json<Location>> {
    Ok(Json(save_location(&state, &user, None, req).await?))
}

async fn edit_location(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<LocationInput>) -> AppResult<Json<Location>> {
    Ok(Json(save_location(&state, &user, Some(id), req).await?))
}

// ------------------------------------------------------------------ stock

async fn stock(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<StockRow>>> {
    reader(&user)?;
    Ok(Json(inv::stock(&state.db).await?))
}

#[derive(Deserialize)]
struct MovementQuery {
    item: Option<Uuid>,
}

async fn movements(State(state): State<AppState>, user: CurrentUser, Query(q): Query<MovementQuery>) -> AppResult<Json<Vec<Movement>>> {
    reader(&user)?;
    Ok(Json(inv::movements(&state.db, q.item, 200).await?))
}

/// Receipts against an order: the order is ordered, for this item, and not over-delivered; a delivery from
/// Financial belongs to the order's purchase, has the same unit and isn't received twice.
async fn check_receipt<C: ConnectionTrait>(db: &C, user: &CurrentUser, m: &mut MovementInput) -> AppResult<()> {
    let Some(pid) = m.plan_id else {
        if m.bmp_batch_id.is_some() {
            return Err(AppError::bad("A delivery is received against its order. Choose the order first."));
        }
        return Ok(());
    };
    let p = db
        .query_one(st("SELECT work_item_id, item_id, state, qty_e4, bmp_purchase_id FROM cp_procurement_plans WHERE id = $1 FOR UPDATE", vec![pid.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("procurement plan"))?;
    if p.try_get::<String>("", "state")? != "Ordered" {
        return Err(AppError::bad("Only an ordered plan can be received against."));
    }
    if p.try_get::<Uuid>("", "item_id")? != m.item_id {
        return Err(AppError::bad("That order is for another item."));
    }
    m.work_item_id = Some(p.try_get("", "work_item_id")?);
    let unit = inv::unit(db, m.item_id).await?;
    let ordered: i64 = p.try_get("", "qty_e4")?;
    let arrived = count(
        db.query_one(st("SELECT COALESCE(SUM(qty_e4), 0)::bigint AS n FROM inv_movements WHERE plan_id = $1 AND kind = 'Receipt'", vec![pid.into()]))
            .await?,
    )?;
    if arrived + m.qty.0 > ordered {
        return Err(AppError::Conflict(format!(
            "This order is for {} {unit} and {} {unit} already arrived. Plan another order for the rest.",
            Qty(ordered),
            Qty(arrived)
        )));
    }
    if let Some(bid) = m.bmp_batch_id {
        if !sees_financial(&user.0) {
            return Err(AppError::forbidden("Linking a Financial delivery needs access to the Financial workspace."));
        }
        // Several orders may share one purchase, so receipts against a delivery are serialised on it.
        db.execute(st("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 39))", vec![bid.into()])).await?;
        let b = db
            .query_one(st("SELECT purchase_id, quantity_e4, unit FROM bmp_batches WHERE id = $1", vec![bid.into()]))
            .await?
            .ok_or_else(|| AppError::bad("That delivery is no longer in Financial."))?;
        if Some(b.try_get::<Uuid>("", "purchase_id")?) != p.try_get::<Option<Uuid>>("", "bmp_purchase_id")? {
            return Err(AppError::bad("That delivery belongs to another purchase than this order's."));
        }
        same_unit(b.try_get("", "unit")?, &unit, "delivery")?;
        let size: i64 = b.try_get("", "quantity_e4")?;
        let taken = count(
            db.query_one(st("SELECT COALESCE(SUM(qty_e4), 0)::bigint AS n FROM inv_movements WHERE bmp_batch_id = $1 AND kind = 'Receipt'", vec![bid.into()]))
                .await?,
        )?;
        if taken + m.qty.0 > size {
            return Err(AppError::Conflict(format!("That delivery was {} {unit} and {} {unit} of it is already received.", Qty(size), Qty(taken))));
        }
    }
    Ok(())
}

async fn post_movement(State(state): State<AppState>, user: CurrentUser, Json(mut m): Json<MovementInput>) -> AppResult<Json<Posted>> {
    stock_keeper(&user)?;
    if m.reason.chars().count() > 2000 {
        return Err(AppError::bad("The reason can be at most 2000 characters."));
    }
    let txn = state.db.begin().await?;
    check_receipt(&txn, &user, &mut m).await?;
    if let Some(p) = m.work_item_id {
        is_project(&txn, p).await?;
    }
    if let Some(a) = m.activity_id {
        let ok = txn
            .query_one(st("SELECT 1 AS n FROM cp_activities WHERE id = $1 AND work_item_id IS NOT DISTINCT FROM $2", vec![a.into(), m.work_item_id.into()]))
            .await?
            .is_some();
        if !ok {
            return Err(AppError::bad("That activity belongs to another project."));
        }
    }
    let (id, created) = inv::post(&txn, &m, user.0.id).await?;
    if created {
        let summary = format!("{}: {}", m.kind.label(), m.qty);
        svc::audit(&txn, user.0.id, m.work_item_id, "inv_movement", Some(id), &enc(&m.kind), summary, &m.reason, None, Some(json!(m))).await?;
    }
    txn.commit().await?;
    if created {
        state.hub.changed(SCOPE).await;
    }
    Ok(Json(Posted { id, created }))
}

// ------------------------------------------------------------------ lookahead

#[derive(Deserialize)]
struct LookaheadQuery {
    days: Option<i64>,
}

async fn lookahead(State(state): State<AppState>, user: CurrentUser, Query(q): Query<LookaheadQuery>) -> AppResult<Json<Vec<LookaheadRow>>> {
    reader(&user)?;
    let days = q.days.unwrap_or(14);
    if !LOOKAHEAD_DAYS.contains(&days) {
        return Err(AppError::bad("Look ahead 3, 7, 14 or 30 days."));
    }
    let rows = crate::routes::construction_portfolio::rows(&state.db, &user).await?;
    let projects: Vec<(Uuid, String)> = rows.into_iter().map(|r| (r.id, r.title)).collect();
    Ok(Json(inv::lookahead(&state.db, &projects, daily::today(Utc::now()), days).await?))
}

// ------------------------------------------------------------------ a project's materials

async fn answer<C: ConnectionTrait>(db: &C, user: &CurrentUser, id: Uuid) -> AppResult<ProjectMaterials> {
    let site = db.query_one(st(&format!("{LOCATION_SELECT} WHERE l.kind = 'Site' AND l.work_item_id = $1"), vec![id.into()])).await?;
    let financial =
        sees_financial(&user.0) && db.query_one(st("SELECT 1 AS n FROM fin_work_links WHERE work_item_id = $1", vec![id.into()])).await?.is_some();
    Ok(ProjectMaterials {
        requirements: inv::requirements(db, &[id]).await?,
        reservations: inv::reservations(db, id).await?,
        site: site.as_ref().map(location_row).transpose()?,
        financial,
    })
}

async fn project_materials(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ProjectMaterials>> {
    reader(&user)?;
    svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    Ok(Json(answer(&state.db, &user, id).await?))
}

/// BOQ items, purchases or deliveries of the linked Financial project, by name, unit, quantity and date only.
async fn financial_options(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, kind)): Path<(Uuid, String)>,
) -> AppResult<Json<Vec<FinancialOption>>> {
    reader(&user)?;
    svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    let fin = linked(&state.db, &user, id).await?;
    let sql = match kind.as_str() {
        "boq" => {
            "SELECT id, item_name AS label, unit, quantity_e4, NULL::date AS day FROM bmp_boq_items WHERE project_id = $1 ORDER BY sort_order NULLS LAST, item_name"
        }
        "purchases" => {
            "SELECT id, item_name || COALESCE(' (' || stage || ')', '') AS label, NULL::text AS unit, NULL::bigint AS quantity_e4, delivery_date AS day
             FROM bmp_purchases WHERE project_id = $1 ORDER BY item_name"
        }
        "deliveries" => {
            "SELECT b.id, p.item_name AS label, b.unit, b.quantity_e4, b.delivery_date AS day
             FROM bmp_batches b JOIN bmp_purchases p ON p.id = b.purchase_id WHERE b.project_id = $1 ORDER BY b.delivery_date NULLS LAST, p.item_name"
        }
        _ => return Err(AppError::not_found("list")),
    };
    let rows = state.db.query_all(st(sql, vec![fin.into()])).await?;
    let out = rows
        .iter()
        .map(|r| {
            Ok(FinancialOption {
                id: r.try_get("", "id")?,
                label: r.try_get("", "label")?,
                unit: r.try_get("", "unit")?,
                qty: r.try_get::<Option<i64>>("", "quantity_e4")?.map(Qty),
                date: r.try_get("", "day")?,
            })
        })
        .collect::<AppResult<_>>()?;
    Ok(Json(out))
}

async fn check_requirement<C: ConnectionTrait>(db: &C, user: &CurrentUser, id: Uuid, req: &RequirementInput) -> AppResult<String> {
    positive(req.qty)?;
    let unit = inv::unit(db, req.item_id).await?;
    if let Some(a) = req.activity_id {
        let ok = db.query_one(st("SELECT 1 AS n FROM cp_activities WHERE id = $1 AND work_item_id = $2", vec![a.into(), id.into()])).await?.is_some();
        if !ok {
            return Err(AppError::bad("That activity belongs to another project."));
        }
    }
    if let Some(b) = req.bmp_boq_item_id {
        let fin = linked(db, user, id).await?;
        let row = db
            .query_one(st("SELECT project_id, unit FROM bmp_boq_items WHERE id = $1", vec![b.into()]))
            .await?
            .ok_or_else(|| AppError::bad("That BOQ item is no longer in Financial."))?;
        if row.try_get::<Uuid>("", "project_id")? != fin {
            return Err(AppError::bad("That BOQ item belongs to another Financial project."));
        }
        same_unit(row.try_get("", "unit")?, &unit, "BOQ item")?;
    }
    trimmed(&req.notes, 2000, "notes", false)
}

async fn add_requirement(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<RequirementInput>,
) -> AppResult<Json<ProjectMaterials>> {
    let txn = state.db.begin().await?;
    planner(&txn, &user, id).await?;
    let notes = check_requirement(&txn, &user, id, &req).await?;
    let rid: Uuid = txn
        .query_one(st(
            "INSERT INTO cp_material_requirements (work_item_id, activity_id, item_id, qty_e4, required_on, bmp_boq_item_id, notes, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
            vec![
                id.into(),
                req.activity_id.into(),
                req.item_id.into(),
                req.qty.0.into(),
                req.required_on.into(),
                req.bmp_boq_item_id.into(),
                notes.into(),
                user.0.id.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("requirement"))?
        .try_get("", "id")?;
    let summary = format!("Needs {} by {}", req.qty, req.required_on);
    svc::audit(&txn, user.0.id, Some(id), "cp_material_requirement", Some(rid), "create", summary, "", None, Some(json!(req))).await?;
    let out = answer(&txn, &user, id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}

/// A requirement's project and item (its row locked for the change).
async fn requirement_project<C: ConnectionTrait>(db: &C, rid: Uuid) -> AppResult<(Uuid, Uuid)> {
    let row = db
        .query_one(st(
            "SELECT work_item_id, item_id FROM cp_material_requirements WHERE id = $1 AND archived_at IS NULL FOR UPDATE",
            vec![rid.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("requirement"))?;
    Ok((row.try_get("", "work_item_id")?, row.try_get("", "item_id")?))
}

async fn edit_requirement(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(rid): Path<Uuid>,
    Json(req): Json<RequirementInput>,
) -> AppResult<Json<ProjectMaterials>> {
    let txn = state.db.begin().await?;
    let (id, item) = requirement_project(&txn, rid).await?;
    planner(&txn, &user, id).await?;
    let notes = check_requirement(&txn, &user, id, &req).await?;
    let version = req.version.ok_or_else(|| AppError::bad("Reload the requirement and try again."))?;
    if req.item_id != item {
        let tied = count(
            txn.query_one(st(
                "SELECT (SELECT count(*) FROM cp_procurement_plans WHERE requirement_id = $1) + (SELECT count(*) FROM inv_reservations WHERE requirement_id = $1) AS n",
                vec![rid.into()],
            ))
            .await?,
        )?;
        if tied > 0 {
            return Err(AppError::bad("This requirement already has plans or reservations, so its item stays. Add a new requirement instead."));
        }
    }
    let n = txn
        .execute(st(
            "UPDATE cp_material_requirements SET activity_id = $3, item_id = $4, qty_e4 = $5, required_on = $6, bmp_boq_item_id = $7, notes = $8
             WHERE id = $1 AND version = $2",
            vec![
                rid.into(),
                version.into(),
                req.activity_id.into(),
                req.item_id.into(),
                req.qty.0.into(),
                req.required_on.into(),
                req.bmp_boq_item_id.into(),
                notes.into(),
            ],
        ))
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Conflict(STALE.into()));
    }
    let summary = format!("Needs {} by {}", req.qty, req.required_on);
    svc::audit(&txn, user.0.id, Some(id), "cp_material_requirement", Some(rid), "update", summary, "", None, Some(json!(req))).await?;
    let out = answer(&txn, &user, id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}

async fn archive_requirement(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(rid): Path<Uuid>,
    Json(req): Json<PlanStep>,
) -> AppResult<Json<ProjectMaterials>> {
    let txn = state.db.begin().await?;
    let (id, _) = requirement_project(&txn, rid).await?;
    planner(&txn, &user, id).await?;
    let open = count(
        txn.query_one(st(
            "SELECT (SELECT count(*) FROM cp_procurement_plans WHERE requirement_id = $1 AND state IN ('Requested','Approved','Ordered'))
                  + (SELECT count(*) FROM inv_reservations WHERE requirement_id = $1 AND state = 'Active') AS n",
            vec![rid.into()],
        ))
        .await?,
    )?;
    if open > 0 {
        return Err(AppError::bad("Cancel its open orders and release its reservations first."));
    }
    let n = txn
        .execute(st("UPDATE cp_material_requirements SET archived_at = now() WHERE id = $1 AND version = $2", vec![rid.into(), req.version.into()]))
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Conflict(STALE.into()));
    }
    svc::audit(&txn, user.0.id, Some(id), "cp_material_requirement", Some(rid), "archive", "Requirement removed".into(), &req.reason, None, None).await?;
    let out = answer(&txn, &user, id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}

// ------------------------------------------------------------------ procurement plans

fn check_days(p: &PlanInput) -> AppResult<()> {
    positive(p.qty)?;
    if !(0..=730).contains(&p.lead_time_days) || !(0..=90).contains(&p.inspection_days) || !(0..=90).contains(&p.buffer_days) {
        return Err(AppError::bad("Lead time is 0 to 730 days; inspection and buffer are 0 to 90 days each."));
    }
    Ok(())
}

async fn add_plan(State(state): State<AppState>, user: CurrentUser, Path(rid): Path<Uuid>, Json(req): Json<PlanInput>) -> AppResult<Json<ProjectMaterials>> {
    check_days(&req)?;
    let txn = state.db.begin().await?;
    let (id, item) = requirement_project(&txn, rid).await?;
    planner(&txn, &user, id).await?;
    let pid: Uuid = txn
        .query_one(st(
            "INSERT INTO cp_procurement_plans (requirement_id, work_item_id, item_id, qty_e4, lead_time_days, inspection_days, buffer_days, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
            vec![
                rid.into(),
                id.into(),
                item.into(),
                req.qty.0.into(),
                req.lead_time_days.into(),
                req.inspection_days.into(),
                req.buffer_days.into(),
                user.0.id.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("procurement plan"))?
        .try_get("", "id")?;
    svc::audit(&txn, user.0.id, Some(id), "cp_procurement_plan", Some(pid), "create", format!("Plan to buy {}", req.qty), "", None, Some(json!(req))).await?;
    let out = answer(&txn, &user, id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}

struct PlanRow {
    work_item_id: Uuid,
    state: PlanState,
    requested_by: Option<Uuid>,
}

async fn locked_plan<C: ConnectionTrait>(db: &C, pid: Uuid, version: i32) -> AppResult<PlanRow> {
    let row = db
        .query_one(st("SELECT work_item_id, state, requested_by, version FROM cp_procurement_plans WHERE id = $1 FOR UPDATE", vec![pid.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("procurement plan"))?;
    if row.try_get::<i32>("", "version")? != version {
        return Err(AppError::Conflict(STALE.into()));
    }
    Ok(PlanRow {
        work_item_id: row.try_get("", "work_item_id")?,
        state: try_dec(&row.try_get::<String>("", "state")?).ok_or_else(|| crate::convert::unreadable("procurement plan"))?,
        requested_by: row.try_get("", "requested_by")?,
    })
}

async fn edit_plan(State(state): State<AppState>, user: CurrentUser, Path(pid): Path<Uuid>, Json(req): Json<PlanInput>) -> AppResult<Json<ProjectMaterials>> {
    check_days(&req)?;
    let txn = state.db.begin().await?;
    let p = locked_plan(&txn, pid, req.version.ok_or_else(|| AppError::bad("Reload the plan and try again."))?).await?;
    planner(&txn, &user, p.work_item_id).await?;
    if p.state != PlanState::Planned {
        return Err(AppError::bad("Only a plan that hasn't been sent for approval can change. Cancel it and plan again."));
    }
    txn.execute(st(
        "UPDATE cp_procurement_plans SET qty_e4 = $2, lead_time_days = $3, inspection_days = $4, buffer_days = $5 WHERE id = $1",
        vec![pid.into(), req.qty.0.into(), req.lead_time_days.into(), req.inspection_days.into(), req.buffer_days.into()],
    ))
    .await?;
    let summary = format!("Plan to buy {}", req.qty);
    svc::audit(&txn, user.0.id, Some(p.work_item_id), "cp_procurement_plan", Some(pid), "update", summary, "", None, Some(json!(req))).await?;
    let out = answer(&txn, &user, p.work_item_id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Request,
    Approve,
    Order,
    Cancel,
}

/// One step of a plan: checks who may take it and from which state, then records it with its audit row.
async fn step(state: &AppState, user: &CurrentUser, pid: Uuid, version: i32, s: Step, reason: &str, order: Option<&OrderInput>) -> AppResult<ProjectMaterials> {
    let txn = state.db.begin().await?;
    let p = locked_plan(&txn, pid, version).await?;
    let from: &[PlanState] = match s {
        Step::Request => &[PlanState::Planned],
        Step::Approve => &[PlanState::Requested],
        Step::Order => &[PlanState::Approved],
        Step::Cancel => &[PlanState::Planned, PlanState::Requested, PlanState::Approved, PlanState::Ordered],
    };
    if s == Step::Approve {
        reader(user)?;
        user.require(Permission::ApproveFinancial)?;
        is_project(&txn, p.work_item_id).await?;
        if p.requested_by == Some(user.0.id) {
            return Err(AppError::forbidden("You asked for this order, so someone else approves it."));
        }
    } else {
        planner(&txn, user, p.work_item_id).await?;
    }
    if !from.contains(&p.state) {
        return Err(AppError::Conflict(format!("This plan is {} now. Reload it to see what changed.", p.state.label().to_lowercase())));
    }
    let (action, sql, vals): (&str, &str, Vec<sea_orm::Value>) = match s {
        Step::Request => (
            "request",
            "UPDATE cp_procurement_plans SET state = 'Requested', requested_by = $2, requested_at = now() WHERE id = $1",
            vec![pid.into(), user.0.id.into()],
        ),
        Step::Approve => (
            "approve",
            "UPDATE cp_procurement_plans SET state = 'Approved', approved_by = $2, approved_at = now() WHERE id = $1",
            vec![pid.into(), user.0.id.into()],
        ),
        Step::Order => {
            let o = order.ok_or_else(|| AppError::bad("Enter the expected delivery date."))?;
            if let Some(purchase) = o.bmp_purchase_id {
                user.require(Permission::EditFinancial)?;
                let fin = linked(&txn, user, p.work_item_id).await?;
                let owner = txn
                    .query_one(st("SELECT project_id FROM bmp_purchases WHERE id = $1", vec![purchase.into()]))
                    .await?
                    .ok_or_else(|| AppError::bad("That purchase is no longer in Financial."))?
                    .try_get::<Uuid>("", "project_id")?;
                if owner != fin {
                    return Err(AppError::bad("That purchase belongs to another Financial project."));
                }
            }
            (
                "order",
                "UPDATE cp_procurement_plans SET state = 'Ordered', expected_on = $2, bmp_purchase_id = $3 WHERE id = $1",
                vec![pid.into(), o.expected_on.into(), o.bmp_purchase_id.into()],
            )
        }
        Step::Cancel => (
            "cancel",
            "UPDATE cp_procurement_plans SET state = 'Cancelled', reason = $2 WHERE id = $1",
            vec![pid.into(), trimmed(reason, 2000, "reason for cancelling", true)?.into()],
        ),
    };
    txn.execute(st(sql, vals)).await?;
    svc::audit(&txn, user.0.id, Some(p.work_item_id), "cp_procurement_plan", Some(pid), action, format!("Plan {action}"), reason, None, order.map(|o| json!(o))).await?;
    let out = answer(&txn, user, p.work_item_id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(out)
}

async fn request_plan(State(state): State<AppState>, user: CurrentUser, Path(pid): Path<Uuid>, Json(req): Json<PlanStep>) -> AppResult<Json<ProjectMaterials>> {
    Ok(Json(step(&state, &user, pid, req.version, Step::Request, &req.reason, None).await?))
}

async fn approve_plan(State(state): State<AppState>, user: CurrentUser, Path(pid): Path<Uuid>, Json(req): Json<PlanStep>) -> AppResult<Json<ProjectMaterials>> {
    Ok(Json(step(&state, &user, pid, req.version, Step::Approve, &req.reason, None).await?))
}

async fn order_plan(State(state): State<AppState>, user: CurrentUser, Path(pid): Path<Uuid>, Json(req): Json<OrderInput>) -> AppResult<Json<ProjectMaterials>> {
    Ok(Json(step(&state, &user, pid, req.version, Step::Order, "", Some(&req)).await?))
}

async fn cancel_plan(State(state): State<AppState>, user: CurrentUser, Path(pid): Path<Uuid>, Json(req): Json<PlanStep>) -> AppResult<Json<ProjectMaterials>> {
    Ok(Json(step(&state, &user, pid, req.version, Step::Cancel, &req.reason, None).await?))
}

// ------------------------------------------------------------------ reservations

async fn reserve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReservationInput>) -> AppResult<Json<ProjectMaterials>> {
    let txn = state.db.begin().await?;
    holder(&txn, &user, id).await?;
    let rid = inv::reserve(&txn, &req, id, user.0.id).await?;
    svc::audit(&txn, user.0.id, Some(id), "inv_reservation", Some(rid), "create", format!("Reserved {}", req.qty), "", None, Some(json!(req))).await?;
    let out = answer(&txn, &user, id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}

async fn release(State(state): State<AppState>, user: CurrentUser, Path(rid): Path<Uuid>, Json(req): Json<PlanStep>) -> AppResult<Json<ProjectMaterials>> {
    let txn = state.db.begin().await?;
    let r = inv::one_reservation(&txn, rid).await?;
    holder(&txn, &user, r.work_item_id).await?;
    let after = inv::release(&txn, rid, req.version).await?;
    let summary = format!("Released {}", Qty(r.qty.0 - r.issued.0));
    svc::audit(&txn, user.0.id, Some(r.work_item_id), "inv_reservation", Some(rid), "release", summary, &req.reason, None, Some(json!(after))).await?;
    let out = answer(&txn, &user, r.work_item_id).await?;
    txn.commit().await?;
    state.hub.changed(SCOPE).await;
    Ok(Json(out))
}
