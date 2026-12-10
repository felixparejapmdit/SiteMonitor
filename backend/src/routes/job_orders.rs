//! Job order print requests (shared::job_orders). Anyone who prints job orders
//! without "Approve job orders" asks first; approvers approve or reject, and
//! print without asking. Every change refreshes staff screens at once.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use sea_orm::{ConnectionTrait, EntityTrait};
use shared::job_orders::{batch_fingerprint, JobOrderBatch, JobOrderBoard, JobOrderRequest, JobOrderStatus};
use shared::ws::DataScope;
use shared::{Permission, User, UserRole, Worker};
use uuid::Uuid;

use super::maint::{insert, row, rows, st};
use crate::entities::prelude::Users;
use crate::error::{AppError, AppResult};
use crate::services::workforce::ListPerson;
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/job-orders", get(board))
        .route("/job-orders/requests", post(ask))
        .route("/job-orders/requests/{id}/approve", post(approve))
        .route("/job-orders/requests/{id}/reject", post(reject))
        .route("/job-orders/print", post(print))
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
    let people = crate::services::workforce::list_people(&state.db).await?;
    let available = people.iter().map(ListPerson::worker).filter(|w| !w.archived && w.job_order).count() as i64;
    Ok(Json(JobOrderBoard { available, requests }))
}

/// Asks to print a batch.
async fn ask(State(state): State<AppState>, user: CurrentUser, Json(batch): Json<JobOrderBatch>) -> AppResult<Json<JobOrderRequest>> {
    if !prints(&user) {
        return Err(AppError::forbidden("You don't print job orders."));
    }
    Ok(Json(file(&state, &user.0, batch).await?))
}

/// Files a print request as `who` (also a worker's own, from the portal).
/// Asking again for one already waiting or approved returns it.
pub(super) async fn file(state: &AppState, who: &User, batch: JobOrderBatch) -> AppResult<JobOrderRequest> {
    let batch = batch.normalized();
    if let Some(p) = batch.problem() {
        return Err(AppError::bad(p));
    }
    let same_day: Vec<JobOrderRequest> = rows(
        &state.db,
        &format!("{SELECT} WHERE requested_by = $1 AND status <> 'Rejected' AND batch ->> 'date' = $2"),
        vec![who.id.into(), batch.date.clone().into()],
    )
    .await?;
    if let Some(r) = same_day.into_iter().find(|r| r.batch == batch) {
        return Ok(r);
    }
    let r = JobOrderRequest {
        id: Uuid::new_v4(),
        batch,
        requested_by: who.id,
        requested_by_name: who.name.clone(),
        requested_at: Utc::now(),
        status: JobOrderStatus::Pending,
        decided_by_name: None,
        decided_at: None,
    };
    insert(&state.db, "job_order_requests", &r).await?;
    state.hub.changed_staff(&[DataScope::JobOrders]).await;
    Ok(r)
}

/// `POST /api/job-orders/print` — asked by the print view just before it prints
/// `batch` (exactly what `batch_for` built). The job orders must still say what
/// they said when the batch was made, and without "Approve job orders" this exact
/// batch must have been approved.
async fn print(State(state): State<AppState>, user: CurrentUser, Json(batch): Json<JobOrderBatch>) -> AppResult<Json<serde_json::Value>> {
    let batch = batch.normalized();
    if let Some(p) = batch.problem() {
        return Err(AppError::bad(p));
    }
    let approver = approves(&user);
    if !approver && !prints(&user) {
        return Err(AppError::forbidden("You don't print job orders."));
    }
    // The people the print view had: the workers list, zone-limited like GET /api/workers.
    let (people, _) = super::workforce::visible_people(&state, &user).await?;
    let workers: Vec<Worker> = people.iter().map(ListPerson::worker).collect();
    let approved: Vec<JobOrderRequest> = if approver {
        vec![]
    } else {
        let sql = format!("{SELECT} WHERE requested_by = $1 AND status = 'Approved' AND batch ->> 'date' = $2");
        rows(&state.db, &sql, vec![user.0.id.into(), batch.date.clone().into()]).await?
    };
    print_check(&batch, &workers, approver, &approved)?;
    tracing::info!(account = %user.0.id, chosen = batch.ids.len(), date = %batch.date, mode = %batch.mode, "job orders printed");
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The batch still matches today's job orders, and a non-approver holds an
/// approval of their own for exactly this batch.
fn print_check(batch: &JobOrderBatch, workers: &[Worker], approver: bool, approved: &[JobOrderRequest]) -> AppResult<()> {
    if batch_fingerprint(workers, &batch.ids) != batch.fingerprint {
        return Err(AppError::Conflict("The job orders changed since this batch was made. Reload and print again.".into()));
    }
    if !approver && !approved.iter().any(|r| r.status == JobOrderStatus::Approved && r.batch == *batch) {
        return Err(AppError::forbidden("These job orders need an approver's OK first. Ask to print them, then print once they're approved."));
    }
    Ok(())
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
    // Someone who asked can't decide their own request, even if they were given the grant since.
    let asked: JobOrderRequest = row(&state.db, &format!("{SELECT} WHERE id = $1"), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("request"))?;
    if asked.requested_by == user.0.id {
        return Err(AppError::forbidden("Someone other than the person who asked decides a job order request."));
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
    // A worker who asked from their own portal hears the answer there.
    if let Some(m) = Users::find_by_id(r.requested_by).one(&state.db).await?.and_then(crate::convert::user).filter(|u| u.role == UserRole::Maytungkulin) {
        let (title, body) = if to == JobOrderStatus::Approved {
            ("Your job order was approved", format!("The office approved your job order for {}.", r.batch.date))
        } else {
            ("Your job order request was not approved", format!("Ask the office about your job order for {}.", r.batch.date))
        };
        crate::services::personal_notice(&state.db, &m, title.into(), body).await?;
        state.hub.changed_for(m.id, &[DataScope::Notifications, DataScope::JobOrders]).await;
    }
    Ok(Json(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::workforce::{worker_of, Person};
    use serde_json::json;

    #[test]
    fn a_batch_prints_only_as_made_and_as_approved() {
        let person = |n: u128, task: &str, archived: bool| worker_of(&Person { id: Uuid::from_u128(n), updated_at: Utc::now(), p: json!({ "name": format!("Worker {n}"), "specificTask": task, "archived": archived }) });
        let workers = vec![person(1, "Lay blocks", false), person(2, "Paint gate", false), person(3, "", true)];
        let made = |ids: Vec<Uuid>, on: &[Worker]| JobOrderBatch { fingerprint: batch_fingerprint(on, &ids), ids, date: "2026-12-07".into(), mode: "all".into(), sig: String::new() }.normalized();
        let everyone = made(vec![], &workers);
        let request = |batch: &JobOrderBatch, status| JobOrderRequest {
            id: Uuid::new_v4(), batch: batch.clone(), requested_by: Uuid::nil(), requested_by_name: String::new(), requested_at: Utc::now(), status, decided_by_name: None, decided_at: None,
        };
        // An approver prints any batch that still says what it said.
        assert!(print_check(&everyone, &workers, true, &[]).is_ok());
        // A changed task makes it a different batch, for everyone.
        let moved = vec![person(1, "Sweep", false), workers[1].clone(), workers[2].clone()];
        assert!(matches!(print_check(&everyone, &moved, true, &[]), Err(AppError::Conflict(_))));
        // Without approving: only this exact batch, once approved.
        assert!(matches!(print_check(&everyone, &workers, false, &[]), Err(AppError::Forbidden(_))));
        assert!(matches!(print_check(&everyone, &workers, false, &[request(&everyone, JobOrderStatus::Pending)]), Err(AppError::Forbidden(_))));
        let other_day = JobOrderBatch { date: "2026-12-08".into(), ..everyone.clone() };
        assert!(matches!(print_check(&everyone, &workers, false, &[request(&other_day, JobOrderStatus::Approved)]), Err(AppError::Forbidden(_))));
        assert!(print_check(&everyone, &workers, false, &[request(&everyone, JobOrderStatus::Approved)]).is_ok());
        assert!(matches!(print_check(&everyone, &moved, false, &[request(&everyone, JobOrderStatus::Approved)]), Err(AppError::Conflict(_))));
        // Chosen people count even when archived (the print view's choice), the others not at all.
        let chosen = made(vec![Uuid::from_u128(3), Uuid::from_u128(1)], &workers);
        assert!(print_check(&chosen, &workers, true, &[]).is_ok());
        let unchosen_moved = vec![workers[0].clone(), person(2, "Sweep", false), workers[2].clone()];
        assert!(print_check(&chosen, &unchosen_moved, true, &[]).is_ok());
    }
}
