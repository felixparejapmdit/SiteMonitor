//! Construction / Maintenance workspaces: the remembered workspace and the
//! admin review queue for records whose workspace can't be decided by rule.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use shared::api::{ClassifyRequest, DomainReview, WorkspaceRequest};
use shared::ws::DataScope;
use shared::Permission;

use crate::error::{AppError, AppResult};
use crate::services::domains;
use crate::state::{AppState, CurrentUser};

/// `PUT /api/auth/workspace`: remember the workspace this person switched to.
/// Switching never grants anything: the workspace must already be allowed.
pub async fn remember(State(state): State<AppState>, me: CurrentUser, Json(req): Json<WorkspaceRequest>) -> AppResult<StatusCode> {
    if !me.0.can(req.domain.permission()) {
        return Err(AppError::forbidden(format!("You don't have access to the {} workspace.", req.domain.label())));
    }
    state
        .db
        .execute(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE users SET last_workspace = $2 WHERE id = $1",
            vec![me.0.id.into(), req.domain.as_str().into()],
        ))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/workspaces/reviews` (Office Admin): records waiting for a workspace.
pub async fn reviews(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<Vec<DomainReview>>> {
    me.require(Permission::ManageSettings)?;
    Ok(Json(domains::reviews(&state.db).await?))
}

/// `POST /api/workspaces/classify` (Office Admin): decide a record's workspace.
/// Audited, with a reason; the record's schedule items and notices follow it.
pub async fn classify(State(state): State<AppState>, me: CurrentUser, Json(req): Json<ClassifyRequest>) -> AppResult<StatusCode> {
    me.require(Permission::ManageSettings)?;
    domains::classify(&state.db, &req.table_name, req.record_id, req.domain, &req.reason, me.0.id).await?;
    state.hub.changed(&[DataScope::WorkItems, DataScope::Map, DataScope::Agenda, DataScope::Decisions, DataScope::Notifications]).await;
    Ok(StatusCode::NO_CONTENT)
}
