//! `/api/financial/*`: the reads of the imported BMP records, the review queue and the V3.3 import
//! (Phase 13A), and the project and BOQ writes (Phase 14A, `services::financial_write`), and
//! the purchase writes (Phase 15A, `services::financial_purchase`), and incomes, receipt files, closeout, the ledger,
//! the audit trail and the undo of a delete (Phase 16A, `services::financial_income`, `financial_closeout`, `financial_restore`).
//!
//! Every route sits behind `gate` (the Workspaces switch on, D-45, and `AccessFinancial`, D-44), then
//! checks its own permission. `GET /api/financial` (workspace entry) stays in `routes::workspaces`.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::routing::{get, post};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::financial::{
    AttachRequest, AttachmentRow, BoqInput, BoqRow, BoqUpdate, BulkDeleteRequest, BulkStageRequest, CloseoutRequest, DeleteRequest, IncomeInput, IncomeRow, IncomeUpdate, MoveRequest, ReopenRequest, ProjectInput, ProjectList, ProjectRow, ProjectUpdate, PurchaseBoard,
    ProjectLinks, PurchaseInput, PurchaseLinks, PurchaseRow, PurchaseUpdate, ResolveRequest, ReviewList, ReviewRow, StageRequest, TotalsReply, REVIEW_KINDS,
};
use shared::financial_ledger::{AuditPage, AuditQuery, Ledger, RestoreReply, RestoreRequest};
use shared::ws::DataScope;
use shared::{Permission, User};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::financial_write::{self as write, MAX_REASON};
use crate::services::financial_closeout as close;
use crate::services::financial_links as links;
use crate::services::financial_income as inc;
use crate::services::financial_purchase as buy;
use crate::services::financial_restore as undo;
use crate::services::financial_totals as totals;
use crate::services::financial_search as find;
use crate::services::{financial_import, vault};
use crate::routes::maint::Scope;
use crate::state::{AppState, CurrentUser};

/// The biggest backup the import takes (V3.3 holds attachments as data URLs inside the JSON).
const IMPORT_LIMIT: usize = 256 * 1024 * 1024;
/// A receipt is at most 10 MB, which is about 13.5 MB as a data URL.
const ATTACH_LIMIT: usize = 16 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/financial/projects", get(projects).post(create_project))
        .route("/financial/projects/{id}", get(project).put(edit_project))
        .route("/financial/projects/{id}/delete", post(delete_project))
        .route("/financial/projects/{id}/links", get(project_links))
        .route("/financial/projects/{id}/totals", get(totals))
        .route("/financial/projects/{id}/boq", get(boq).post(insert_boq))
        .route("/financial/boq/{id}", axum::routing::put(edit_boq))
        .route("/financial/boq/{id}/move", post(move_boq))
        .route("/financial/boq/{id}/duplicate", post(duplicate_boq))
        .route("/financial/boq/{id}/delete", post(delete_boq))
        .route("/financial/boq-names", get(boq_names))
        .route("/financial/projects/{id}/purchases", get(purchases).post(create_purchase))
        .route("/financial/projects/{id}/purchases/stage", post(bulk_stage))
        .route("/financial/projects/{id}/purchases/delete", post(delete_purchases))
        .route("/financial/purchases/{id}", get(purchase).put(edit_purchase))
        .route("/financial/purchases/{id}/stage", post(set_stage))
        .route("/financial/purchases/{id}/links", get(purchase_links))
        .route("/financial/purchases/{id}/duplicate", post(duplicate_purchase))
        .route("/financial/projects/{id}/incomes", get(incomes).post(create_income))
        .route("/financial/incomes/{id}", get(income).put(edit_income))
        .route("/financial/incomes/{id}/delete", post(delete_income))
        .route("/financial/purchases/{id}/attachments", post(attach_purchase).layer(DefaultBodyLimit::max(ATTACH_LIMIT)))
        .route("/financial/incomes/{id}/attachments", post(attach_income).layer(DefaultBodyLimit::max(ATTACH_LIMIT)))
        .route("/financial/attachments/{id}", get(attachment))
        .route("/financial/attachments/{id}/delete", post(remove_attachment))
        .route("/financial/projects/{id}/closeout", post(closeout))
        .route("/financial/projects/{id}/reopen", post(reopen))
        .route("/financial/projects/{id}/ledger", get(ledger))
        .route("/financial/audit", get(audit_trail))
        .route("/financial/audit/restore", post(restore))
        .route("/financial/review", get(review))
        .route("/financial/review/{id}/resolve", post(resolve))
        .route("/financial/import", post(import).layer(DefaultBodyLimit::max(IMPORT_LIMIT)))
        .route("/financial/search", get(search))
}

/// Same entry rule as `GET /api/financial`: the Workspaces switch on, and an explicit grant.
pub(crate) async fn gate(State(state): State<AppState>, req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let on = crate::services::load_settings(&state.db).await.map(|s| s.workspaces_enabled).unwrap_or(false);
    match entry(on, req.extensions().get::<User>()) {
        Ok(()) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

fn entry(workspaces_on: bool, user: Option<&User>) -> AppResult<()> {
    if !workspaces_on {
        return Err(AppError::forbidden("The Workspaces module is switched off (Access > Modules)."));
    }
    match user {
        Some(u) if u.can(Permission::AccessFinancial) => Ok(()),
        _ => Err(AppError::forbidden("The Financial workspace isn't open to you.")),
    }
}

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

fn plain(v: Option<Value>) -> AppResult<String> {
    Ok(match v {
        Some(v) => vault::open(v)?.as_str().unwrap_or_default().to_string(),
        None => String::new(),
    })
}

// ---- projects ----

#[derive(Deserialize, Default)]
struct ProjectsQuery {
    /// `active` (active and audited, as BMP), `closed` (completed) or `all` (default).
    status: Option<String>,
}

/// `GET /api/financial/projects`
async fn projects(State(state): State<AppState>, me: CurrentUser, Query(q): Query<ProjectsQuery>) -> AppResult<Json<ProjectList>> {
    Ok(Json(list_projects(&state.db, &me, q).await?))
}

async fn list_projects(db: &impl ConnectionTrait, me: &CurrentUser, q: ProjectsQuery) -> AppResult<ProjectList> {
    me.require(Permission::ViewFinancial)?;
    let filter = match q.status.as_deref().unwrap_or("all") {
        "active" => "p.status IN ('active', 'audited')",
        "closed" => "p.status = 'completed'",
        "all" => "TRUE",
        _ => return Err(AppError::bad("status must be active, closed or all.")),
    };
    let items = write::project_rows(db, filter, vec![]).await?;
    let total = items.len() as i64;
    Ok(ProjectList { items, total })
}

/// `GET /api/financial/projects/{id}/totals`
async fn totals(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<TotalsReply>> {
    Ok(Json(project_totals(&state.db, &me, id).await?))
}

// ---- project and BOQ writes (Phase 14A) ----

/// `POST /api/financial/projects` (Edit)
async fn create_project(State(state): State<AppState>, me: CurrentUser, Json(input): Json<ProjectInput>) -> AppResult<Json<ProjectRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let id = write::create_project(&txn, &me, &input).await?;
    let detail = write::detail(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(detail))
}

/// `GET /api/financial/projects/{id}` (View); 404 when missing.
async fn project(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ProjectRow>> {
    me.require(Permission::ViewFinancial)?;
    Ok(Json(write::detail(&state.db, id).await?))
}

/// `PUT /api/financial/projects/{id}` (Edit) with the version the person saw.
async fn edit_project(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ProjectUpdate>) -> AppResult<Json<ProjectRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    write::edit_project(&txn, &me, id, &req).await?;
    let detail = write::detail(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(detail))
}

/// `POST /api/financial/projects/{id}/delete` (Approve) with a reason and the version.
async fn delete_project(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DeleteRequest>) -> AppResult<StatusCode> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    write::delete_project(&txn, &me, id, &req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/financial/projects/{id}/links` (View): the linked Construction projects the caller can open, and no others (D-95).
async fn project_links(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ProjectLinks>> {
    me.require(Permission::ViewFinancial)?;
    Ok(Json(links::project_links(&state.db, &me, id).await?))
}

/// `GET /api/financial/purchases/{id}/links` (View): the linked replacement requests the caller can open, and no others (D-95).
async fn purchase_links(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<PurchaseLinks>> {
    me.require(Permission::ViewFinancial)?;
    let scope = Scope::load(&state.db, &me).await?;
    Ok(Json(links::purchase_links(&state.db, &me, &scope, id).await?))
}

/// `GET /api/financial/projects/{id}/boq` (View): the items in order.
async fn boq(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<BoqRow>>> {
    me.require(Permission::ViewFinancial)?;
    write::project_exists(&state.db, id).await?;
    Ok(Json(write::boq_rows(&state.db, id).await?))
}

#[derive(Deserialize, Default)]
struct AtQuery {
    /// 0-based place; default the end.
    at: Option<usize>,
}

/// `POST /api/financial/projects/{id}/boq?at=N` (Edit)
async fn insert_boq(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Query(q): Query<AtQuery>, Json(input): Json<BoqInput>) -> AppResult<Json<BoqRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let item = write::insert_boq(&txn, &me, id, q.at, &input).await?;
    let row = write::boq_row(&txn, item).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `PUT /api/financial/boq/{id}` (Edit) with the version the person saw.
async fn edit_boq(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<BoqUpdate>) -> AppResult<Json<BoqRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    write::edit_boq(&txn, &me, id, &req).await?;
    let row = write::boq_row(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/boq/{id}/move` (Edit): returns the project's items in their new order.
async fn move_boq(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<MoveRequest>) -> AppResult<Json<Vec<BoqRow>>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    write::move_boq(&txn, &me, id, &req).await?;
    let rows = write::boq_rows(&txn, write::project_of(&txn, id).await?).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(rows))
}

/// `POST /api/financial/boq/{id}/duplicate` (Edit)
async fn duplicate_boq(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<BoqRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let copy = write::duplicate_boq(&txn, &me, id).await?;
    let row = write::boq_row(&txn, copy).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/boq/{id}/delete` (Approve) with a reason and the version.
async fn delete_boq(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DeleteRequest>) -> AppResult<StatusCode> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    write::delete_boq(&txn, &me, id, &req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/financial/boq-names` (View)
async fn boq_names(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<Vec<String>>> {
    me.require(Permission::ViewFinancial)?;
    Ok(Json(write::boq_names(&state.db).await?))
}

// ---- purchases (Phase 15A) ----

/// `GET /api/financial/projects/{id}/purchases` (View): the board and its summary.
async fn purchases(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<PurchaseBoard>> {
    me.require(Permission::ViewFinancial)?;
    write::project_exists(&state.db, id).await?;
    Ok(Json(buy::purchase_board(&state.db, id).await?))
}

/// `POST /api/financial/projects/{id}/purchases` (Edit). A likely duplicate is a 409 until `duplicate_ok`.
async fn create_purchase(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<PurchaseInput>) -> AppResult<Json<PurchaseRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let made = buy::create_purchase(&txn, &me, id, &input).await?;
    let row = buy::purchase_row(&txn, made).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/projects/{id}/purchases/stage` (Edit): the purchases move forward, or none does.
async fn bulk_stage(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<BulkStageRequest>) -> AppResult<Json<PurchaseBoard>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    buy::bulk_stage(&txn, &me, id, &req).await?;
    let board = buy::purchase_board(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(board))
}

/// `POST /api/financial/projects/{id}/purchases/delete` (Approve) with a reason: all or nothing.
async fn delete_purchases(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<BulkDeleteRequest>) -> AppResult<Json<PurchaseBoard>> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    buy::delete_purchases(&txn, &me, id, &req).await?;
    let board = buy::purchase_board(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(board))
}

/// `GET /api/financial/purchases/{id}` (View)
async fn purchase(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<PurchaseRow>> {
    me.require(Permission::ViewFinancial)?;
    Ok(Json(buy::purchase_row(&state.db, id).await?))
}

/// `PUT /api/financial/purchases/{id}` (Edit) with the version the person saw; a move back also needs Approve.
async fn edit_purchase(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<PurchaseUpdate>) -> AppResult<Json<PurchaseRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    buy::edit_purchase(&txn, &me, id, &req).await?;
    let row = buy::purchase_row(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/purchases/{id}/stage` (Edit; back needs Approve and a reason): the purchase as stored.
async fn set_stage(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<StageRequest>) -> AppResult<Json<PurchaseRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    buy::set_stage(&txn, &me, id, &req).await?;
    let row = buy::purchase_row(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/purchases/{id}/duplicate` (Edit)
async fn duplicate_purchase(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<PurchaseRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let copy = buy::duplicate_purchase(&txn, &me, id).await?;
    let row = buy::purchase_row(&txn, copy).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

// ---- incomes, receipt files, closeout, the ledger, the audit trail and undo (Phase 16A) ----

/// `GET /api/financial/projects/{id}/incomes` (View)
async fn incomes(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<IncomeRow>>> {
    me.require(Permission::ViewFinancial)?;
    write::project_exists(&state.db, id).await?;
    Ok(Json(inc::income_rows(&state.db, id).await?))
}

/// `POST /api/financial/projects/{id}/incomes` (Edit). A likely duplicate is a 409 until `duplicate_ok`.
async fn create_income(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<IncomeInput>) -> AppResult<Json<IncomeRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let made = inc::create_income(&txn, &me, id, &input).await?;
    let row = inc::income_row(&txn, made).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `GET /api/financial/incomes/{id}` (View)
async fn income(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<IncomeRow>> {
    me.require(Permission::ViewFinancial)?;
    Ok(Json(inc::income_row(&state.db, id).await?))
}

/// `PUT /api/financial/incomes/{id}` (Edit) with the version the person saw.
async fn edit_income(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<IncomeUpdate>) -> AppResult<Json<IncomeRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    inc::edit_income(&txn, &me, id, &req).await?;
    let row = inc::income_row(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/incomes/{id}/delete` (Approve) with a reason and the version.
async fn delete_income(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DeleteRequest>) -> AppResult<StatusCode> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    inc::delete_income(&txn, &me, id, &req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn attach(state: AppState, me: CurrentUser, owner_type: &str, id: Uuid, req: AttachRequest) -> AppResult<Json<AttachmentRow>> {
    me.require(Permission::EditFinancial)?;
    let txn = state.db.begin().await?;
    let row = inc::attach(&txn, &me, &state.upload_dir, owner_type, id, &req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// `POST /api/financial/purchases/{id}/attachments` (Edit): a JPEG, WebP or PNG data URL.
async fn attach_purchase(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AttachRequest>) -> AppResult<Json<AttachmentRow>> {
    attach(state, me, "purchase", id, req).await
}

/// `POST /api/financial/incomes/{id}/attachments` (Edit)
async fn attach_income(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AttachRequest>) -> AppResult<Json<AttachmentRow>> {
    attach(state, me, "income", id, req).await
}

/// `GET /api/financial/attachments/{id}` (View): the picture, never served by `/uploads`.
async fn attachment(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Response> {
    let (path, mime, name) = inc::attachment_file(&state.db, &me, &state.upload_dir, id).await?;
    let bytes = tokio::fs::read(&path).await.map_err(|e| AppError::Internal(e.into()))?;
    let headers = [
        (header::CONTENT_TYPE, mime),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CACHE_CONTROL, "private, max-age=3600".to_string()),
        (header::CONTENT_DISPOSITION, format!("inline; filename=\"{name}\"")),
    ];
    Ok((StatusCode::OK, headers, bytes).into_response())
}

/// `POST /api/financial/attachments/{id}/delete` (Approve) with a reason and the version.
async fn remove_attachment(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<DeleteRequest>) -> AppResult<StatusCode> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    inc::remove_attachment(&txn, &me, id, &req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/financial/projects/{id}/closeout` (Approve) with the project's version.
async fn closeout(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<CloseoutRequest>) -> AppResult<Json<ProjectRow>> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    close::closeout(&txn, &me, id, &req).await?;
    let detail = write::detail(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(detail))
}

/// `POST /api/financial/projects/{id}/reopen` (Approve) with a reason and the version.
async fn reopen(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReopenRequest>) -> AppResult<Json<ProjectRow>> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    close::reopen(&txn, &me, id, &req).await?;
    let detail = write::detail(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(detail))
}

/// `GET /api/financial/projects/{id}/ledger` (View)
async fn ledger(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Ledger>> {
    me.require(Permission::ViewFinancial)?;
    write::project_exists(&state.db, id).await?;
    Ok(Json(close::project_ledger(&state.db, id).await?))
}

#[derive(Deserialize, Default)]
struct SearchQuery {
    q: Option<String>,
    project: Option<Uuid>,
}

/// `GET /api/financial/search?q=&project=` (View): materials, sellers, BOQ items and projects, ten each at most.
async fn search(State(state): State<AppState>, me: CurrentUser, Query(q): Query<SearchQuery>) -> AppResult<Json<shared::financial_search::FinancialSearch>> {
    me.require(Permission::ViewFinancial)?;
    Ok(Json(find::search(&state.db, &me, q.project, q.q.as_deref().unwrap_or_default()).await?))
}

/// `GET /api/financial/audit?project=&action=&before=` (View): 50 a page, newest first.
async fn audit_trail(State(state): State<AppState>, me: CurrentUser, Query(q): Query<AuditQuery>) -> AppResult<Json<AuditPage>> {
    Ok(Json(undo::audit_page(&state.db, &me, &q).await?))
}

/// `POST /api/financial/audit/restore` (Approve): brings deleted records back, all or nothing.
async fn restore(State(state): State<AppState>, me: CurrentUser, Json(req): Json<RestoreRequest>) -> AppResult<Json<RestoreReply>> {
    me.require(Permission::ApproveFinancial)?;
    let txn = state.db.begin().await?;
    let done = undo::restore(&txn, &me, &req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(done))
}

async fn project_totals(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<TotalsReply> {
    me.require(Permission::ViewFinancial)?;
    totals::project_totals(db, id).await
}

// ---- review queue ----

#[derive(Deserialize, Default)]
struct ReviewQuery {
    /// `Open` (default) or `Resolved`.
    status: Option<String>,
    kind: Option<String>,
    limit: Option<i64>,
}

fn review_row(r: &sea_orm::QueryResult) -> AppResult<ReviewRow> {
    Ok(ReviewRow {
        id: r.try_get("", "id")?,
        kind: r.try_get("", "kind")?,
        collection: r.try_get("", "collection")?,
        source_key: r.try_get("", "source_key")?,
        detail: r.try_get("", "detail")?,
        status: r.try_get("", "status")?,
        reason: r.try_get::<Option<Value>>("", "reason_sealed")?.map(|v| plain(Some(v))).transpose()?,
        resolved_at: r.try_get("", "resolved_at")?,
        resolved_by: r.try_get("", "resolved_by")?,
    })
}

const REVIEW_COLUMNS: &str = "id, kind, collection, source_key, detail, status, reason_sealed, resolved_by, resolved_at";

/// `GET /api/financial/review`
async fn review(State(state): State<AppState>, me: CurrentUser, Query(q): Query<ReviewQuery>) -> AppResult<Json<ReviewList>> {
    Ok(Json(list_review(&state.db, &me, q).await?))
}

async fn list_review(db: &impl ConnectionTrait, me: &CurrentUser, q: ReviewQuery) -> AppResult<ReviewList> {
    me.require(Permission::ViewFinancial)?;
    let status = q.status.unwrap_or_else(|| "Open".into());
    if !["Open", "Resolved"].contains(&status.as_str()) {
        return Err(AppError::bad("status must be Open or Resolved."));
    }
    if q.kind.as_deref().is_some_and(|k| !REVIEW_KINDS.contains(&k)) {
        return Err(AppError::bad("That isn't a kind of review item."));
    }
    let limit = q.limit.unwrap_or(500).clamp(1, 1000);
    let rows = db
        .query_all(stmt(
            &format!("SELECT {REVIEW_COLUMNS} FROM bmp_review_items WHERE status = $1 AND ($2::text IS NULL OR kind = $2) ORDER BY created_at DESC, collection, source_key, kind LIMIT $3"),
            vec![status.clone().into(), q.kind.clone().into(), limit.into()],
        ))
        .await?;
    let total: i64 = db
        .query_one(stmt("SELECT count(*) AS n FROM bmp_review_items WHERE status = $1 AND ($2::text IS NULL OR kind = $2)", vec![status.into(), q.kind.into()]))
        .await?
        .map(|r| r.try_get("", "n"))
        .transpose()?
        .unwrap_or(0);
    Ok(ReviewList { items: rows.iter().map(review_row).collect::<AppResult<_>>()?, total })
}

/// `POST /api/financial/review/{id}/resolve`
async fn resolve(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ResolveRequest>) -> AppResult<Json<ReviewRow>> {
    let txn = state.db.begin().await?;
    let row = resolve_review(&txn, &me, id, req).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Financial]).await;
    Ok(Json(row))
}

/// Closes one item with a reason and writes the audit row in the same transaction. An item already
/// resolved is a conflict (409): somebody else decided first. Resolving changes no record.
async fn resolve_review(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: ResolveRequest) -> AppResult<ReviewRow> {
    me.require(Permission::ApproveFinancial)?;
    let reason = req.reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why this item is settled."));
    }
    if reason.chars().count() > MAX_REASON {
        return Err(AppError::bad(format!("Keep the reason under {MAX_REASON} characters.")));
    }
    let sealed = vault::seal(&Value::String(reason.to_string()))?;
    let done = db
        .query_one(stmt(
            &format!("UPDATE bmp_review_items SET status = 'Resolved', reason_sealed = $2, resolved_by = $3, resolved_at = now() WHERE id = $1 AND status = 'Open' RETURNING {REVIEW_COLUMNS}"),
            vec![id.into(), sealed.clone().into(), me.0.id.into()],
        ))
        .await?;
    let Some(done) = done else {
        let exists = db.query_one(stmt("SELECT 1 AS found FROM bmp_review_items WHERE id = $1", vec![id.into()])).await?.is_some();
        return Err(if exists { AppError::Conflict("Somebody already settled this item. Reload the list.".into()) } else { AppError::not_found("review item") });
    };
    let row = review_row(&done)?;
    db.execute(stmt(
        "INSERT INTO bmp_audit_events (origin, actor, entity_type, entity_id, action, before_sealed, after_sealed, reason_sealed) VALUES ('native',$1,'review',$2,'RESOLVE',$3,$4,$5)",
        vec![
            me.0.id.into(),
            id.into(),
            vault::seal(&json!({ "status": "Open", "kind": row.kind, "collection": row.collection, "source_key": row.source_key }))?.into(),
            vault::seal(&json!({ "status": "Resolved" }))?.into(),
            sealed.into(),
        ],
    ))
    .await?;
    Ok(row)
}

// ---- import ----

#[derive(Deserialize, Default)]
struct ImportQuery {
    /// A dry run unless true.
    commit: Option<bool>,
    /// The file's own SHA-256, as the dry run reported it; a commit needs it until the export is registered.
    approved_sha256: Option<String>,
    name: Option<String>,
}

/// `POST /api/financial/import` with the V3.3 backup as the body. A dry run (default) needs
/// `EditFinancial` and writes nothing; `?commit=true&approved_sha256=...` needs `ApproveFinancial`.
async fn import(State(state): State<AppState>, me: CurrentUser, Query(q): Query<ImportQuery>, body: Bytes) -> AppResult<Json<Value>> {
    let commit = q.commit.unwrap_or(false);
    if commit {
        me.require(Permission::ApproveFinancial)?;
    } else {
        me.require(Permission::EditFinancial)?;
    }
    let name: String = q.name.unwrap_or_default().chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ')).take(200).collect();
    let name = if name.trim().is_empty() { "upload.json".to_string() } else { name };
    let opts = financial_import::Options { commit, approved_sha256: q.approved_sha256, upload_dir: Some(state.upload_dir.clone()), actor: Some(me.0.id) };
    match financial_import::run(&state.db, &body, &name, &opts).await {
        Ok(report) => {
            if commit {
                state.hub.changed(&[DataScope::Financial]).await;
            }
            Ok(Json(report))
        }
        Err(e) if e.to_string().starts_with("refused") => Err(AppError::bad(e.to_string())),
        Err(e) => Err(AppError::Internal(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::money::Stage;
    use shared::{AccessOverrides, UserRole};

    fn user(role: UserRole, granted: &[Permission]) -> CurrentUser {
        let mut u: User = serde_json::from_value(json!({ "id": Uuid::nil(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": [] })).unwrap();
        u.permissions = AccessOverrides { granted: granted.to_vec(), revoked: vec![] }.effective(role);
        CurrentUser(u)
    }

    #[test]
    fn the_gate_needs_the_workspaces_switch_and_the_workspace_grant() {
        let with = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial]);
        let without = user(UserRole::OfficeAdmin, &[]);
        assert!(entry(true, Some(&with.0)).is_ok());
        assert!(matches!(entry(false, Some(&with.0)), Err(AppError::Forbidden(_))), "closed while the Workspaces switch is off (D-45)");
        assert!(matches!(entry(true, Some(&without.0)), Err(AppError::Forbidden(_))), "no one starts with Financial (D-44)");
        assert!(matches!(entry(true, None), Err(AppError::Forbidden(_))));
    }

    #[test]
    fn the_review_kinds_a_filter_accepts_are_the_shared_list() {
        assert!(REVIEW_KINDS.contains(&"Overpaid") && !REVIEW_KINDS.contains(&"overpaid"));
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL) ----

    const FIXTURE: &str = include_str!("../../tests/fixtures/bmp_v33_synthetic.json");

    async fn imported() -> Option<sea_orm::DatabaseTransaction> {
        let db = crate::testdb::connect().await?;
        let txn = db.begin().await.unwrap();
        let tables: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("bmp_") || t.starts_with("fin_")).collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", tables.join(", "))).await.unwrap();
        let sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(FIXTURE.as_bytes()));
        let opts = financial_import::Options { commit: true, approved_sha256: Some(sha), upload_dir: None, actor: None };
        financial_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts).await.unwrap();
        Some(txn)
    }

    #[tokio::test]
    async fn the_demo_project_totals_and_every_route_permission() {
        let Some(txn) = imported().await else { return };
        let viewer = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial]);
        let nobody = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial]);
        let approver = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial, Permission::ApproveFinancial]);

        assert!(matches!(list_projects(&txn, &nobody, ProjectsQuery::default()).await, Err(AppError::Forbidden(_))));
        let list = list_projects(&txn, &viewer, ProjectsQuery::default()).await.unwrap();
        assert_eq!(list.total, 2);
        let demo = list.items.iter().find(|p| p.source_id.as_deref() == Some("proj_demo_1")).unwrap();
        assert_eq!((demo.client.as_str(), demo.purchases, demo.boq_items, demo.incomes), ("Dr. Aris Thorne", 3, 4, 1));
        assert_eq!(demo.open_review_items, 1, "the demo seed's own overpayment");

        assert!(matches!(project_totals(&txn, &nobody, demo.id).await, Err(AppError::Forbidden(_))));
        assert!(matches!(project_totals(&txn, &viewer, Uuid::new_v4()).await, Err(AppError::NotFound(_))), "a missing project is 404");
        let t = project_totals(&txn, &viewer, demo.id).await.unwrap();
        assert_eq!(
            (t.budget.cents, t.committed.cents, t.paid.cents, t.pending.cents, t.income.cents, t.cash.cents),
            (26_720_000, 24_700_000, 9_600_000, 15_100_000, 30_000_000, 20_400_000)
        );
        assert_eq!((t.paid.text.as_str(), t.pending_by_purchase.cents, t.overpaid.cents), ("\u{20b1}96,000.00", 15_200_000, 100_000));
        assert!(t.sanity.discrepancies.iter().any(|d| d.record_id.len() == 36), "PO_OVERPAID names the purchase");
        let edge = list.items.iter().find(|p| p.source_id.as_deref() == Some("proj_edge_1")).unwrap();
        assert_eq!(project_totals(&txn, &viewer, edge.id).await.unwrap().ambiguous_purchases, 1);

        // The review queue: readable with View, closed with Approve and a reason, once.
        assert!(matches!(list_review(&txn, &nobody, ReviewQuery::default()).await, Err(AppError::Forbidden(_))));
        let open = list_review(&txn, &viewer, ReviewQuery::default()).await.unwrap();
        assert!(open.total >= 20 && open.items.iter().all(|r| r.status == "Open"));
        assert!(matches!(list_review(&txn, &viewer, ReviewQuery { kind: Some("Nope".into()), ..Default::default() }).await, Err(AppError::BadRequest(_))));
        let overpaid = list_review(&txn, &viewer, ReviewQuery { kind: Some("Overpaid".into()), ..Default::default() }).await.unwrap();
        assert_eq!(overpaid.total, 2);
        let item = overpaid.items[0].id;
        assert!(matches!(resolve_review(&txn, &viewer, item, ResolveRequest { reason: "ok".into() }).await, Err(AppError::Forbidden(_))));
        assert!(matches!(resolve_review(&txn, &approver, item, ResolveRequest { reason: "  ".into() }).await, Err(AppError::BadRequest(_))), "a reason is required");
        assert!(matches!(resolve_review(&txn, &approver, Uuid::new_v4(), ResolveRequest { reason: "ok".into() }).await, Err(AppError::NotFound(_))));
        // The actor is stored as a foreign key, so this needs a real account; without one, the rest is skipped.
        let Some(actor) = txn.query_one(Statement::from_string(DatabaseBackend::Postgres, "SELECT id FROM users LIMIT 1")).await.unwrap() else { return txn.rollback().await.unwrap() };
        let mut approver = approver;
        approver.0.id = actor.try_get("", "id").unwrap();
        let done = resolve_review(&txn, &approver, item, ResolveRequest { reason: "Checked with the supplier".into() }).await.unwrap();
        assert_eq!((done.status.as_str(), done.reason.as_deref(), done.resolved_by), ("Resolved", Some("Checked with the supplier"), Some(approver.0.id)));
        assert!(matches!(resolve_review(&txn, &approver, item, ResolveRequest { reason: "again".into() }).await, Err(AppError::Conflict(_))), "a second decision is a conflict");
        let n: i64 = txn.query_one(Statement::from_string(DatabaseBackend::Postgres, "SELECT count(*) AS n FROM bmp_audit_events WHERE action = 'RESOLVE' AND entity_type = 'review'")).await.unwrap().unwrap().try_get("", "n").unwrap();
        assert_eq!(n, 1);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_list_filter_counts_audited_as_active() {
        let Some(txn) = imported().await else { return };
        let viewer = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial]);
        txn.execute_unprepared("INSERT INTO bmp_projects (origin, name, status) VALUES ('native', 'F-active', 'active'), ('native', 'F-audited', 'audited'), ('native', 'F-completed', 'completed')")
            .await
            .unwrap();
        let q = |s: &str| ProjectsQuery { status: Some(s.into()) };
        // Rows made in one transaction share created_at, so their order is by id: compare sorted.
        let names = |l: ProjectList| {
            let mut v: Vec<String> = l.items.into_iter().map(|p| p.name).filter(|n| n.starts_with("F-")).collect();
            v.sort();
            v
        };
        assert_eq!(names(list_projects(&txn, &viewer, q("active")).await.unwrap()), ["F-active", "F-audited"], "Active includes audited (BMP-189-06)");
        assert_eq!(names(list_projects(&txn, &viewer, q("closed")).await.unwrap()), ["F-completed"]);
        assert_eq!(names(list_projects(&txn, &viewer, q("all")).await.unwrap()).len(), 3);
        assert!(matches!(list_projects(&txn, &viewer, q("open")).await, Err(AppError::BadRequest(_))));
        txn.rollback().await.unwrap();
    }

    // ---- purchases (Phase 15A) ----

    async fn purchase_id(txn: &impl ConnectionTrait, source: &str) -> Uuid {
        txn.query_one(stmt("SELECT id FROM bmp_purchases WHERE source_id = $1", vec![source.into()])).await.unwrap().unwrap().try_get("", "id").unwrap()
    }

    /// An imported record's first edit must state what the import left blank (D-78); this fills the blanks.
    fn completed(mut i: PurchaseInput) -> PurchaseInput {
        if i.supplier.is_empty() {
            i.supplier = "Supplier".into();
        }
        i.delivery_date = i.delivery_date.or(chrono::NaiveDate::from_ymd_opt(2026, 1, 1));
        for c in i.charges.iter_mut().filter(|c| c.description.trim().is_empty()) {
            c.description = "Charge".into();
        }
        i
    }

    fn edit_of(version: i32, purchase: PurchaseInput) -> PurchaseUpdate {
        PurchaseUpdate { version, purchase, reason: String::new() }
    }

    #[tokio::test]
    async fn the_board_and_the_dashboard_agree() {
        let Some(txn) = imported().await else { return };
        let viewer = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial]);
        for p in list_projects(&txn, &viewer, ProjectsQuery::default()).await.unwrap().items {
            let board = buy::purchase_board(&txn, p.id).await.unwrap();
            let t = project_totals(&txn, &viewer, p.id).await.unwrap();
            let s = board.summary;
            assert_eq!((s.committed.0, s.paid.0, s.balance.0), (t.committed.cents, t.paid.cents, t.pending.cents), "{}", p.name);
            assert_eq!(s.down.0 + s.full.0 + s.paid_charges.0, s.paid.0, "the parts add up to what was paid");
            assert_eq!(board.purchases.len() as i64, p.purchases);
            if p.source_id.as_deref() == Some("proj_demo_1") {
                assert_eq!((s.committed.0, s.paid.0), (24_700_000, 9_600_000));
            }
        }
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn an_open_review_item_stops_every_write_until_an_approver_settles_it() {
        let Some(txn) = imported().await else { return };
        let Some(actor) = txn.query_one(stmt("SELECT id FROM users LIMIT 1", vec![])).await.unwrap().map(|r| r.try_get::<Uuid>("", "id").unwrap()) else { return txn.rollback().await.unwrap() };
        let (mut editor, mut approver) = (user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::EditFinancial]), user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ApproveFinancial]));
        (editor.0.id, approver.0.id) = (actor, actor);
        let blocked = |m: &str| m.contains("open review item");
        for (source, kind) in [("edge_pur_1", "AmbiguousFullPayment"), ("edge_pur_2", "MissingFlag")] {
            let id = purchase_id(&txn, source).await;
            let row = buy::purchase_row(&txn, id).await.unwrap();
            let input = completed(row.input());
            let v = row.version;
            assert!(matches!(buy::edit_purchase(&txn, &editor, id, &edit_of(v, input.clone())).await, Err(AppError::Conflict(m)) if blocked(&m)), "{source}: edit");
            let one = StageRequest { version: v, stage: Stage::Paid, reason: String::new() };
            assert!(matches!(buy::set_stage(&txn, &editor, id, &one).await, Err(AppError::Conflict(m)) if blocked(&m)), "{source}: stage");
            if source == "edge_pur_2" {
                let many = BulkStageRequest { items: vec![shared::financial::VersionedId { id, version: v }], stage: Stage::Paid };
                assert!(matches!(buy::bulk_stage(&txn, &editor, row.project_id, &many).await, Err(AppError::Conflict(m)) if blocked(&m)), "{source}: bulk stage");
            }
            let item: Uuid = txn
                .query_one(stmt("SELECT id FROM bmp_review_items WHERE kind = $1 AND collection = 'purchases' AND source_key = $2", vec![kind.into(), source.into()]))
                .await
                .unwrap()
                .unwrap()
                .try_get("", "id")
                .unwrap();
            resolve_review(&txn, &approver, item, ResolveRequest { reason: "Owner confirmed".into() }).await.unwrap();
            buy::edit_purchase(&txn, &editor, id, &edit_of(v, input)).await.unwrap();
            let after = buy::purchase_row(&txn, id).await.unwrap();
            assert_eq!(after.full_includes_charges, Some(false), "{source}: the edit states the flag");
            assert!(after.charges.iter().all(|c| c.paid.is_some()), "{source}: and every charge's paid flag");
        }

        // A rounded amount is not an owner question, and a purchase with no stage takes the stated one as forward.
        let id = purchase_id(&txn, "edge_pur_3").await;
        let row = buy::purchase_row(&txn, id).await.unwrap();
        assert_eq!(row.stage, None);
        buy::edit_purchase(&txn, &editor, id, &edit_of(row.version, completed(row.input()))).await.unwrap();
        assert_eq!(buy::purchase_row(&txn, id).await.unwrap().stage, Some(Stage::Quote));
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_re_import_changes_nothing_and_keeps_the_edit_of_an_imported_purchase() {
        let Some(txn) = imported().await else { return };
        let editor = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::EditFinancial]);
        let id = purchase_id(&txn, "pur_demo_1").await;
        let row = buy::purchase_row(&txn, id).await.unwrap();
        buy::edit_purchase(&txn, &editor, id, &edit_of(row.version, PurchaseInput { supplier: "Edited Co".into(), ..row.input() })).await.unwrap();
        let sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(FIXTURE.as_bytes()));
        let opts = financial_import::Options { commit: true, approved_sha256: Some(sha), upload_dir: None, actor: None };
        financial_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts).await.unwrap();
        let after = buy::purchase_row(&txn, id).await.unwrap();
        assert_eq!((after.supplier.as_deref(), after.version, after.origin.as_str()), (Some("Edited Co"), row.version + 1, "import"));
        let n: i64 = txn.query_one(stmt("SELECT count(*) AS n FROM bmp_purchases", vec![])).await.unwrap().unwrap().try_get("", "n").unwrap();
        assert_eq!(n, 7);
        txn.rollback().await.unwrap();
    }
    // ---- incomes, closeout, ledger and the permissions of the Phase 16A routes ----

    #[tokio::test]
    async fn a_re_import_changes_nothing_and_keeps_the_edit_of_an_imported_income() {
        let Some(txn) = imported().await else { return };
        let editor = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::EditFinancial]);
        let id: Uuid = txn.query_one(stmt("SELECT id FROM bmp_incomes WHERE origin = 'import' ORDER BY source_id LIMIT 1", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap();
        let before = inc::income_row(&txn, id).await.unwrap();
        let form = IncomeInput {
            date: before.date.or(chrono::NaiveDate::from_ymd_opt(2026, 1, 1)),
            amount: "123.45".into(),
            source: "Edited Co".into(),
            category: before.category.clone().unwrap_or_default(),
            notes: String::new(),
            duplicate_ok: false,
        };
        inc::edit_income(&txn, &editor, id, &IncomeUpdate { version: before.version, income: form }).await.unwrap();
        async fn count(db: &impl ConnectionTrait) -> i64 {
            db.query_one(stmt("SELECT count(*) AS n FROM bmp_incomes", vec![])).await.unwrap().unwrap().try_get("", "n").unwrap()
        }
        let n = count(&txn).await;
        let sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(FIXTURE.as_bytes()));
        let opts = financial_import::Options { commit: true, approved_sha256: Some(sha), upload_dir: None, actor: None };
        financial_import::import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &opts).await.unwrap();
        let after = inc::income_row(&txn, id).await.unwrap();
        assert_eq!((after.source.as_deref(), after.version, after.origin.as_str(), after.amount.unwrap().cents), (Some("Edited Co"), before.version + 1, "import", 12_345));
        assert_eq!(count(&txn).await, n, "a re-import adds no income");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_ledger_and_the_dashboard_agree_for_the_demo_fixture() {
        let Some(txn) = imported().await else { return };
        let viewer = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial]);
        for p in list_projects(&txn, &viewer, ProjectsQuery::default()).await.unwrap().items {
            let l = close::project_ledger(&txn, p.id).await.unwrap();
            let t = project_totals(&txn, &viewer, p.id).await.unwrap();
            assert_eq!((l.summary.income.0, l.summary.disbursed.0, l.summary.pending.0, l.summary.cash.0), (t.income.cents, t.paid.cents, t.pending.cents, t.cash.cents), "{}", p.name);
            let children: i64 = l.groups.iter().flat_map(|g| g.children.iter()).map(|c| c.amount.0).sum();
            let income: i64 = l.groups.iter().filter(|g| g.kind == shared::financial_ledger::LedgerGroupKind::Income).map(|g| g.amount.0).sum();
            assert_eq!(income - children, t.cash.cents, "{}: the entries add up to the cash", p.name);
            assert_eq!(close::surplus(&txn, p.id).await.unwrap().0, t.cash.cents, "{}: the closeout default is the cash", p.name);
        }
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn closeout_waits_for_the_open_review_items_of_the_project() {
        let Some(txn) = imported().await else { return };
        let approver = user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial, Permission::ApproveFinancial]);
        let edge: Uuid = txn.query_one(stmt("SELECT id FROM bmp_projects WHERE source_id = 'proj_edge_1'", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap();
        let version = write::detail(&txn, edge).await.unwrap().version;
        let ask = CloseoutRequest { version, status: shared::financial::CloseoutStatus::Audited, returned: String::new(), return_date: None, reference: String::new(), auditor: "Ann".into(), notes: String::new() };
        assert!(matches!(close::closeout(&txn, &approver, edge, &ask).await, Err(AppError::Conflict(m)) if m.contains("Settle the open review items first")), "an open AmbiguousFullPayment item blocks it");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn every_new_write_and_read_checks_its_permission_for_every_role() {
        let Some(fx) = crate::services::financial_income::tests::setup().await else { return };
        let actor = fx.editor.0.id;
        let who = crate::services::financial_write::tests::who;
        let all = [Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial];
        // (role, View, Edit, Approve): the owner may hold View only, and a Maytungkulin nothing (D-76).
        let roles = [
            (who(UserRole::OfficeAdmin, &[Permission::ViewFinancial], actor), true, false, false),
            (who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor), true, true, false),
            (who(UserRole::OfficeAdmin, &all, actor), true, true, true),
            (who(UserRole::VipClient, &all, actor), true, false, false),
            (who(UserRole::Maytungkulin, &all, actor), false, false, false),
        ];
        let nil = Uuid::nil();
        let gone = |r: &AppResult<()>| matches!(r, Err(AppError::Forbidden(_)));
        let dir = std::env::temp_dir();
        for (me, view, edit, approve) in &roles {
            let role = me.0.role;
            let t = &fx.txn;
            let form = IncomeInput { date: None, amount: String::new(), source: String::new(), category: String::new(), notes: String::new(), duplicate_ok: false };
            let del = DeleteRequest { reason: "x".into(), version: 1 };
            assert_eq!(gone(&inc::create_income(t, me, nil, &form).await.map(|_| ())), !edit, "{role:?} create income");
            assert_eq!(gone(&inc::edit_income(t, me, nil, &IncomeUpdate { version: 1, income: form.clone() }).await), !edit, "{role:?} edit income");
            assert_eq!(gone(&inc::delete_income(t, me, nil, &del).await), !approve, "{role:?} delete income");
            let file = AttachRequest { data_url: String::new(), duplicate_ok: false };
            assert_eq!(gone(&inc::attach(t, me, &dir, "purchase", nil, &file).await.map(|_| ())), !edit, "{role:?} attach");
            assert_eq!(gone(&inc::attachment_file(t, me, &dir, nil).await.map(|_| ())), !view, "{role:?} read a receipt");
            assert_eq!(gone(&inc::remove_attachment(t, me, nil, &del).await), !approve, "{role:?} remove a receipt");
            let ask = CloseoutRequest { version: 1, status: shared::financial::CloseoutStatus::Audited, returned: String::new(), return_date: None, reference: String::new(), auditor: String::new(), notes: String::new() };
            assert_eq!(gone(&close::closeout(t, me, nil, &ask).await), !approve, "{role:?} closeout");
            assert_eq!(gone(&close::reopen(t, me, nil, &ReopenRequest { version: 1, reason: "x".into() }).await), !approve, "{role:?} reopen");
            assert_eq!(gone(&undo::audit_page(t, me, &AuditQuery::default()).await.map(|_| ())), !view, "{role:?} audit read");
            assert_eq!(gone(&undo::restore(t, me, &RestoreRequest::default()).await.map(|_| ())), !approve, "{role:?} restore");
        }
        fx.txn.rollback().await.unwrap();
    }
}
