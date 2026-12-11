//! The Maytungkulin's own portal (Phase 06) and the office's review of the
//! profile changes they ask for.
//!
//! Whose records: always the signed-in account's worker link (`users.worker_id`,
//! set by an admin), never an ID from the request. `auth::guard` keeps a
//! Maytungkulin to these routes, their account and their notices.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, EntityTrait, TransactionTrait};
use serde_json::{json, Value};
use shared::job_orders::{workers_fingerprint, JobOrderBatch, JobOrderRequest};
use shared::portal::*;
use shared::ws::DataScope;
use shared::{NotificationKind, Permission, User, UserRole};
use uuid::Uuid;

use super::maint::{count, rows, st};
use super::workforce::PATCH_LOCK;
use crate::entities::prelude::Users;
use crate::error::{AppError, AppResult};
use crate::services::workforce::{self as wf, Person};
use crate::services::{vault, NewNotice};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/portal", get(portal))
        .route("/portal/job-orders/requests", post(ask_job_order))
        .route("/portal/profile-requests", post(ask_profile_change))
        .route("/profile-requests", get(office_list))
        .route("/profile-requests/{id}/approve", post(approve))
        .route("/profile-requests/{id}/reject", post(reject))
}

/// A profile value as text (Service 5 stores some numbers as numbers).
fn text(p: &Value, k: &str) -> String {
    match p.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Only a Maytungkulin has a portal; to anyone else it doesn't exist.
fn portal_user(user: &CurrentUser) -> AppResult<()> {
    if user.0.role == UserRole::Maytungkulin {
        Ok(())
    } else {
        Err(AppError::not_found("page"))
    }
}

/// The signed-in person's own worker record, if the link points at one.
async fn own_record(state: &AppState, user: &CurrentUser) -> AppResult<Option<Person>> {
    match user.0.worker_id {
        Some(id) => wf::person(&state.db, id).await,
        None => Ok(None),
    }
}

async fn linked(state: &AppState, user: &CurrentUser) -> AppResult<Person> {
    own_record(state, user).await?.ok_or_else(|| AppError::bad("Your account isn't linked to your worker record yet. Ask the office to link it."))
}

/// `GET /api/portal` — my job orders, my profile and my requests.
async fn portal(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Portal>> {
    portal_user(&user)?;
    let Some(x) = own_record(&state, &user).await? else { return Ok(Json(Portal::default())) };
    let w = wf::worker_of(&x);
    let worker = MyWorker {
        id: w.id,
        a_number: w.a_number.clone(),
        name: w.name.clone(),
        trade: w.trade.clone(),
        department: w.department.clone(),
        project_group: w.project_group.clone(),
        status: w.status.label().into(),
        details: REQUESTABLE.iter().map(|(k, _)| (k.to_string(), text(&x.p, k))).collect(),
    };
    let today = MyDay { status: w.status.label().into(), area: w.area.clone(), project: w.project.clone(), task: w.task.clone(), reason: text(&x.p, "absentReason") };
    let tomorrow = MyDay { status: w.tomorrow_status.clone(), area: w.tomorrow_area.clone(), project: w.tomorrow_project.clone(), task: w.tomorrow.clone(), reason: w.tomorrow_reason.clone() };
    // Asked by this account about the worker it is linked to now: after a relink, the previous worker's requests stay out.
    let mine = vec![user.0.id.into(), x.id.into()];
    let job_order_requests: Vec<JobOrderRequest> =
        rows(&state.db, &format!("SELECT to_jsonb(x) AS j FROM job_order_requests x WHERE {MY_JOB_ORDERS} ORDER BY requested_at DESC LIMIT 20"), mine.clone()).await?;
    let profile_requests = requests(&state.db, "requested_by = $1 AND worker_id = $2", mine, 20).await?;
    Ok(Json(Portal { worker: Some(worker), today, tomorrow, issues_job_orders: w.job_order, job_order_requests, profile_requests }))
}

/// A portal account's job order requests about one worker (`$1` the account, `$2` the worker).
const MY_JOB_ORDERS: &str = "requested_by = $1 AND batch -> 'ids' ? $2::text";

/// The most job order requests one worker may have waiting for the office.
const MAX_WAITING: i64 = 3;

/// Portal job order requests are counted, then filed, one at a time.
static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// `POST /api/portal/job-orders/requests` — ask the office to print my job order for a day.
async fn ask_job_order(State(state): State<AppState>, user: CurrentUser, Json(req): Json<AskMyJobOrder>) -> AppResult<Json<JobOrderRequest>> {
    portal_user(&user)?;
    if let Some(p) = req.problem(estate_today(Utc::now())) {
        return Err(AppError::bad(p));
    }
    let w = wf::worker_of(&linked(&state, &user).await?);
    if !w.job_order {
        return Err(AppError::bad("The office doesn't issue you job orders. Ask them if you need one."));
    }
    // The lowest-trust role can't flood the approvers' list.
    let _turn = ASKING.lock().await;
    let waiting = count(&state.db, &format!("SELECT count(*) AS n FROM job_order_requests WHERE {MY_JOB_ORDERS} AND status = 'Pending'"), vec![user.0.id.into(), w.id.into()]).await?;
    if waiting >= MAX_WAITING {
        return Err(AppError::Conflict(format!("You already have {waiting} job order requests waiting for the office. You can ask for another once they answer.")));
    }
    // Exactly what the office's print view shows for this one person.
    let batch = JobOrderBatch { ids: vec![w.id], date: req.date, mode: "all".into(), sig: String::new(), fingerprint: workers_fingerprint([&w]) };
    let r = super::job_orders::file(&state, &user.0, batch).await?;
    state.hub.changed_for(user.0.id, &[DataScope::JobOrders]).await;
    Ok(Json(r))
}

/// `POST /api/portal/profile-requests` — ask the office to change some of my details.
async fn ask_profile_change(State(state): State<AppState>, user: CurrentUser, Json(req): Json<AskProfileChange>) -> AppResult<Json<ProfileRequest>> {
    portal_user(&user)?;
    if let Some(p) = req.problem() {
        return Err(AppError::bad(p));
    }
    // Read the record the same way approvals change it: one at a time.
    let _turn = PATCH_LOCK.lock().await;
    let x = linked(&state, &user).await?;
    if req.changes.iter().any(|c| text(&x.p, &c.field) != c.old.trim()) {
        return Err(AppError::Conflict("Your details changed since you opened this page. Please check them and ask again.".into()));
    }
    let changes: Vec<FieldChange> =
        req.changes.iter().map(|c| FieldChange { field: c.field.clone(), old: text(&x.p, &c.field), new: c.new.trim().to_string() }).collect();
    let r = ProfileRequest {
        id: Uuid::new_v4(),
        worker_id: x.id,
        worker_name: wf::worker_of(&x).name,
        requested_by_name: user.0.name.clone(),
        requested_at: Utc::now(),
        changes,
        reason: req.reason.trim().to_string(),
        status: ProfileRequestStatus::Pending,
        reviewer_name: None,
        decided_at: None,
        decision_note: String::new(),
    };
    let sealed = vault::seal(&json!({ "worker_name": r.worker_name, "changes": r.changes, "reason": r.reason }))?;
    // The request, its log line and the office's notice are saved together or not at all.
    let txn = state.db.begin().await?;
    let saved = txn
        .execute(st(
            "INSERT INTO profile_change_requests (id, worker_id, requested_by, requested_by_name, requested_at, data, fields)
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
            vec![r.id.into(), r.worker_id.into(), user.0.id.into(), r.requested_by_name.clone().into(), r.requested_at.into(), sealed.into(), field_names(&r.changes).into()],
        ))
        .await?;
    if saved.rows_affected() == 0 {
        return Err(AppError::Conflict("You already have a change waiting for the office. You can ask again once they decide.".into()));
    }
    // Field names only: the values stay sealed.
    crate::auth::audit(&txn, user.0.id, user.0.id, &format!("Asked the office to change: {}", labels(&r.changes))).await?;
    crate::services::create_notice(
        &txn,
        NewNotice {
            audience: UserRole::OfficeAdmin,
            kind: NotificationKind::General,
            work_item_id: None,
            title: "A profile change to review".into(),
            body: format!("{} asked to change: {}. Review it in Workforce records, Profile Requests.", user.0.name, labels(&r.changes)),
            lines: vec![],
            visible_from: Utc::now(),
            dedupe_key: None,
        },
    )
    .await?;
    txn.commit().await?;
    state.hub.changed_staff(&[DataScope::Workforce, DataScope::Notifications]).await;
    Ok(Json(r))
}

fn field_names(changes: &[FieldChange]) -> String {
    changes.iter().map(|c| c.field.as_str()).collect::<Vec<_>>().join(",")
}

fn labels(changes: &[FieldChange]) -> String {
    changes.iter().map(|c| requestable_label(&c.field).unwrap_or("a detail")).collect::<Vec<_>>().join(", ")
}

/// Requests matching `filter` (our own SQL, with `values` bound), waiting ones first, values unsealed.
async fn requests(db: &impl ConnectionTrait, filter: &str, values: Vec<sea_orm::Value>, limit: i64) -> AppResult<Vec<ProfileRequest>> {
    let sql = format!(
        "SELECT id, worker_id, requested_by_name, requested_at, data, status, reviewer_name, decided_at, decision_note
         FROM profile_change_requests WHERE {filter} ORDER BY (status = 'Pending') DESC, requested_at DESC LIMIT {limit}"
    );
    let mut out = vec![];
    for r in db.query_all(st(&sql, values)).await? {
        let data = vault::open(r.try_get::<Value>("", "data")?)?;
        let status: String = r.try_get("", "status")?;
        out.push(ProfileRequest {
            id: r.try_get("", "id")?,
            worker_id: r.try_get("", "worker_id")?,
            worker_name: data["worker_name"].as_str().unwrap_or_default().to_string(),
            requested_by_name: r.try_get("", "requested_by_name")?,
            requested_at: r.try_get::<DateTime<Utc>>("", "requested_at")?,
            changes: serde_json::from_value(data["changes"].clone()).unwrap_or_default(),
            reason: data["reason"].as_str().unwrap_or_default().to_string(),
            status: serde_json::from_value(Value::String(status)).map_err(super::maint::internal)?,
            reviewer_name: r.try_get("", "reviewer_name")?,
            decided_at: r.try_get("", "decided_at")?,
            decision_note: r.try_get("", "decision_note")?,
        });
    }
    Ok(out)
}

/// `GET /api/profile-requests` — every request, for the people who keep worker records.
async fn office_list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<ProfileRequest>>> {
    user.require(Permission::ManageWorkforce)?;
    Ok(Json(requests(&state.db, "true", vec![], 200).await?))
}

async fn approve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(d): Json<ProfileDecision>) -> AppResult<Json<ProfileRequest>> {
    decide(&state, &user, id, ProfileRequestStatus::Approved, d.note).await
}

async fn reject(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(d): Json<ProfileDecision>) -> AppResult<Json<ProfileRequest>> {
    decide(&state, &user, id, ProfileRequestStatus::Rejected, d.note).await
}

/// Decides a waiting request once, in one transaction; the worker hears only after it is saved.
async fn decide(state: &AppState, user: &CurrentUser, id: Uuid, to: ProfileRequestStatus, note: String) -> AppResult<Json<ProfileRequest>> {
    user.require(Permission::ManageWorkforce)?;
    let note = note.trim().chars().take(500).collect::<String>();
    let turn = PATCH_LOCK.lock().await;
    let txn = state.db.begin().await?;
    let (requester, what, decided) = record(&txn, &user.0, id, to, &note).await?;
    txn.commit().await?;
    drop(turn);
    if let Some(m) = match requester {
        Some(r) => Users::find_by_id(r).one(&state.db).await?.and_then(crate::convert::user),
        None => None,
    } {
        tell(state, &m, to, &what, &note).await?;
    }
    state.hub.changed_staff(&[DataScope::Workforce]).await;
    Ok(Json(decided))
}

/// The decision's writes, all on `txn`: the worker's new details (when approved),
/// the request's status and the access-log line. Approving checks that every
/// detail still says what the worker saw, so an office change made meanwhile is
/// never reverted. Returns who asked, what (labels only) and the decided request.
async fn record(txn: &impl ConnectionTrait, by: &User, id: Uuid, to: ProfileRequestStatus, note: &str) -> AppResult<(Option<Uuid>, String, ProfileRequest)> {
    let row = txn
        .query_one(st("SELECT requested_by, worker_id, data, status FROM profile_change_requests WHERE id = $1", vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("request"))?;
    let status: String = row.try_get("", "status")?;
    if status != "Pending" {
        return Err(AppError::Conflict("This request was already decided.".into()));
    }
    let requester: Option<Uuid> = row.try_get("", "requested_by")?;
    let worker: Uuid = row.try_get("", "worker_id")?;
    // No one decides their own request, or one about their own record.
    if requester == Some(by.id) || by.worker_id == Some(worker) {
        return Err(AppError::forbidden("Someone else in the office has to decide this request."));
    }
    let data = vault::open(row.try_get::<Value>("", "data")?)?;
    let changes: Vec<FieldChange> = serde_json::from_value(data["changes"].clone()).unwrap_or_default();
    if to == ProfileRequestStatus::Approved {
        let mut x = wf::person(txn, worker).await?.ok_or_else(|| AppError::not_found("worker"))?;
        if changes.iter().any(|c| requestable_label(&c.field).is_none() || text(&x.p, &c.field) != c.old) {
            return Err(AppError::Conflict("The worker's details changed since they asked. Reject this request and ask them to send it again.".into()));
        }
        // Only REQUESTABLE details (no assignment or zone keys, see the tests), so
        // `patch_locked`'s assignment and deployment checks would have nothing to check.
        if let Some(p) = x.p.as_object_mut() {
            for c in &changes {
                p.insert(c.field.clone(), Value::String(c.new.clone()));
            }
        }
        wf::save_person(txn, worker, &x.p).await?;
    }
    let done = txn
        .execute(st(
            "UPDATE profile_change_requests SET status = $2, reviewed_by = $3, reviewer_name = $4, decided_at = now(), decision_note = $5 WHERE id = $1 AND status = 'Pending'",
            vec![id.into(), format!("{to:?}").into(), by.id.into(), by.name.clone().into(), note.into()],
        ))
        .await?;
    if done.rows_affected() != 1 {
        return Err(AppError::Conflict("This request was already decided.".into()));
    }
    let what = labels(&changes);
    let verb = if to == ProfileRequestStatus::Approved { "Approved" } else { "Did not approve" };
    crate::auth::audit(txn, by.id, requester.unwrap_or(by.id), &format!("{verb} a profile change: {what}")).await?;
    let decided = requests(txn, "id = $1", vec![id.into()], 1).await?.pop().ok_or_else(|| AppError::not_found("request"))?;
    Ok((requester, what, decided))
}

async fn tell(state: &AppState, to: &User, status: ProfileRequestStatus, what: &str, note: &str) -> AppResult<()> {
    let title = if status == ProfileRequestStatus::Approved { "Your profile change was approved" } else { "Your profile change was not approved" };
    let mut body = format!("{what}.");
    if !note.is_empty() {
        body.push_str(&format!(" The office says: {note}"));
    }
    crate::services::personal_notice(&state.db, to, title.into(), body).await?;
    state.hub.changed_for(to.id, &[DataScope::Notifications, DataScope::Workforce]).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_can_never_ask_for_an_assignment_or_zone_detail() {
        // `record` saves approved details without `patch_locked`'s checks, which look only at these keys.
        for key in ["area", "workAreaId", "tomorrowAssignment", "assignment", "specificTask", "project", "projectGroup", "department", "deployableToJobsites", "assignedZoneId"] {
            assert!(requestable_label(key).is_none(), "{key}");
        }
    }

    fn reviewer(id: Uuid) -> User {
        serde_json::from_value(json!({ "id": id, "name": "Test Reviewer", "role": "OfficeAdmin", "phone": "", "username": "test.reviewer", "assigned_area_ids": [] })).unwrap()
    }

    async fn phone_of(db: &impl ConnectionTrait, worker: Uuid) -> String {
        text(&wf::person(db, worker).await.unwrap().unwrap().p, "phone")
    }

    async fn status_of(db: &impl ConnectionTrait, id: Uuid) -> ProfileRequestStatus {
        requests(db, "id = $1", vec![id.into()], 1).await.unwrap()[0].status
    }

    #[tokio::test]
    async fn a_decision_saves_the_worker_the_request_and_the_log_together_or_nothing() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (office, worker, id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        txn.execute(st("INSERT INTO users (id, name, role, phone, username) VALUES ($1, 'Test Reviewer', 'OfficeAdmin', '', $2)", vec![office.into(), format!("test-{office}").into()]))
            .await
            .unwrap();
        wf::save_person(&txn, worker, &json!({ "name": "Test Worker", "phone": "0917 000 0001" })).await.unwrap();
        let asked = vault::seal(&json!({ "worker_name": "Test Worker", "changes": [{ "field": "phone", "old": "0917 000 0001", "new": "0917 000 0002" }], "reason": "" })).unwrap();
        txn.execute(st(
            "INSERT INTO profile_change_requests (id, worker_id, requested_by_name, data, fields) VALUES ($1, $2, 'Test Worker', $3, 'phone')",
            vec![id.into(), worker.into(), asked.into()],
        ))
        .await
        .unwrap();

        // A reviewer with no account: the request's update fails (foreign key) after the worker was patched.
        let part = txn.begin().await.unwrap();
        assert!(record(&part, &reviewer(Uuid::new_v4()), id, ProfileRequestStatus::Approved, "").await.is_err());
        part.rollback().await.unwrap();
        assert_eq!(phone_of(&txn, worker).await, "0917 000 0001", "the worker's change went with the failed decision");
        assert_eq!(status_of(&txn, id).await, ProfileRequestStatus::Pending);

        let (requester, what, decided) = record(&txn, &reviewer(office), id, ProfileRequestStatus::Approved, "Updated.").await.unwrap();
        assert_eq!((requester, what.as_str(), decided.status), (None, "Mobile number", ProfileRequestStatus::Approved));
        assert_eq!(phone_of(&txn, worker).await, "0917 000 0002");
        let logged = count(&txn, "SELECT count(*) AS n FROM access_audit WHERE actor_id = $1 AND summary = 'Approved a profile change: Mobile number'", vec![office.into()]).await.unwrap();
        assert_eq!(logged, 1);
        assert!(matches!(record(&txn, &reviewer(office), id, ProfileRequestStatus::Rejected, "").await, Err(AppError::Conflict(_))), "decided once");
        txn.rollback().await.unwrap();
    }
}
