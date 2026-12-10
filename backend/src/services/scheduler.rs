//! Automated background jobs (Phase 2 §3.3), run in the estate's local time:
//!
//! 1. Crew roster reset (default 00:00) + roster prompt push (default 07:30).
//! 2. Dual-warning deadline monitor, 7 days & 48 hours (default 07:00).
//! 3. VIP daily digest (default 17:00).
//!
//! The times live in the estate settings and can be changed by the office.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use chrono::{DateTime, Local, NaiveTime, TimeZone, Timelike, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, Set, TransactionTrait};
use shared::api::{AutomationJob, JobRunResult};
use shared::ws::{DataScope, WsEvent};
use shared::*;
use tokio_cron_scheduler::{Job, JobScheduler};
use uuid::Uuid;

use crate::convert::{self, enc};
use crate::entities::{manpower_ledger_entry, notification, prelude::*, site_photo, timeline_event_record};
use crate::error::AppResult;
use crate::services::{create_notice, load_settings, system_user, NewNotice};
use crate::state::AppState;

/// When the last tick began (Unix seconds); 0 before the first.
static LAST_TICK: AtomicI64 = AtomicI64::new(0);
/// Set while a daily package is being built, so two builds never overlap.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// True when the scheduler ticked in the last 3 minutes (it ticks every minute).
pub fn alive() -> bool {
    Utc::now().timestamp() - LAST_TICK.load(Ordering::Relaxed) < 180
}

/// The daily package is on when saved so, and by default only in production.
pub fn daily_on(s: &EstateSettings) -> bool {
    s.daily_backup.unwrap_or_else(crate::auth::production)
}

/// The next time the local "HH:MM" comes round (today if still ahead), as UTC.
pub fn next_run(time: &str, now: DateTime<Local>) -> Option<DateTime<Utc>> {
    let t = NaiveTime::parse_from_str(time, "%H:%M").ok()?;
    let today = Local.from_local_datetime(&now.date_naive().and_time(t)).earliest().filter(|d| *d > now);
    let at = today.or_else(|| Local.from_local_datetime(&now.date_naive().succ_opt()?.and_time(t)).earliest())?;
    Some(at.with_timezone(&Utc))
}

/// Builds the daily package in the background, then prunes. Never waits, never overlaps.
fn spawn_daily(state: &AppState, keep: u32) {
    if RUNNING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }
    let s = state.clone();
    tokio::spawn(async move {
        // Cleared on every way out, a panic included, so one bad night never stops the job for good.
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                RUNNING.store(false, Ordering::Release);
            }
        }
        let _done = Done;
        match crate::services::package::daily_copy(&s.db, &s.upload_dir).await {
            Ok(file) => {
                tracing::info!(file = %file.display(), "daily database package saved");
                if let Err(e) = crate::services::package::prune_daily(&crate::services::package::backups_dir(&s.upload_dir), keep as usize) {
                    tracing::warn!(error = %e, "old daily packages could not be pruned");
                }
            }
            Err(e) => tracing::warn!(error = %e, "the daily database package failed"),
        }
    });
}

/// Starts the scheduler: one tick a minute compares the local time with the
/// times saved in the estate settings, so the office can change them live.
pub async fn start(state: AppState) -> anyhow::Result<JobScheduler> {
    LAST_TICK.store(Utc::now().timestamp(), Ordering::Relaxed); // alive from the start, not a minute later
    let settings = load_settings(&state.db).await?;
    // Catch-up like D-57: a package older than a day (or none) is made now, in the background.
    if daily_on(&settings) && crate::services::package::last_daily(&state.upload_dir).is_none_or(|at| Utc::now() - at > chrono::Duration::hours(24)) {
        spawn_daily(&state, settings.daily_backup_keep);
    }
    if settings.workspaces_enabled {
        // D-57: start-up (and /api/ready) never waits for the catch-up.
        let s = state.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::routes::maint::foundation::generate_scheduled(&s).await {
                tracing::warn!(error = %e, "startup inspection generation failed");
            }
        });
    }
    let sched = JobScheduler::new().await?;
    sched
        .add(Job::new_async_tz("0 * * * * *", Local, move |_id, _l| {
            let s = state.clone();
            Box::pin(async move { tick(&s).await })
        })?)
        .await?;
    sched.start().await?;
    tracing::info!("automation scheduler started (job times come from the estate settings)");
    Ok(sched)
}

async fn tick(state: &AppState) {
    LAST_TICK.store(Utc::now().timestamp(), Ordering::Relaxed);
    let settings = match load_settings(&state.db).await {
        Ok(s) => s,
        Err(e) => return tracing::warn!(error = %e, "couldn't read estate settings; skipping automation tick"),
    };
    let now = Local::now().format("%H:%M").to_string();
    if now == settings.roster_reset_time {
        // Daily workforce snapshot (Service 5's "Daily Snapshot"), taken before the reset.
        match crate::services::workforce::snapshot(&state.db, "daily").await {
            Ok(_) => tracing::info!("daily workforce snapshot saved"),
            Err(e) => tracing::warn!(error = %e, "daily workforce snapshot failed"),
        }
        log_run(run(state, AutomationJob::MidnightRosterReset).await);
        // Repeat-infraction marks whose count aged out of the window are cleared each night.
        let rechecked = async {
            let txn = state.db.begin().await?;
            let n = crate::services::infractions::recheck_marks(&txn).await?;
            txn.commit().await?;
            Ok::<usize, crate::error::AppError>(n)
        };
        match rechecked.await {
            Ok(0) => {}
            Ok(n) => {
                tracing::info!(people = n, "repeat-infraction marks re-checked");
                state.hub.changed(&[DataScope::Infractions]).await;
            }
            Err(e) => tracing::warn!(error = %e, "repeat-infraction re-check failed"),
        }
    }
    if daily_on(&settings) && now == settings.daily_backup_time {
        spawn_daily(state, settings.daily_backup_keep);
    }
    if now == settings.roster_prompt_time {
        if let Err(e) = push_roster_prompt(state).await {
            tracing::warn!(error = %e, "roster prompt push failed");
        }
    }
    if now == settings.deadline_check_time {
        log_run(run(state, AutomationJob::DeadlineMonitor).await);
    }
    if now == settings.digest_time {
        log_run(run(state, AutomationJob::VipDailyDigest).await);
    }
    // Daily-update obligations, late marks and automatic daily publications (catch-up, idempotent).
    // One transaction: a failed notice or publication rolls the whole sweep back and it runs again next minute.
    let swept = async {
        let txn = state.db.begin().await?;
        let changed = crate::services::construction_daily::sweep(&txn, chrono::Utc::now()).await?;
        txn.commit().await?;
        Ok::<bool, crate::error::AppError>(changed)
    };
    match swept.await {
        Ok(true) => state.hub.changed(&[DataScope::Construction]).await,
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "construction daily sweep failed"),
    }
    // Schedule alerts (B5): raised, escalated and resolved idempotently, in their own transaction.
    let alerts = async {
        let txn = state.db.begin().await?;
        let changed = crate::services::schedule::sweep(&txn, chrono::Utc::now()).await?;
        txn.commit().await?;
        Ok::<bool, crate::error::AppError>(changed)
    };
    match alerts.await {
        Ok(true) => state.hub.changed(&[DataScope::Construction]).await,
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "construction schedule sweep failed"),
    }
    if Local::now().minute() == 17 {
        if let Err(e) = housekeeping(&state.db).await {
            tracing::warn!(error = %e, "housekeeping failed");
        }
    }
    // Maintenance has its own jobs (the ones above are unchanged): preventive
    // tasks hourly (a month back for lapsed periods, a month ahead), alerts
    // every five minutes, and the 06:00, 18:00, Monday 07:00 and 1st-of-month
    // 08:00 reports once their time has come (late after a restart).
    if settings.workspaces_enabled {
        let minute = Local::now().minute();
        if minute == 3 {
            let today = Local::now().date_naive();
            match crate::routes::maint::assets::generate_all(&state.db, None, today - chrono::Duration::days(31), today + chrono::Duration::days(30)).await {
                Ok((created, _)) if created > 0 => tracing::info!(created, "preventive maintenance tasks generated"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "preventive maintenance generation failed"),
            }
        }
        if minute % 5 == 0 {
            match crate::routes::maint::foundation::generate_scheduled(state).await {
                Ok(n) if n > 0 => tracing::info!(rounds = n, "scheduled inspections generated"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "inspection generation failed"),
            }
            // Missed tasks and Quiet Day flags are stored here, not when the task list is read.
            match crate::routes::maint::assets::refresh_tasks(&state.db).await {
                Ok(n) if n > 0 => tracing::info!(tasks = n, "preventive maintenance tasks updated"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "preventive maintenance task update failed"),
            }
            let started = std::time::Instant::now();
            match crate::routes::maint::alerts::sweep(state).await {
                Ok(summary) => tracing::info!(%summary, ms = started.elapsed().as_millis() as u64, "maintenance alert sweep"),
                Err(e) => tracing::warn!(error = %e, "maintenance alert sweep failed"),
            }
            // Residential alerts are their own sweep (idempotent), next to the General one.
            match crate::services::residential_alerts::sweep(&state.db, chrono::Utc::now()).await {
                Ok(s) if s.created + s.reopened > 0 => tracing::info!(created = s.created, reopened = s.reopened, "residential alert sweep"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "residential alert sweep failed"),
            }
        }
        crate::routes::maint::alerts::scheduled_snapshots(state).await;
    }
}

/// Hourly and at start-up: drops sessions past their expiry (they can't sign
/// anyone in any more) and write replies kept for repeats longer than a week.
pub async fn housekeeping(db: &impl sea_orm::ConnectionTrait) -> AppResult<(u64, u64)> {
    let sessions = db.execute_unprepared("DELETE FROM sessions WHERE expires_at <= now()").await?.rows_affected();
    let replies = db.execute_unprepared("DELETE FROM idempotency_keys WHERE created_at < now() - interval '7 days'").await?.rows_affected();
    if sessions + replies > 0 {
        tracing::info!(sessions, replies, "removed expired sessions and old write replies");
    }
    Ok((sessions, replies))
}

/// Parses a saved "HH:MM" into (hour, minute).
fn hm(t: &str) -> (u32, u32) {
    NaiveTime::parse_from_str(t, "%H:%M").map(|t| (t.hour(), t.minute())).unwrap_or((7, 30))
}

fn log_run(result: AppResult<JobRunResult>) {
    match result {
        Ok(r) => tracing::info!(job = ?r.job, summary = %r.summary, "automation job finished"),
        Err(e) => tracing::error!(error = %e, "automation job failed"),
    }
}

/// Runs a job immediately (cron or the admin "run now" button).
pub async fn run(state: &AppState, job: AutomationJob) -> AppResult<JobRunResult> {
    let summary = match job {
        AutomationJob::MidnightRosterReset => midnight_roster_reset(state).await?,
        AutomationJob::DeadlineMonitor => deadline_monitor(state).await?,
        AutomationJob::VipDailyDigest => vip_daily_digest(state).await?,
    };
    Ok(JobRunResult { job, summary })
}

/// Today at a local wall-clock time, as UTC.
fn today_at(h: u32, m: u32) -> DateTime<Utc> {
    let t = NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default();
    Local::now()
        .date_naive()
        .and_time(t)
        .and_local_timezone(Local)
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now)
}

/// 1. Clears yesterday's crew so they never become "ghost workers" and
///    queues the 07:30 "Allocate Today's Crew" prompt for the Office Admin.
async fn midnight_roster_reset(state: &AppState) -> AppResult<String> {
    let prompt_time = load_settings(&state.db).await?.roster_prompt_time;
    let (ph, pm) = hm(&prompt_time);
    let txn = state.db.begin().await?;
    let logger = system_user(&txn).await?;
    let mut cleared = 0;
    for row in WorkItems::find().all(&txn).await? {
        let count = row.active_worker_count;
        if count > 0 {
            manpower_ledger_entry::ActiveModel {
                id: Set(Uuid::new_v4()),
                work_item_id: Set(row.id),
                source_work_item_id: Set(None),
                headcount_delta: Set(-count),
                resulting_headcount: Set(0),
                reason: Set("Midnight reset — yesterday's crew cleared".into()),
                logged_by: Set(logger),
                timestamp: Set(Utc::now()),
            }
            .insert(&txn)
            .await?;
            cleared += count;
        }
        let mut active = row.into_active_model();
        active.active_worker_count = Set(0);
        active.update(&txn).await?;
    }
    // Older unanswered prompts are superseded by today's.
    for old in Notifications::find()
        .filter(notification::Column::Kind.eq(enc(&NotificationKind::MorningRosterPrompt)))
        .filter(notification::Column::Dismissed.eq(false))
        .all(&txn)
        .await?
    {
        let mut a = old.into_active_model();
        a.dismissed = Set(true);
        a.update(&txn).await?;
    }
    let date = Local::now().date_naive();
    create_notice(
        &txn,
        NewNotice {
            audience: UserRole::OfficeAdmin,
            kind: NotificationKind::MorningRosterPrompt,
            work_item_id: None,
            title: "Morning Roster Reset: Allocate Today's Crew".into(),
            body: "Last night's crew numbers were cleared. Set how many workers are on each job today.".into(),
            lines: vec![],
            visible_from: today_at(ph, pm),
            dedupe_key: Some(format!("roster:{date}")),
        },
    )
    .await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::WorkItems, DataScope::Notifications, DataScope::Map]).await;
    Ok(format!("Cleared {cleared} workers from yesterday; morning roster prompt queued for {prompt_time}."))
}

/// Roster prompt time — nudge connected admins in real time.
async fn push_roster_prompt(state: &AppState) -> AppResult<()> {
    let prompt = Notifications::find()
        .filter(notification::Column::Kind.eq(enc(&NotificationKind::MorningRosterPrompt)))
        .filter(notification::Column::Dismissed.eq(false))
        .one(&state.db)
        .await?;
    if let Some(p) = prompt.and_then(convert::notification) {
        state.hub.send_to(&[UserRole::OfficeAdmin], &WsEvent::StaffNotice(p)).await;
        state.hub.changed(&[DataScope::Notifications]).await;
    }
    Ok(())
}

/// 2. Warns staff 7 days and 48 hours before each target deadline and adds a
///    polished anticipation card to the owner's agenda at 48 hours.
async fn deadline_monitor(state: &AppState) -> AppResult<String> {
    let now = Utc::now();
    let mut warnings = 0;
    let mut cards = 0;
    for item in WorkItems::find().all(&state.db).await?.into_iter().filter_map(convert::work_item) {
        if !matches!(item.status, WorkStatus::Planning | WorkStatus::InProgress | WorkStatus::Halted) {
            continue;
        }
        let hours = (item.current_target_deadline - now).num_hours();
        let threshold = if (0..=48).contains(&hours) {
            Some("48h")
        } else if (49..=168).contains(&hours) {
            Some("7d")
        } else {
            None
        };
        let Some(threshold) = threshold else { continue };
        let deadline_key = item.current_target_deadline.format("%Y%m%d");

        for role in [UserRole::OfficeAdmin, UserRole::SiteMonitor] {
            let created = create_notice(
                &state.db,
                NewNotice {
                    audience: role,
                    kind: NotificationKind::DeadlineWarning,
                    work_item_id: Some(item.id),
                    title: format!("{} — deadline approaching", item.title),
                    body: format!(
                        "Target deadline approaching in {hours} hours. Current progress: {}%. Reallocate manpower?",
                        item.calculated_progress
                    ),
                    lines: vec![],
                    visible_from: now,
                    dedupe_key: Some(format!("deadline:{threshold}:{}:{}:{deadline_key}", item.id, enc(&role))),
                },
            )
            .await?;
            if let Some(n) = created {
                warnings += 1;
                state.hub.send_to(&[role], &WsEvent::StaffNotice(n)).await;
            }
        }

        if threshold == "48h" {
            let created = create_notice(
                &state.db,
                NewNotice {
                    audience: UserRole::VipClient,
                    kind: NotificationKind::AnticipationCard,
                    work_item_id: Some(item.id),
                    title: format!("{} — handover in about 2 days", item.title),
                    body: format!(
                        "Your team is in the final stretch ({}% complete). The handover is planned for {}.",
                        item.calculated_progress,
                        item.current_target_deadline.with_timezone(&Local).format("%A, %B %-d")
                    ),
                    lines: vec![],
                    visible_from: now,
                    dedupe_key: Some(format!("anticipation:{}:{deadline_key}", item.id)),
                },
            )
            .await?;
            if created.is_some() {
                cards += 1;
            }
        }
    }
    state.hub.changed(&[DataScope::Notifications, DataScope::Agenda]).await;
    Ok(format!("{warnings} staff deadline warnings sent; {cards} owner anticipation cards added."))
}

/// 3. Batches the day's calm news into one 5:00 PM summary for the owner.
async fn vip_daily_digest(state: &AppState) -> AppResult<String> {
    let start = today_at(0, 0);
    let items: Vec<WorkItem> = WorkItems::find().all(&state.db).await?.into_iter().filter_map(convert::work_item).collect();
    let title_of = |id: Uuid| items.iter().find(|w| w.id == id).map(|w| w.title.clone()).unwrap_or_default();
    let stream_of = |id: Uuid| items.iter().find(|w| w.id == id).map(|w| w.stream);

    let events: Vec<TimelineEventRecord> = TimelineEventRecords::find()
        .filter(timeline_event_record::Column::Timestamp.gte(start))
        .filter(timeline_event_record::Column::IsMilestone.eq(true))
        .all(&state.db)
        .await?
        .into_iter()
        .filter_map(convert::timeline)
        .collect();
    let mut lines = Vec::new();
    for e in &events {
        match stream_of(e.work_item_id) {
            Some(WorkStream::RoutineMaintenance) => lines.push(format!("✓ {}", e.title)),
            _ => lines.push(format!("{} — {}", title_of(e.work_item_id), e.title)),
        }
    }
    let photos = SitePhotos::find()
        .filter(site_photo::Column::UploadedAt.gte(start))
        .all(&state.db)
        .await?
        .len();
    if photos > 0 {
        lines.push(format!("{} uploaded by the site team", super::status::plural(photos, "new photo", "new photos")));
    }
    if lines.is_empty() {
        return Ok("Nothing new today — no digest sent.".into());
    }
    let date = Local::now().date_naive();
    let created = create_notice(
        &state.db,
        NewNotice {
            audience: UserRole::VipClient,
            kind: NotificationKind::DailyDigest,
            work_item_id: None,
            title: format!("Your estate today — {}", Local::now().format("%A, %B %-d")),
            body: format!("{} from today, gathered into one calm summary.", super::status::plural(lines.len(), "update", "updates")),
            lines: lines.clone(),
            visible_from: Utc::now(),
            dedupe_key: Some(format!("digest:{date}")),
        },
    )
    .await?;
    match created {
        Some(n) => {
            state.hub.to_vip(WsEvent::DailyDigest(n)).await;
            state.hub.changed(&[DataScope::Notifications]).await;
            Ok(format!("Daily digest sent with {} updates.", lines.len()))
        }
        None => Ok("Today's digest was already sent.".into()),
    }
}

#[cfg(test)]
mod housekeeping_tests {
    use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};

    #[tokio::test]
    async fn removes_only_expired_sessions() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let row = txn.query_one(Statement::from_string(DbBackend::Postgres, "SELECT id FROM users LIMIT 1")).await.unwrap();
        let Some(user) = row.map(|r| r.try_get::<uuid::Uuid>("", "id").unwrap()) else { return };
        txn.execute_unprepared(&format!(
            "INSERT INTO sessions (id, user_id, token_hash, created_at, last_seen_at, expires_at, user_agent) VALUES
             (gen_random_uuid(), '{user}', 'test-expired', now() - interval '40 days', now() - interval '40 days', now() - interval '1 day', ''),
             (gen_random_uuid(), '{user}', 'test-live', now(), now(), now() + interval '1 day', '')"
        ))
        .await
        .unwrap();
        super::housekeeping(&txn).await.unwrap();
        let left: Vec<String> = txn
            .query_all(Statement::from_string(DbBackend::Postgres, "SELECT token_hash FROM sessions WHERE token_hash LIKE 'test-%'"))
            .await
            .unwrap()
            .iter()
            .map(|r| r.try_get("", "token_hash").unwrap())
            .collect();
        txn.rollback().await.unwrap();
        assert_eq!(left, vec!["test-live".to_string()]);
    }

    #[test]
    fn the_next_daily_run_is_today_if_ahead_else_tomorrow() {
        use chrono::{DateTime, Local, TimeZone, Utc};
        let noon = Local.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap();
        let local = |d: DateTime<Utc>| d.with_timezone(&Local).format("%m-%d %H:%M").to_string();
        assert_eq!(local(super::next_run("13:30", noon).unwrap()), "06-15 13:30");
        assert_eq!(local(super::next_run("01:30", noon).unwrap()), "06-16 01:30");
        assert!(super::next_run("soon", noon).is_none());
    }

    #[test]
    fn the_daily_package_defaults_on_only_in_production() {
        let mut s = shared::EstateSettings::default();
        assert_eq!(super::daily_on(&s), crate::auth::production());
        s.daily_backup = Some(true);
        assert!(super::daily_on(&s));
        s.daily_backup = Some(false);
        assert!(!super::daily_on(&s));
    }
}
