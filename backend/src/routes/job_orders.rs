//! Job order print requests (shared::job_orders). Anyone who prints job orders
//! without "Approve job orders" asks first; approvers approve or reject, and
//! print without asking. Every change refreshes staff screens at once.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use sea_orm::ConnectionTrait;
use shared::job_orders::{JobOrderBatch, JobOrderBoard, JobOrderRequest, JobOrderStatus};
use shared::ws::DataScope;
use shared::{Permission, UserRole};
use uuid::Uuid;

use super::maint::{insert, row, rows, st};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/job-orders", get(board))
        .route("/job-orders/requests", post(ask))
        .route("/job-orders/requests/{id}/approve", post(approve))
        .route("/job-orders/requests/{id}/reject", post(reject))
}

const SELECT: &str = "SELECT to_jsonb(x) AS j FROM job_order_requests x";

/// Who reaches a job order print button (the Print tab, the encoder, assignments).
fn prints(u: &CurrentUser) -> bool {
    u.0.role != UserRole::VipClient && (u.0.can(Permission::PrintWorkforce) || u.0.can(Permission::ManageWorkforce))
}

fn approves(u: &CurrentUser) -> bool {
    u.0.role != UserRole::VipClient && u.0.can(Permission::ApproveJobOrders)
}

/// How many people get job orders, and the requests: approvers see everything
/// still waiting and the last 30 days'; anyone else sees their own.
async fn board(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<JobOrderBoard>> {
    let requests = if approves(&user) {
        let sql = format!("{SELECT} WHERE status = 'Pending' OR requested_at > now() - interval '30 days' ORDER BY requested_at DESC LIMIT 300");
        rows(&state.db, &sql, vec![]).await?
    } else if prints(&user) {
        rows(&state.db, &format!("{SELECT} WHERE requested_by = $1 ORDER BY requested_at DESC LIMIT 100"), vec![user.0.id.into()]).await?
    } else {
        return Err(AppError::forbidden("You don't print job orders."));
    };
    let people = crate::services::workforce::people(&state.db).await?;
    let available = people.iter().map(crate::services::workforce::worker_of).filter(|w| !w.archived && w.job_order).count() as i64;
    Ok(Json(JobOrderBoard { available, requests }))
}

/// Asks to print a batch. Asking again for one already waiting or approved returns it.
async fn ask(State(state): State<AppState>, user: CurrentUser, Json(batch): Json<JobOrderBatch>) -> AppResult<Json<JobOrderRequest>> {
    if !prints(&user) {
        return Err(AppError::forbidden("You don't print job orders."));
    }
    let batch = batch.normalized();
    if let Some(p) = batch.problem() {
        return Err(AppError::bad(p));
    }
    let same_day: Vec<JobOrderRequest> = rows(
        &state.db,
        &format!("{SELECT} WHERE requested_by = $1 AND status <> 'Rejected' AND batch ->> 'date' = $2"),
        vec![user.0.id.into(), batch.date.clone().into()],
    )
    .await?;
    if let Some(r) = same_day.into_iter().find(|r| r.batch == batch) {
        return Ok(Json(r));
    }
    let r = JobOrderRequest {
        id: Uuid::new_v4(),
        batch,
        requested_by: user.0.id,
        requested_by_name: user.0.name.clone(),
        requested_at: Utc::now(),
        status: JobOrderStatus::Pending,
        decided_by_name: None,
        decided_at: None,
    };
    insert(&state.db, "job_order_requests", &r).await?;
    state.hub.changed_staff(&[DataScope::JobOrders]).await;
    Ok(Json(r))
}

async fn approve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<JobOrderRequest>> {
    decide(&state, &user, id, JobOrderStatus::Approved).await
}

async fn reject(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<JobOrderRequest>> {
    decide(&state, &user, id, JobOrderStatus::Rejected).await
}

/// Only a waiting request is decided, once.
async fn decide(state: &AppState, user: &CurrentUser, id: Uuid, to: JobOrderStatus) -> AppResult<Json<JobOrderRequest>> {
    if !approves(user) {
        return Err(AppError::forbidden("Only people who approve job orders can do that."));
    }
    let done = state
        .db
        .execute(st(
            "UPDATE job_order_requests SET status = $2, decided_by_name = $3, decided_at = now() WHERE id = $1 AND status = 'Pending'",
            vec![id.into(), format!("{to:?}").into(), user.0.name.clone().into()],
        ))
        .await?;
    let r: JobOrderRequest = row(&state.db, &format!("{SELECT} WHERE id = $1"), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("request"))?;
    if done.rows_affected() == 0 {
        let what = if r.status == JobOrderStatus::Approved { "approved" } else { "rejected" };
        return Err(AppError::Conflict(format!("This request was already {what}.")));
    }
    state.hub.changed_staff(&[DataScope::JobOrders]).await;
    Ok(Json(r))
}
