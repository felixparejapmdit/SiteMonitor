//! Workspace entry and the remembered workspace; the operational review queue
//! stays limited to Construction and Maintenance.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use shared::api::{ClassifyRequest, DomainReview, FinancialWorkspace, WorkspaceRequest};
use shared::ws::DataScope;
use shared::{Domain, Permission};

use crate::error::{AppError, AppResult};
use crate::services::domains;
use crate::state::{AppState, CurrentUser};

/// `GET /api/financial`: authorize entry without exposing operational or
/// invented financial records. Financial modules add their own scoped routes.
pub async fn financial(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<FinancialWorkspace>> {
    let on = crate::services::load_settings(&state.db).await.map(|s| s.workspaces_enabled).unwrap_or(false);
    financial_entry(on, &me).map(Json)
}

/// Financial entry needs the Workspaces switch on, as Maintenance does (D-45),
/// and an explicit grant (D-44).
fn financial_entry(workspaces_on: bool, me: &CurrentUser) -> AppResult<FinancialWorkspace> {
    if !workspaces_on {
        return Err(AppError::forbidden("The Workspaces module is switched off (Access > Modules)."));
    }
    me.require(Permission::AccessFinancial)?;
    Ok(FinancialWorkspace { domain: Domain::Financial })
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{AccessOverrides, User, UserRole};

    #[test]
    fn financial_entry_needs_an_explicit_grant_for_every_role() {
        for role in UserRole::ALL {
            let mut u: User = serde_json::from_value(serde_json::json!({
                "id": uuid::Uuid::nil(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": []
            })).unwrap();
            u.permissions = AccessOverrides::default().effective(role);
            assert!(matches!(financial_entry(true, &CurrentUser(u.clone())), Err(AppError::Forbidden(_))), "{role:?} starts without Financial");
            u.permissions = AccessOverrides { granted: vec![Permission::AccessFinancial], revoked: vec![] }.effective(role);
            let reply = financial_entry(true, &CurrentUser(u.clone()));
            if role == UserRole::Maytungkulin {
                assert!(matches!(reply, Err(AppError::Forbidden(_))), "Maytungkulin cannot be granted entry");
            } else {
                assert_eq!(reply.unwrap().domain, Domain::Financial);
            }
            assert!(matches!(financial_entry(false, &CurrentUser(u)), Err(AppError::Forbidden(_))), "{role:?}: closed while the Workspaces switch is off (D-45)");
        }
    }
}
