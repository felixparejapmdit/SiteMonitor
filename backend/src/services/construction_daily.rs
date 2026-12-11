//! Construction daily reporting (Phase 28 / B3): reading a day's report, the obligations sweep and
//! published snapshots. The routes (`routes::construction_daily`) do the permission and team checks.
//!
//! - Dates are estate days in Asia/Manila (D8): `shared::residential::manila_today`, and in SQL
//!   `(date + time) AT TIME ZONE 'Asia/Manila'`. The existing host-time scheduler branches are untouched.
//! - Obligations exist only for projects in progress counted by activities (an explicit switch).
//! - The sweep is idempotent and catches up after a restart: it never relies on running at the minute.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, EntityTrait, QueryResult};
use serde_json::json;
use shared::construction::*;
use shared::money::Qty;
use shared::residential::manila_today;
use shared::User;
use uuid::Uuid;

use crate::convert::{self, enc, try_dec};
use crate::entities::{prelude::*, work_item};
use crate::error::{AppError, AppResult};
use crate::services::construction::{audit, st};

fn text(r: &QueryResult, c: &str) -> AppResult<String> {
    Ok(r.try_get::<String>("", c)?)
}

fn entry(r: &QueryResult, now: DateTime<Utc>) -> AppResult<Entry> {
    let state: AccomplishmentState = try_dec(&text(r, "state")?).ok_or_else(|| convert::unreadable("entry"))?;
    let recorded_by: Uuid = r.try_get("", "recorded_by")?;
    let recorded_at: DateTime<Utc> = r.try_get("", "recorded_at")?;
    let open = state == AccomplishmentState::Recorded && (now - recorded_at).num_seconds() < CORRECTION_WINDOW_SECS;
    Ok(Entry {
        id: r.try_get("", "id")?,
        activity_id: r.try_get("", "activity_id")?,
        activity_code: text(r, "code")?,
        activity_name: text(r, "name")?,
        unit: text(r, "unit")?,
        qty: Qty(r.try_get("", "qty_e4")?),
        state,
        reverses_id: r.try_get("", "reverses_id")?,
        reason: text(r, "reason")?,
        note: text(r, "note")?,
        workers: r.try_get("", "workers")?,
        hours_e4: r.try_get("", "hours_e4")?,
        recorded_by,
        recorded_by_name: text(r, "recorded_by_name")?,
        recorded_at,
        verified_by_name: r.try_get("", "verified_by_name")?,
        version: r.try_get("", "version")?,
        editable_until: open.then(|| recorded_at + Duration::seconds(CORRECTION_WINDOW_SECS)),
    })
}

pub const ENTRY_SELECT: &str = "
    SELECT c.id, c.activity_id, c.work_item_id, c.report_id, c.qty_e4, c.state, c.reverses_id, c.reason, c.note, c.workers, c.hours_e4,
           c.recorded_by, c.recorded_at, c.version, a.code, a.name, a.unit, ru.name AS recorded_by_name, vu.name AS verified_by_name
    FROM cp_accomplishments c JOIN cp_activities a ON a.id = c.activity_id
    JOIN users ru ON ru.id = c.recorded_by LEFT JOIN users vu ON vu.id = c.verified_by";

/// The estate day today (Asia/Manila).
pub fn today(now: DateTime<Utc>) -> NaiveDate {
    manila_today(now)
}

/// A day's report as the page shows it (an empty one before anything was saved).
pub async fn report<C: ConnectionTrait>(db: &C, item: &work_item::Model, date: NaiveDate, role: Option<ProjectRole>) -> AppResult<DailyReport> {
    let now = Utc::now();
    let row = db
        .query_one(st(
            "SELECT r.*, su.name AS submitted_by_name, vu.name AS verified_by_name
             FROM cp_daily_reports r LEFT JOIN users su ON su.id = r.submitted_by LEFT JOIN users vu ON vu.id = r.verified_by
             WHERE r.work_item_id = $1 AND r.work_date = $2",
            vec![item.id.into(), date.into()],
        ))
        .await?;
    let obligation = db
        .query_one(st("SELECT due_at, late_at FROM cp_obligations WHERE work_item_id = $1 AND work_date = $2", vec![item.id.into(), date.into()]))
        .await?;
    let due_at: Option<DateTime<Utc>> = obligation.as_ref().map(|o| o.try_get("", "due_at")).transpose()?;
    let late = obligation.as_ref().map(|o| o.try_get::<Option<DateTime<Utc>>>("", "late_at")).transpose()?.flatten().is_some();
    let mode = try_dec(&item.progress_mode).unwrap_or_default();
    let mut out = DailyReport {
        id: None,
        work_item_id: item.id,
        title: item.title.clone(),
        mode,
        work_date: date,
        state: ReportState::Draft,
        day_kind: DayKind::Work,
        workers: 0,
        hours_e4: 0,
        blockers: String::new(),
        inspection_concern: String::new(),
        materials_concern: String::new(),
        notes: String::new(),
        return_reason: String::new(),
        submitted_by: None,
        submitted_by_name: None,
        submitted_at: None,
        verified_by_name: None,
        verified_at: None,
        version: 0,
        entries: vec![],
        photos: vec![],
        due_at,
        late,
        role,
    };
    let Some(r) = row else { return Ok(out) };
    let id: Uuid = r.try_get("", "id")?;
    out.entries = db
        .query_all(st(&format!("{ENTRY_SELECT} WHERE c.report_id = $1 ORDER BY c.recorded_at, c.id"), vec![id.into()]))
        .await?
        .iter()
        .map(|e| entry(e, now))
        .collect::<AppResult<Vec<_>>>()?;
    out.photos = db
        .query_all(st("SELECT id, url, caption FROM cp_report_photos WHERE report_id = $1 ORDER BY uploaded_at", vec![id.into()]))
        .await?
        .iter()
        .map(|p| Ok(ReportPhoto { id: p.try_get("", "id")?, url: text(p, "url")?, caption: text(p, "caption")? }))
        .collect::<AppResult<Vec<_>>>()?;
    out.id = Some(id);
    out.state = try_dec(&text(&r, "state")?).ok_or_else(|| convert::unreadable("report"))?;
    out.day_kind = try_dec(&text(&r, "day_kind")?).ok_or_else(|| convert::unreadable("report"))?;
    out.workers = r.try_get("", "workers")?;
    out.hours_e4 = r.try_get("", "hours_e4")?;
    out.blockers = text(&r, "blockers")?;
    out.inspection_concern = text(&r, "inspection_concern")?;
    out.materials_concern = text(&r, "materials_concern")?;
    out.notes = text(&r, "notes")?;
    out.return_reason = text(&r, "return_reason")?;
    out.submitted_by = r.try_get("", "submitted_by")?;
    out.submitted_by_name = r.try_get("", "submitted_by_name")?;
    out.submitted_at = r.try_get("", "submitted_at")?;
    out.verified_by_name = r.try_get("", "verified_by_name")?;
    out.verified_at = r.try_get("", "verified_at")?;
    out.version = r.try_get("", "version")?;
    Ok(out)
}

/// The day's report, made as an empty draft when missing, locked: (id, state, version).
pub async fn ensure_report<C: ConnectionTrait>(db: &C, work_item_id: Uuid, date: NaiveDate, by: Uuid) -> AppResult<(Uuid, ReportState, i32)> {
    db.execute(st(
        "INSERT INTO cp_daily_reports (work_item_id, work_date, created_by) VALUES ($1, $2, $3) ON CONFLICT (work_item_id, work_date) DO NOTHING",
        vec![work_item_id.into(), date.into(), by.into()],
    ))
    .await?;
    locked_report(db, work_item_id, date).await?.ok_or_else(|| AppError::not_found("report"))
}

pub async fn locked_report<C: ConnectionTrait>(db: &C, work_item_id: Uuid, date: NaiveDate) -> AppResult<Option<(Uuid, ReportState, i32)>> {
    let Some(r) = db
        .query_one(st("SELECT id, state, version FROM cp_daily_reports WHERE work_item_id = $1 AND work_date = $2 FOR UPDATE", vec![work_item_id.into(), date.into()]))
        .await?
    else {
        return Ok(None);
    };
    Ok(Some((r.try_get("", "id")?, try_dec(&text(&r, "state")?).ok_or_else(|| convert::unreadable("report"))?, r.try_get("", "version")?)))
}

/// Switches how `work_item_id` counts its progress (the caller locked the project and audits it).
/// To activities: each phase with planned activities stops counting its milestone (archived, so the phase
/// is its activities alone); phases without any keep it. Back to phases: the milestones return.
pub async fn set_mode<C: ConnectionTrait>(db: &C, work_item_id: Uuid, mode: ProgressMode) -> AppResult<u8> {
    let archive = match mode {
        ProgressMode::Activities => {
            "UPDATE cp_activities m SET archived_at = now() WHERE m.work_item_id = $1 AND m.source = 'Phase' AND m.archived_at IS NULL
               AND EXISTS (SELECT 1 FROM cp_activities a WHERE a.phase_id = m.phase_id AND a.source = 'Plan' AND a.archived_at IS NULL)"
        }
        ProgressMode::Phases => "UPDATE cp_activities SET archived_at = NULL WHERE work_item_id = $1 AND source = 'Phase' AND archived_at IS NOT NULL",
    };
    db.execute(st(archive, vec![work_item_id.into()])).await?;
    db.execute(st("UPDATE work_items SET progress_mode = $2 WHERE id = $1", vec![work_item_id.into(), enc(&mode).into()])).await?;
    crate::services::construction::recalc(db, work_item_id).await
}

// ------------------------------------------------------------------ publications

/// What a publication freezes for `item` over `start..=end`: verified figures only, no names, no prices.
pub async fn snapshot<C: ConnectionTrait>(db: &C, item: &work_item::Model, start: NaiveDate, end: NaiveDate) -> AppResult<Snapshot> {
    let zone = SpatialAreas::find_by_id(item.area_id).one(db).await?.map(|a| a.name).unwrap_or_default();
    let phases = db
        .query_all(st("SELECT phase_name, weight_percentage, is_completed FROM project_phases WHERE work_item_id = $1 ORDER BY order_index", vec![item.id.into()]))
        .await?
        .iter()
        .map(|p| Ok(SnapshotPhase { name: text(p, "phase_name")?, weight_percentage: p.try_get::<i32>("", "weight_percentage")?.clamp(0, 100) as u8, completed: p.try_get("", "is_completed")? }))
        .collect::<AppResult<Vec<_>>>()?;
    let days = db
        .query_all(st(
            "SELECT r.work_date, r.day_kind, r.state, r.workers, r.hours_e4, r.blockers, (o.late_at IS NOT NULL) AS late
             FROM cp_daily_reports r LEFT JOIN cp_obligations o ON o.work_item_id = r.work_item_id AND o.work_date = r.work_date
             WHERE r.work_item_id = $1 AND r.work_date BETWEEN $2 AND $3 AND r.state IN ('Submitted','Verified') ORDER BY r.work_date",
            vec![item.id.into(), start.into(), end.into()],
        ))
        .await?
        .iter()
        .map(|d| {
            Ok(SnapshotDay {
                work_date: d.try_get("", "work_date")?,
                day_kind: try_dec(&text(d, "day_kind")?).unwrap_or_default(),
                state: try_dec(&text(d, "state")?).unwrap_or_default(),
                workers: d.try_get("", "workers")?,
                hours_e4: d.try_get("", "hours_e4")?,
                blockers: text(d, "blockers")?,
                late: d.try_get::<Option<bool>>("", "late")?.unwrap_or(false),
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let missing_days = db
        .query_all(st(
            "SELECT o.work_date FROM cp_obligations o WHERE o.work_item_id = $1 AND o.work_date BETWEEN $2 AND $3
               AND NOT EXISTS (SELECT 1 FROM cp_daily_reports r WHERE r.work_item_id = o.work_item_id AND r.work_date = o.work_date AND r.state IN ('Submitted','Verified'))
             ORDER BY o.work_date",
            vec![item.id.into(), start.into(), end.into()],
        ))
        .await?
        .iter()
        .map(|d| Ok(d.try_get("", "work_date")?))
        .collect::<AppResult<Vec<NaiveDate>>>()?;
    let qty = |r: &QueryResult| -> AppResult<SnapshotQty> {
        Ok(SnapshotQty { code: text(r, "code")?, name: text(r, "name")?, unit: text(r, "unit")?, qty: Qty(r.try_get("", "q")?), planned: Qty(r.try_get("", "planned_qty_e4")?) })
    };
    let done = db
        .query_all(st(
            "SELECT a.code, a.name, a.unit, a.planned_qty_e4, SUM(c.qty_e4)::bigint AS q
             FROM cp_accomplishments c JOIN cp_activities a ON a.id = c.activity_id
             WHERE c.work_item_id = $1 AND c.work_date BETWEEN $2 AND $3 AND c.state IN ('Verified','Accepted')
             GROUP BY a.id ORDER BY a.order_index, a.code",
            vec![item.id.into(), start.into(), end.into()],
        ))
        .await?
        .iter()
        .map(qty)
        .collect::<AppResult<Vec<_>>>()?;
    let sum = "COALESCE(SUM(c.qty_e4) FILTER (WHERE c.state IN ('Verified','Accepted')), 0)";
    let cumulative = |having: String, order: &str, limit: &str| {
        format!(
            "SELECT a.code, a.name, a.unit, a.planned_qty_e4, {sum}::bigint AS q, MAX(c.verified_at) AS last
             FROM cp_activities a JOIN cp_accomplishments c ON c.activity_id = a.id
             WHERE a.work_item_id = $1 AND a.source = 'Plan' AND a.archived_at IS NULL
             GROUP BY a.id HAVING {having} ORDER BY {order} {limit}"
        )
    };
    let completed = db
        .query_all(st(&cumulative(format!("{sum} >= a.planned_qty_e4"), "last DESC NULLS LAST", "LIMIT 3"), vec![item.id.into()]))
        .await?
        .iter()
        .map(qty)
        .collect::<AppResult<Vec<_>>>()?;
    let ongoing = db
        .query_all(st(&cumulative(format!("{sum} > 0 AND {sum} < a.planned_qty_e4"), "a.order_index, a.code", ""), vec![item.id.into()]))
        .await?
        .iter()
        .map(qty)
        .collect::<AppResult<Vec<_>>>()?;
    Ok(Snapshot {
        title: item.title.clone(),
        category: item.category.as_deref().and_then(try_dec).unwrap_or_default(),
        zone,
        mode: try_dec(&item.progress_mode).unwrap_or_default(),
        progress: item.calculated_progress.clamp(0, 100) as u8,
        verified_e4: item.verified_progress_e4 as i64,
        accepted_e4: item.accepted_progress_e4 as i64,
        phases,
        days,
        done,
        completed,
        ongoing,
        missing_days,
    })
}

pub const PUBLICATION_SELECT: &str = "
    SELECT p.id, p.work_item_id, p.period, p.period_start, p.period_end, p.revision, p.supersedes, p.calc_version, p.baseline_version,
           p.automatic, p.published_at, p.snapshot, u.name AS published_by_name
    FROM cp_publications p LEFT JOIN users u ON u.id = p.published_by";

pub fn publication(r: &QueryResult) -> AppResult<Publication> {
    Ok(Publication {
        id: r.try_get("", "id")?,
        work_item_id: r.try_get("", "work_item_id")?,
        period: try_dec(&text(r, "period")?).ok_or_else(|| convert::unreadable("publication"))?,
        period_start: r.try_get("", "period_start")?,
        period_end: r.try_get("", "period_end")?,
        revision: r.try_get("", "revision")?,
        supersedes: r.try_get("", "supersedes")?,
        calc_version: r.try_get("", "calc_version")?,
        baseline_version: r.try_get("", "baseline_version")?,
        automatic: r.try_get("", "automatic")?,
        published_by_name: r.try_get("", "published_by_name")?,
        published_at: r.try_get("", "published_at")?,
        snapshot: serde_json::from_value(r.try_get("", "snapshot")?).map_err(|_| convert::unreadable("publication"))?,
    })
}

/// Publishes `period` containing `day` for `item`: always a new revision, superseding the last one.
/// `by: None` is the automatic daily publication.
pub async fn publish<C: ConnectionTrait>(db: &C, item: &work_item::Model, period: Period, day: NaiveDate, by: Option<Uuid>) -> AppResult<Publication> {
    let (start, end) = period.range(day);
    // One publication of a period at a time, so two can't take the same revision.
    db.execute(st("SELECT pg_advisory_xact_lock(hashtext('cp_publications:' || $1))", vec![format!("{}:{}:{start}", item.id, enc(&period)).into()])).await?;
    let last = db
        .query_one(st(
            "SELECT id, revision FROM cp_publications WHERE work_item_id = $1 AND period = $2 AND period_start = $3 ORDER BY revision DESC LIMIT 1",
            vec![item.id.into(), enc(&period).into(), start.into()],
        ))
        .await?;
    let (supersedes, revision): (Option<Uuid>, i32) = match &last {
        Some(r) => (Some(r.try_get("", "id")?), r.try_get::<i32>("", "revision")? + 1),
        None => (None, 1),
    };
    let snap = snapshot(db, item, start, end).await?;
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO cp_publications (work_item_id, period, period_start, period_end, revision, supersedes, calc_version, snapshot, automatic, published_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
            vec![
                item.id.into(),
                enc(&period).into(),
                start.into(),
                end.into(),
                revision.into(),
                supersedes.into(),
                CALC_VERSION.into(),
                serde_json::to_value(&snap).map_err(|_| AppError::bad("That snapshot can't be saved."))?.into(),
                by.is_none().into(),
                by.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("publication"))?
        .try_get("", "id")?;
    if let Some(actor) = by {
        let summary = format!("{} report from {start}, revision {revision}", period.label());
        audit(db, actor, Some(item.id), "publication", Some(id), "published", summary, "", None, Some(json!({ "period": period, "start": start, "revision": revision }))).await?;
    }
    let row = db.query_one(st(&format!("{PUBLICATION_SELECT} WHERE p.id = $1"), vec![id.into()])).await?.ok_or_else(|| AppError::not_found("publication"))?;
    publication(&row)
}

// ------------------------------------------------------------------ alerts

/// The team members of `work_item_id` at `min` or above who hold `grant` (personal notices only:
/// construction progress is off by default, so nothing goes to a whole role).
pub async fn team_to_tell<C: ConnectionTrait>(db: &C, work_item_id: Uuid, min: ProjectRole, grant: shared::Permission) -> AppResult<Vec<User>> {
    let rows = db.query_all(st("SELECT user_id, role FROM cp_project_members WHERE work_item_id = $1", vec![work_item_id.into()])).await?;
    let mut out = Vec::new();
    for r in rows {
        let role: Option<ProjectRole> = try_dec(&text(&r, "role")?);
        if role.is_none_or(|x| x < min) {
            continue;
        }
        let Some(u) = Users::find_by_id(r.try_get::<Uuid>("", "user_id")?).one(db).await? else { continue };
        if let Some(u) = convert::user(u) {
            if u.is_active && u.can(grant) {
                out.push(u);
            }
        }
    }
    Ok(out)
}

pub(crate) async fn tell<C: ConnectionTrait>(db: &C, work_item_id: Uuid, min: ProjectRole, grant: shared::Permission, title: String, body: String) -> AppResult<()> {
    for u in team_to_tell(db, work_item_id, min, grant).await? {
        crate::services::personal_notice(db, &u, title.clone(), body.clone()).await?;
    }
    Ok(())
}

/// A blocked day was sent: the project's verifiers hear about it.
pub async fn tell_blocked<C: ConnectionTrait>(db: &C, item: &work_item::Model, date: NaiveDate, blockers: &str) -> AppResult<()> {
    tell(db, item.id, ProjectRole::Supervisor, shared::Permission::VerifyAccomplishments, format!("{}: blocked on {date}", item.title), blockers.to_string()).await
}

// ------------------------------------------------------------------ the sweep

const SWEPT: &str = "w.stream = 'CapitalProject' AND w.progress_mode = 'Activities' AND w.status = 'InProgress'";

/// Runs every scheduler tick; safe to repeat and to run late. Returns whether anything changed.
/// 1. Today's obligation for each project in progress counted by activities, due at its submission time.
/// 2. Obligations met by a report already sent.
/// 3. Obligations past due and unmet become late (once; never cleared) and the team is told.
/// 4. Yesterday's and today's daily report is published automatically once its publication time has
///    passed, if nobody published it yet.
pub async fn sweep<C: ConnectionTrait>(db: &C, now: DateTime<Utc>) -> AppResult<bool> {
    let today = today(now);
    let made = db
        .execute(st(
            &format!(
                "INSERT INTO cp_obligations (work_item_id, work_date, due_at)
                 SELECT w.id, $1::date, ($1::date + w.report_submit_by) AT TIME ZONE 'Asia/Manila' FROM work_items w WHERE {SWEPT}
                 ON CONFLICT (work_item_id, work_date) DO NOTHING"
            ),
            vec![today.into()],
        ))
        .await?
        .rows_affected();
    let met = db
        .execute(st(
            "UPDATE cp_obligations o SET met_at = r.submitted_at FROM cp_daily_reports r
             WHERE o.met_at IS NULL AND r.work_item_id = o.work_item_id AND r.work_date = o.work_date AND r.submitted_at IS NOT NULL",
            vec![],
        ))
        .await?
        .rows_affected();
    let late = db
        .query_all(st(
            "UPDATE cp_obligations SET late_at = $1 WHERE met_at IS NULL AND late_at IS NULL AND due_at < $1 RETURNING work_item_id, work_date",
            vec![now.into()],
        ))
        .await?;
    for r in &late {
        let id: Uuid = r.try_get("", "work_item_id")?;
        let date: NaiveDate = r.try_get("", "work_date")?;
        if let Some(item) = WorkItems::find_by_id(id).one(db).await? {
            let body = format!("The daily update for {date} wasn't sent by its deadline. It can still be sent; it stays marked late.");
            tell(db, id, ProjectRole::Encoder, shared::Permission::RecordDailyProgress, format!("{}: daily update late", item.title), body).await?;
        }
    }
    let mut published = 0;
    for day in [today - Duration::days(1), today] {
        let due = db
            .query_all(st(
                &format!(
                    "SELECT w.id FROM work_items w WHERE {SWEPT} AND ($1::date + w.report_publish_at) AT TIME ZONE 'Asia/Manila' <= $2
                       AND NOT EXISTS (SELECT 1 FROM cp_publications p WHERE p.work_item_id = w.id AND p.period = 'Daily' AND p.period_start = $1)"
                ),
                vec![day.into(), now.into()],
            ))
            .await?;
        for r in due {
            if let Some(item) = WorkItems::find_by_id(r.try_get::<Uuid>("", "id")?).one(db).await? {
                publish(db, &item, Period::Daily, day, None).await?;
                published += 1;
            }
        }
    }
    Ok(made + met > 0 || !late.is_empty() || published > 0)
}

#[cfg(test)]
#[path = "construction_daily_tests.rs"]
mod tests;
