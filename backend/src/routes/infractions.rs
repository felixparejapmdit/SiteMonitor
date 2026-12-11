//! `/api/infractions/*`: infraction & disciplinary management (IDM, Phase 22).
//!
//! Every handler is thin: the service function checks its own permission first (default deny), a write runs in
//! one transaction with its audit row, and only after the commit are the other devices told (a refresh signal, never content).
//! Reads that leave an audit row (opening an original, reading a transcription, printing) run in a transaction too.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sea_orm::TransactionTrait;
use serde::Deserialize;
use shared::infractions::*;
use shared::ws::DataScope;
use uuid::Uuid;

use crate::error::AppResult;
use crate::services::infractions as svc;
use crate::services::infractions::ReasonInput;
use crate::services::infractions_evidence as evidence;
use crate::services::infractions_history as history;
use crate::state::{AppState, CurrentUser};

/// Runs `body` in a transaction, commits, then tells the other devices which data changed.
macro_rules! changed {
    ($state:expr, $scopes:expr, |$t:ident| $body:expr) => {{
        let $t = $state.db.begin().await?;
        let out = $body;
        $t.commit().await?;
        $state.hub.changed($scopes).await;
        out
    }};
}

/// Runs `body` in a transaction that only leaves an audit row (nobody else needs telling).
macro_rules! logged {
    ($state:expr, |$t:ident| $body:expr) => {{
        let $t = $state.db.begin().await?;
        let out = $body;
        $t.commit().await?;
        out
    }};
}

const DATA: &[DataScope] = &[DataScope::Infractions];
/// Findings, moves and role changes can raise a repeat-threshold notice.
const DATA_AND_NOTICES: &[DataScope] = &[DataScope::Infractions, DataScope::Notifications];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/infractions/catalogs", get(catalogs))
        .route("/infractions/categories", post(create_category))
        .route("/infractions/categories/{id}", put(edit_category))
        .route("/infractions/action-types", post(create_action_type))
        .route("/infractions/action-types/{id}", put(edit_action_type))
        .route("/infractions/thresholds", post(create_threshold))
        .route("/infractions/thresholds/{id}", put(edit_threshold))
        .route("/infractions/people", get(people))
        .route("/infractions/cases", get(cases).post(create_case))
        .route("/infractions/cases/{id}", get(case).put(edit_case))
        .route("/infractions/cases/{id}/transition", post(transition))
        .route("/infractions/cases/{id}/archive", post(archive))
        .route("/infractions/cases/{id}/people", post(tag))
        .route("/infractions/case-people/{id}", put(change_role))
        .route("/infractions/case-people/{id}/remove", post(remove_person))
        .route("/infractions/case-people/{id}/finding", post(finding))
        .route("/infractions/case-people/{id}/actions", post(propose))
        .route("/infractions/actions/{id}/step", post(step))
        .route("/infractions/cases/{id}/audit", get(audit_trail))
        .route("/infractions/cases/{id}/statements", post(create_statement))
        .route("/infractions/cases/{id}/attachments", post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 64 * 1024)))
        .route("/infractions/attachments/{id}", get(original))
        .route("/infractions/attachments/{id}/remove", post(remove_original))
        .route("/infractions/statements/{id}/transcription", get(transcription).post(save_revision))
        .route("/infractions/statements/{id}/revisions/{rev}", get(revision))
        .route("/infractions/statements/{id}/verify", post(verify))
        .route("/infractions/workers/{id}/history", get(person_history))
        .route("/infractions/repeat", get(repeat))
        .route("/infractions/repeat/{worker_id}", get(drill))
        .route("/infractions/print/cases/{id}", get(print_case))
        .route("/infractions/print/workers/{id}", get(print_person))
        .route("/infractions/print/statements/{id}", get(print_statement))
}

// ---- catalogs ----

/// `GET /api/infractions/catalogs` (View or ManageInfractionSettings)
async fn catalogs(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<Catalogs>> {
    Ok(Json(svc::catalogs(&state.db, &me).await?))
}

/// `POST /api/infractions/categories` (ManageInfractionSettings)
async fn create_category(State(state): State<AppState>, me: CurrentUser, Json(i): Json<CategoryInput>) -> AppResult<Json<Category>> {
    Ok(Json(changed!(state, DATA, |t| svc::save_category(&t, &me, None, &i).await?)))
}

/// `PUT /api/infractions/categories/{id}`
async fn edit_category(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<CategoryInput>) -> AppResult<Json<Category>> {
    Ok(Json(changed!(state, DATA, |t| svc::save_category(&t, &me, Some(id), &i).await?)))
}

/// `POST /api/infractions/action-types`
async fn create_action_type(State(state): State<AppState>, me: CurrentUser, Json(i): Json<ActionTypeInput>) -> AppResult<Json<ActionType>> {
    Ok(Json(changed!(state, DATA, |t| svc::save_action_type(&t, &me, None, &i).await?)))
}

/// `PUT /api/infractions/action-types/{id}`
async fn edit_action_type(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ActionTypeInput>) -> AppResult<Json<ActionType>> {
    Ok(Json(changed!(state, DATA, |t| svc::save_action_type(&t, &me, Some(id), &i).await?)))
}

/// `POST /api/infractions/thresholds`
async fn create_threshold(State(state): State<AppState>, me: CurrentUser, Json(i): Json<ThresholdInput>) -> AppResult<Json<Threshold>> {
    Ok(Json(changed!(state, DATA, |t| svc::save_threshold(&t, &me, None, &i).await?)))
}

/// `PUT /api/infractions/thresholds/{id}`
async fn edit_threshold(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ThresholdInput>) -> AppResult<Json<Threshold>> {
    Ok(Json(changed!(state, DATA, |t| svc::save_threshold(&t, &me, Some(id), &i).await?)))
}

// ---- cases ----

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
}

/// `GET /api/infractions/people?q=` (Record)
async fn people(State(state): State<AppState>, me: CurrentUser, Query(q): Query<SearchQuery>) -> AppResult<Json<Vec<WorkerHit>>> {
    Ok(Json(svc::search_people(&state.db, &me, &q.q).await?))
}

/// `GET /api/infractions/cases` (View)
async fn cases(State(state): State<AppState>, me: CurrentUser, Query(q): Query<CaseQuery>) -> AppResult<Json<CasePage>> {
    Ok(Json(svc::list_cases(&state.db, &me, &q).await?))
}

/// `POST /api/infractions/cases` (Record)
async fn create_case(State(state): State<AppState>, me: CurrentUser, Json(i): Json<CaseInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA, |t| svc::create_case(&t, &me, &i).await?)))
}

/// `GET /api/infractions/cases/{id}` (View)
async fn case(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(svc::get_case(&state.db, &me, id).await?))
}

/// `PUT /api/infractions/cases/{id}` (Record)
async fn edit_case(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(u): Json<CaseUpdate>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA_AND_NOTICES, |t| svc::update_case(&t, &me, id, &u).await?)))
}

/// `POST /api/infractions/cases/{id}/transition` (Record; DecideFindings to dismiss or reopen)
async fn transition(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<TransitionInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA_AND_NOTICES, |t| svc::transition(&t, &me, id, &i).await?)))
}

/// `POST /api/infractions/cases/{id}/archive` (Record)
async fn archive(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ArchiveInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA, |t| svc::archive(&t, &me, id, &i).await?)))
}

/// `POST /api/infractions/cases/{id}/people` (Record)
async fn tag(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<TagInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA, |t| svc::tag_person(&t, &me, id, &i).await?)))
}

/// `PUT /api/infractions/case-people/{id}` (Record)
async fn change_role(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<RoleChange>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA_AND_NOTICES, |t| svc::change_role(&t, &me, id, &i).await?)))
}

/// `POST /api/infractions/case-people/{id}/remove` (Record)
async fn remove_person(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ReasonInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA, |t| svc::remove_person(&t, &me, id, &i).await?)))
}

/// `POST /api/infractions/case-people/{id}/finding` (DecideFindings)
async fn finding(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<FindingInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA_AND_NOTICES, |t| svc::decide_finding(&t, &me, id, &i).await?)))
}

/// `POST /api/infractions/case-people/{id}/actions` (Record)
async fn propose(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ActionInput>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA, |t| svc::propose_action(&t, &me, id, &i).await?)))
}

/// `POST /api/infractions/actions/{id}/step` (ApproveDiscipline to approve or reject; Record otherwise)
async fn step(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ActionStep>) -> AppResult<Json<CaseDetail>> {
    Ok(Json(changed!(state, DATA, |t| svc::step_action(&t, &me, id, &i).await?)))
}

/// `GET /api/infractions/cases/{id}/audit` (View)
async fn audit_trail(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<AuditRow>>> {
    Ok(Json(svc::audit_trail(&state.db, &me, id).await?))
}

// ---- statements, originals and transcriptions ----

/// `POST /api/infractions/cases/{id}/statements` (Record + evidence)
async fn create_statement(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<StatementInput>) -> AppResult<Json<StatementRow>> {
    Ok(Json(changed!(state, DATA, |t| evidence::create_statement(&t, &me, id, &i).await?)))
}

#[derive(Deserialize)]
struct UploadQuery {
    #[serde(default)]
    file_name: String,
    statement_id: Option<Uuid>,
}

/// `POST /api/infractions/cases/{id}/attachments?file_name=&statement_id=` (Record + evidence): the raw bytes of a PDF or picture.
async fn upload(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Query(q): Query<UploadQuery>, body: Bytes) -> AppResult<Json<AttachmentRow>> {
    Ok(Json(changed!(state, DATA, |t| evidence::upload(&t, &me, &state.upload_dir, id, &q.file_name, q.statement_id, &body).await?)))
}

/// `GET /api/infractions/attachments/{id}` (View + evidence): the original, as stored, never sniffed or cached.
async fn original(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Response> {
    let (bytes, mime, name) = logged!(state, |t| evidence::open_original(&t, &me, &state.upload_dir, id).await?);
    let headers = [
        (header::CONTENT_TYPE, mime),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CACHE_CONTROL, "private, no-store".to_string()),
        (header::CONTENT_DISPOSITION, format!("inline; filename=\"{name}\"")),
    ];
    Ok((StatusCode::OK, headers, bytes).into_response())
}

/// `POST /api/infractions/attachments/{id}/remove` (Record)
async fn remove_original(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<ReasonInput>) -> AppResult<StatusCode> {
    changed!(state, DATA, |t| evidence::remove_original(&t, &me, id, &i).await?);
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/infractions/statements/{id}/transcription` (evidence)
async fn transcription(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Transcription>> {
    Ok(Json(logged!(state, |t| evidence::read_transcription(&t, &me, id).await?)))
}

/// `POST /api/infractions/statements/{id}/transcription` (Transcribe + evidence)
async fn save_revision(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<RevisionInput>) -> AppResult<Json<Transcription>> {
    Ok(Json(changed!(state, DATA, |t| evidence::save_revision(&t, &me, id, &i).await?)))
}

/// `GET /api/infractions/statements/{id}/revisions/{rev}` (evidence)
async fn revision(State(state): State<AppState>, me: CurrentUser, Path((id, rev)): Path<(Uuid, i32)>) -> AppResult<Json<Revision>> {
    Ok(Json(logged!(state, |t| evidence::read_revision(&t, &me, id, rev).await?)))
}

/// `POST /api/infractions/statements/{id}/verify` (Verify + evidence)
async fn verify(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Json(i): Json<VerifyInput>) -> AppResult<Json<Transcription>> {
    Ok(Json(changed!(state, DATA, |t| evidence::verify(&t, &me, id, &i).await?)))
}

// ---- history, repeat monitoring and printing ----

#[derive(Deserialize)]
struct PageQuery {
    page: Option<u64>,
}

/// `GET /api/infractions/workers/{id}/history?page=` (View)
async fn person_history(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>, Query(q): Query<PageQuery>) -> AppResult<Json<PersonHistory>> {
    Ok(Json(history::person_history(&state.db, &me, id, q.page).await?))
}

#[derive(Deserialize)]
struct RepeatQuery {
    window: Option<i64>,
    page: Option<u64>,
}

/// `GET /api/infractions/repeat?window=&page=` (ViewRepeatInfractions); the window defaults to 365 days.
async fn repeat(State(state): State<AppState>, me: CurrentUser, Query(q): Query<RepeatQuery>) -> AppResult<Json<RepeatPage>> {
    Ok(Json(history::repeat_page(&state.db, &me, q.window.unwrap_or(365), q.page).await?))
}

/// `GET /api/infractions/repeat/{worker_id}?window=` (ViewRepeatInfractions)
async fn drill(State(state): State<AppState>, me: CurrentUser, Path(worker): Path<Uuid>, Query(q): Query<RepeatQuery>) -> AppResult<Json<RepeatDrill>> {
    Ok(Json(history::repeat_drill(&state.db, &me, worker, q.window.unwrap_or(365)).await?))
}

/// `GET /api/infractions/print/cases/{id}` (Print + View)
async fn print_case(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<CasePrint>> {
    Ok(Json(logged!(state, |t| history::print_case(&t, &me, id).await?)))
}

/// `GET /api/infractions/print/workers/{id}` (Print + View)
async fn print_person(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<PersonPrint>> {
    Ok(Json(logged!(state, |t| history::print_person(&t, &me, id).await?)))
}

/// `GET /api/infractions/print/statements/{id}` (Print + evidence)
async fn print_statement(State(state): State<AppState>, me: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<StatementPrint>> {
    Ok(Json(logged!(state, |t| history::print_statement(&t, &me, id).await?)))
}

#[cfg(test)]
mod tests {
    /// Axum panics when two routes conflict or a path is malformed, so building the router is the test.
    #[test]
    fn the_routes_build_without_conflicting_paths() {
        let _ = super::routes();
    }
}
