//! The complete REST API router.

pub mod agenda;
pub mod assets;
pub mod decisions;
pub mod estate;
pub mod financial;
pub mod construction;
pub mod construction_daily;
pub mod materials;
pub mod construction_schedule;
pub mod construction_portfolio;
pub mod infractions;
pub mod job_orders;
pub mod manpower;
pub mod photos;
pub mod portal;
pub mod settings;
pub mod uploads;
pub mod workforce;
pub mod users;
pub mod work_items;
pub mod workspaces;
pub mod maint;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Set, Statement};
use shared::api::*;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::convert::{self, enc};
use crate::entities::{notification, prelude::*, site_photo, timeline_event_record};
use crate::error::{AppError, AppResult};
use crate::services::scheduler;
use crate::state::{AppState, CurrentUser};

pub fn api(state: AppState) -> Router<AppState> {
    // Reachable without signing in.
    let public = Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/auth/options", get(crate::auth::options))
        .route("/auth/login", post(crate::auth::login))
        .route("/auth/logout", post(crate::auth::logout))
        .route("/auth/me", get(crate::auth::me))
        // First-time setup: refused once done; needs the one-time setup code.
        .route("/setup", post(crate::setup::complete));
    // Everything else needs a session.
    let private = Router::new()
        .route("/auth/password", post(crate::auth::change_password))
        .route("/auth/appearance", put(crate::auth::save_appearance))
        .route("/users", get(users).post(users::create))
        .route("/users/{id}", put(users::update))
        .route("/users/{id}/reset-password", post(users::reset_password))
        .route("/access", get(users::access_matrix).put(users::save_access))
        .route("/settings", get(settings::get).put(settings::update))
        .route("/settings/sample-data", post(settings::load_sample))
        .route("/settings/clear-data", post(settings::clear_data))
        .route("/workers", get(workforce::list).post(workforce::create))
        .route("/workers/{id}", put(workforce::update))
        .route("/workers/{id}/status", put(workforce::set_status))
        .route("/workers/{id}/photo", get(workforce::photo))
        .route("/workers/{id}/profile", get(workforce::profile).put(workforce::save_profile))
        .route("/workforce/summary", get(workforce::summary))
        .route("/workforce/family-roster", get(workforce::family_roster))
        .route("/workers/{id}/reassign", put(workforce::reassign))
        .route("/workers/{id}/archive", post(workforce::archive))
        .route("/workers/{id}/assignment", put(workforce::set_assignment))
        .route("/workers/{id}/reemploy", post(workforce::reemploy))
        .route("/workers/delete", post(workforce::delete_workers))
        .route("/workforce/start-day", post(workforce::start_day))
        .route("/workforce/project-history", get(workforce::project_history))
        .route("/workforce/dependability", get(workforce::dependability))
        .route("/workforce/groups", get(workforce::groups).put(workforce::link_group))
        .route("/workforce/records/{collection}", get(workforce::records))
        .route("/workforce/records/{collection}/{id}", put(workforce::put_record).delete(workforce::delete_record))
        // A live service5.db is ~90 MB and growing, so this one route takes big uploads.
        .route("/workforce/import", post(workforce::import).layer(DefaultBodyLimit::max(512 * 1024 * 1024)))
        .route("/workforce/export", get(workforce::export))
        .route("/workforce/import/preview", post(workforce::import_preview).layer(DefaultBodyLimit::max(512 * 1024 * 1024)))
        .route("/settings/backup", post(settings::backup_export))
        .route("/settings/backup-status", get(settings::backup_status))
        .route("/settings/restore", post(settings::backup_import).layer(DefaultBodyLimit::max(1024 * 1024 * 1024)))
        .route("/workforce/snapshots", get(workforce::snapshots).post(workforce::take_snapshot))
        .route("/workforce/snapshots/{id}/restore", post(workforce::restore_snapshot))
        // Estate map
        .route("/estate/map", get(estate::get_map))
        .route("/estate/areas", post(estate::create_area))
        .route("/estate/areas/{id}", put(estate::update_area))
        .route("/estate/base-maps", post(estate::upload_base_map))
        .route("/estate/base-maps/{id}", put(estate::update_base_map))
        .route("/estate/base-maps/{id}/activate", post(estate::activate_base_map))
        // Work items & phases
        .route("/work-items", get(work_items::list).post(work_items::create))
        .route("/work-items/{id}", get(work_items::detail).put(work_items::update).delete(work_items::remove))
        .route("/work-items/{id}/cancel", post(work_items::cancel))
        .route("/work-items/{id}/financial-link", put(work_items::financial_link))
        .route("/work-items/{id}/sign-off", post(work_items::sign_off))
        .route("/work-items/{id}/complete-task", post(work_items::complete_task))
        .route("/work-items/{id}/delay", post(work_items::log_delay))
        .route("/phases/{id}/complete", post(work_items::complete_phase))
        // Manpower
        .route("/manpower/reallocate", post(manpower::reallocate))
        // Assets
        .route("/assets", get(assets::list).post(assets::create))
        .route("/assets/{id}", put(assets::update))
        .route("/assets/{id}/relocate", post(assets::relocate))
        .route("/assets/{id}/link", post(assets::link))
        .route("/assets/{id}/report-issue", post(assets::report_issue))
        .route("/assets/{id}/mark-repaired", post(assets::mark_repaired))
        // Decisions
        .route("/decisions", get(decisions::list).post(decisions::create))
        .route("/decisions/{id}", put(decisions::update).delete(decisions::remove))
        .route("/decisions/{id}/publish", put(decisions::publish))
        .route("/decisions/{id}/review", post(decisions::review))
        .route("/decisions/{id}/respond", post(decisions::respond))
        // Photos & call-outs
        .route("/photos", post(photos::upload))
        .route("/photos/{id}", axum::routing::delete(photos::remove))
        .route("/photos/updates", get(photos::unacknowledged))
        .route("/callouts/open", get(photos::open_callouts))
        .route("/photos/{id}/acknowledge", post(photos::acknowledge))
        .route("/photos/{id}/callouts", post(photos::create_callout))
        .route("/callouts/{id}/review", put(photos::review_callout))
        .route("/callouts/{id}/resolve", put(photos::resolve_callout))
        // Agenda
        .route("/agenda", get(agenda::list).post(agenda::create))
        .route("/agenda/quiet-day", post(agenda::quiet_day))
        .route("/agenda/{id}/reschedule", put(agenda::reschedule))
        .route("/agenda/{id}", put(agenda::update).delete(agenda::remove))
        // Notifications & automation
        .route("/activity", get(activity))
        .route("/notifications", get(notifications))
        .route("/notifications/{id}/dismiss", post(dismiss_notification))
        .route("/admin/jobs/{job}/run", post(run_job))
        // Workspace entry; Financial owns separate records from estate work.
        .route("/financial", get(workspaces::financial))
        .route("/auth/workspace", put(workspaces::remember))
        .route("/workspaces/reviews", get(workspaces::reviews))
        .route("/workspaces/classify", post(workspaces::classify))
        // Job order print requests and their approval
        .merge(job_orders::routes())
        // A Maytungkulin's own portal, and the office's review of their profile changes
        .merge(portal::routes())
        // Maintenance workspace (internal; every handler checks its own permission and zones)
        .merge(maint::routes().route_layer(middleware::from_fn_with_state(state.clone(), maint::gate)))
        // Financial records (Phase 13A): the Workspaces switch and AccessFinancial, then each handler's own permission
        .merge(financial::routes().route_layer(middleware::from_fn_with_state(state.clone(), financial::gate)))
        // Infractions & discipline (Phase 22): no workspace gate; every function checks its own permission, default deny
        .merge(infractions::routes())
        .merge(construction::routes())
        .merge(construction_portfolio::routes())
        .merge(construction_daily::routes())
        .merge(materials::routes())
        .merge(construction_schedule::routes())
        // Inside the guard, so it knows who is writing.
        .route_layer(middleware::from_fn_with_state(state.clone(), crate::idempotency::layer))
        .route_layer(middleware::from_fn_with_state(state, crate::auth::guard));
    // Full-resolution map pictures arrive base64-encoded (60 MB file ≈ 80 MB body).
    // An unknown API path is a 404, not the app shell's index.html with 200.
    public.merge(private).fallback(|| async { AppError::not_found("API route") }).layer(DefaultBodyLimit::max(90 * 1024 * 1024))
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { ok: true, version: env!("CARGO_PKG_VERSION").into() })
}

/// Readiness includes the database, without exposing connection errors publicly.
async fn ready(State(state): State<AppState>) -> (StatusCode, Json<HealthResponse>) {
    let query = state.db.query_one(Statement::from_string(DatabaseBackend::Postgres, "SELECT 1"));
    let ok = matches!(tokio::time::timeout(std::time::Duration::from_secs(3), query).await, Ok(Ok(Some(_))));
    let status = if ok { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (status, Json(HealthResponse { ok, version: env!("CARGO_PKG_VERSION").into() }))
}

/// `GET /api/users` — everyone on the estate team (for pickers and contact
/// cards). Usernames, access and sign-in details are only for those who manage
/// people or access; everyone else sees name, role, phone and zones, and no
/// worker (Maytungkulin) accounts. Staff with no workspace see only themselves.
async fn users(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<Vec<User>>> {
    let full = me.0.can(Permission::ManagePeople) || me.0.can(Permission::ManageAccess);
    let only_me = only_self(full, &me.0);
    let mut list: Vec<User> = Users::find()
        .all(&state.db)
        .await?
        .into_iter()
        .filter_map(convert::user)
        .filter(|u| u.id == me.0.id || full || (!only_me && u.role != UserRole::Maytungkulin))
        .map(|u| if full || u.id == me.0.id { u } else { User { username: String::new(), access: Default::default(), permissions: vec![], must_change_password: false, last_sign_in_at: None, last_workspace: None, appearance: Default::default(), worker_id: None, ..u } })
        .collect();
    list.sort_by_key(|u| (UserRole::ALL.iter().position(|r| *r == u.role), u.name.clone()));
    Ok(Json(list))
}

/// Without an operational workspace, the people list shows only oneself (D-48):
/// entry to Financial alone opens no estate people.
fn only_self(full: bool, me: &User) -> bool {
    !full && !me.sees_domain(None)
}

/// `GET /api/activity` — the latest happenings across the estate (project
/// history and site photos), newest first, for the live feed.
async fn activity(State(state): State<AppState>, user: CurrentUser, axum::extract::Query(view): axum::extract::Query<DomainView>) -> AppResult<Json<Vec<ActivityItem>>> {
    let now = Utc::now();
    let domains: std::collections::HashMap<Uuid, Option<Domain>> =
        WorkItems::find().all(&state.db).await?.into_iter().map(|w| (w.id, w.domain.as_deref().and_then(Domain::parse))).collect();
    let shown = |id: &Uuid| domains.get(id).is_some_and(|d| user.0.sees_domain(*d) && Domain::in_view(view.domain, *d));
    let events = TimelineEventRecords::find()
        .filter(timeline_event_record::Column::Timestamp.lte(now))
        .order_by_desc(timeline_event_record::Column::Timestamp)
        .limit(30)
        .all(&state.db)
        .await?;
    let photos = SitePhotos::find()
        .filter(site_photo::Column::UploadedAt.lte(now))
        // Field-report photos are private to the office and the reporter.
        .filter(site_photo::Column::Caption.not_like("Field report:%"))
        .order_by_desc(site_photo::Column::UploadedAt)
        .limit(30)
        .all(&state.db)
        .await?;
    let mut out: Vec<ActivityItem> = events
        .into_iter()
        .filter_map(convert::timeline)
        .map(|t| ActivityItem {
            id: t.id,
            kind: if t.days_delayed > 0 {
                ActivityKind::Delay
            } else if t.is_milestone {
                ActivityKind::Milestone
            } else {
                ActivityKind::Update
            },
            title: t.title,
            detail: t.description,
            work_item_id: t.work_item_id,
            image_url: None,
            at: t.timestamp,
        })
        .collect();
    out.extend(photos.into_iter().map(convert::photo).map(|p| ActivityItem {
        id: p.id,
        kind: ActivityKind::Photo,
        title: if p.caption.trim().is_empty() { "New photo from the site".into() } else { format!("New photo: {}", p.caption.trim()) },
        detail: String::new(),
        work_item_id: p.work_item_id,
        image_url: Some(p.image_url),
        at: p.uploaded_at,
    }));
    out.retain(|a| shown(&a.work_item_id));
    out.sort_by_key(|a| std::cmp::Reverse(a.at));
    out.truncate(30);
    Ok(Json(out))
}

/// `GET /api/notifications` — visible, undismissed notices for my role, and my personal ones.
async fn notifications(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Notification>>> {
    Ok(Json(notices_for(&state.db, &user.0).await?))
}

/// A Maytungkulin gets only the notices addressed to them, never role-wide ones (04:2).
async fn notices_for(db: &impl ConnectionTrait, user: &User) -> AppResult<Vec<Notification>> {
    let mine = notification::Column::RecipientId.eq(user.id);
    let to = match user.role {
        UserRole::Maytungkulin => Condition::all().add(mine),
        _ => Condition::any().add(notification::Column::RecipientId.is_null()).add(mine),
    };
    Ok(Notifications::find()
        .filter(notification::Column::Audience.eq(enc(&user.role)))
        .filter(to)
        .filter(notification::Column::Dismissed.eq(false))
        .filter(notification::Column::VisibleFrom.lte(Utc::now()))
        .order_by_desc(notification::Column::CreatedAt)
        .all(db)
        .await?
        .into_iter()
        .filter_map(convert::notification)
        // Estate notices need an operational workspace (D-48); shared and personal ones always show.
        .filter(|n: &Notification| shared::access::can_see_notice(user, n))
        .collect())
}

/// Your role's notices and your own; a role-wide notice is never a Maytungkulin's
/// to dismiss (it would go for every worker).
fn may_dismiss(user: &User, row: &notification::Model) -> bool {
    row.audience == enc(&user.role) && row.recipient_id.map_or(user.role != UserRole::Maytungkulin, |r| r == user.id)
}

async fn dismiss_notification(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Notification>> {
    let row = Notifications::find_by_id(id).one(&state.db).await?.ok_or_else(|| AppError::not_found("notice"))?;
    if !may_dismiss(&user.0, &row) {
        return Err(AppError::forbidden("That notice belongs to someone else."));
    }
    let mut a = row.into_active_model();
    a.dismissed = Set(true);
    let saved = a.update(&state.db).await?;
    state.hub.changed(&[DataScope::Notifications]).await;
    Ok(Json(convert::notification(saved).ok_or_else(|| convert::unreadable("notice"))?))
}

/// `POST /api/admin/jobs/{job}/run` — run an automation now (Office Admin).
async fn run_job(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(job): Path<String>,
) -> AppResult<Json<JobRunResult>> {
    user.require(Permission::ManageSettings)?;
    let job = match job.as_str() {
        "midnight-roster-reset" => AutomationJob::MidnightRosterReset,
        "deadline-monitor" => AutomationJob::DeadlineMonitor,
        "vip-daily-digest" => AutomationJob::VipDailyDigest,
        _ => return Err(AppError::not_found("automation")),
    };
    Ok(Json(scheduler::run(&state, job).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::TransactionTrait;

    fn person(role: &str) -> User {
        serde_json::from_value(serde_json::json!({
            "id": Uuid::new_v4(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": []
        }))
        .unwrap()
    }

    fn notice(audience: &User, recipient: Option<Uuid>) -> notification::Model {
        notification::Model {
            id: Uuid::new_v4(),
            audience: enc(&audience.role),
            kind: enc(&NotificationKind::General),
            work_item_id: None,
            title: String::new(),
            body: String::new(),
            lines: serde_json::json!([]),
            visible_from: Utc::now(),
            created_at: Utc::now(),
            dismissed: false,
            dedupe_key: None,
            domain: None,
            recipient_id: recipient,
        }
    }

    #[test]
    fn a_maytungkulin_dismisses_only_notices_addressed_to_them() {
        let worker = person("Maytungkulin");
        let other = person("Maytungkulin");
        assert!(may_dismiss(&worker, &notice(&worker, Some(worker.id))));
        assert!(!may_dismiss(&worker, &notice(&worker, None)), "a role-wide notice would go for every worker");
        assert!(!may_dismiss(&worker, &notice(&other, Some(other.id))));
        let admin = person("OfficeAdmin");
        assert!(may_dismiss(&admin, &notice(&admin, None)), "other roles keep dismissing their role's notices");
        assert!(!may_dismiss(&admin, &notice(&worker, Some(worker.id))));
    }

    #[test]
    fn financial_alone_lists_only_oneself_among_people() {
        let mut u = person("OfficeStaff");
        u.permissions = vec![Permission::AccessFinancial];
        assert!(only_self(false, &u), "Financial entry alone opens no estate people (D-48)");
        u.permissions = vec![Permission::AccessMaintenance];
        assert!(!only_self(false, &u), "an operational workspace shows the people list");
        u.permissions = vec![Permission::AccessFinancial, Permission::ManagePeople];
        assert!(!only_self(true, &u), "people managers always see everyone");
    }

    #[tokio::test]
    async fn a_maytungkulin_lists_only_notices_addressed_to_them() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let worker = person("Maytungkulin");
        crate::entities::user::ActiveModel {
            id: Set(worker.id),
            name: Set("Test worker".into()),
            role: Set(enc(&worker.role)),
            phone: Set(String::new()),
            username: Set(format!("test-{}", worker.id.simple())),
            assigned_area_ids: Set(serde_json::json!([])),
            is_active: Set(true),
            password_hash: Set(None),
            must_change_password: Set(false),
            permission_overrides: Set(serde_json::json!({})),
            last_sign_in_at: Set(None),
            last_workspace: Set(None),
            appearance: Set(serde_json::json!({})),
            worker_id: Set(None),
        }
        .insert(&txn)
        .await
        .unwrap();
        let everyone = crate::services::NewNotice {
            audience: UserRole::Maytungkulin,
            kind: NotificationKind::General,
            work_item_id: None,
            title: "everyone".into(),
            body: String::new(),
            lines: vec![],
            visible_from: Utc::now(),
            dedupe_key: None,
        };
        crate::services::create_notice(&txn, everyone).await.unwrap();
        crate::services::personal_notice(&txn, &worker, "personal".into(), String::new()).await.unwrap();
        let titles: Vec<String> = notices_for(&txn, &worker).await.unwrap().into_iter().map(|n| n.title).collect();
        txn.rollback().await.unwrap();
        assert_eq!(titles, vec!["personal".to_string()]);
    }

    #[tokio::test]
    async fn financial_alone_gets_no_estate_notices_but_keeps_shared_ones() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let mut admin = person("OfficeAdmin");
        admin.permissions = vec![Permission::AccessFinancial];
        for (kind, title) in [(NotificationKind::DailyDigest, "digest"), (NotificationKind::MorningRosterPrompt, "roster")] {
            let notice = crate::services::NewNotice {
                audience: UserRole::OfficeAdmin,
                kind,
                work_item_id: None,
                title: title.into(),
                body: String::new(),
                lines: vec![],
                visible_from: Utc::now(),
                dedupe_key: None,
            };
            crate::services::create_notice(&txn, notice).await.unwrap();
        }
        let titles: Vec<String> = notices_for(&txn, &admin).await.unwrap().into_iter().map(|n| n.title).collect();
        txn.rollback().await.unwrap();
        assert!(!titles.contains(&"digest".to_string()), "the owner's estate digest needs an operational workspace");
        assert!(titles.contains(&"roster".to_string()), "the roster prompt is shared");
    }
}
