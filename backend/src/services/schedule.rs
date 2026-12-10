//! Construction schedule and controls (Phase 30 / B5): the project calendar, the critical path over the
//! scheduled activities, baselines, forecasts, health, the sign-off gate and the alert sweep. The routes
//! (`routes::construction_schedule`) do the permission and team checks; the arithmetic is `shared::schedule`.
//!
//! - Activities without a duration are unscheduled: they are listed but take no part in the critical path,
//!   so a project counted by phases (milestones without dates) shows an empty schedule, never an error.
//! - The alert sweep only looks at projects in progress that have a scheduled activity, an inspection, a
//!   deficiency or a live alert, so migrating an estate full of undated projects raises nothing.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, EntityTrait, QueryResult};
use shared::construction::{ProjectRole, Rollup};
use shared::materials::Readiness;
use shared::money::Qty;
use shared::schedule::*;
use shared::Permission;
use uuid::Uuid;

use crate::convert::{self, try_dec};
use crate::entities::{prelude::*, work_item};
use crate::error::{AppError, AppResult};
use crate::services::construction::{self as cons, st};

fn text(r: &QueryResult, c: &str) -> AppResult<String> {
    Ok(r.try_get::<String>("", c)?)
}

fn dec<T: serde::de::DeserializeOwned>(r: &QueryResult, c: &str, what: &str) -> AppResult<T> {
    try_dec(&text(r, c)?).ok_or_else(|| convert::unreadable(what))
}

pub fn bad(e: ScheduleError) -> AppError {
    AppError::bad(e.to_string())
}

// ------------------------------------------------------------------ calendar

/// The project's calendar (Monday to Saturday until one is saved), its holidays and the estate-wide ones.
pub async fn calendar<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<(WorkCalendar, CalendarInfo, Vec<Holiday>)> {
    let info = match db.query_one(st("SELECT weekdays, version FROM cp_calendars WHERE work_item_id = $1", vec![work_item_id.into()])).await? {
        Some(r) => CalendarInfo { saved: true, weekdays: r.try_get("", "weekdays")?, version: r.try_get("", "version")? },
        None => CalendarInfo { saved: false, weekdays: MON_TO_SAT, version: 0 },
    };
    let holidays = db
        .query_all(st(
            "SELECT id, day, name, work_item_id IS NULL AS estate_wide FROM cp_holidays WHERE work_item_id IS NULL OR work_item_id = $1 ORDER BY day",
            vec![work_item_id.into()],
        ))
        .await?
        .iter()
        .map(|r| Ok(Holiday { id: r.try_get("", "id")?, day: r.try_get("", "day")?, name: text(r, "name")?, estate_wide: r.try_get("", "estate_wide")? }))
        .collect::<AppResult<Vec<_>>>()?;
    let cal = WorkCalendar::new(info.weekdays, holidays.iter().map(|h| h.day)).map_err(bad)?;
    Ok((cal, info, holidays))
}

// ------------------------------------------------------------------ the plan

/// An activity with its schedule fields and progress.
struct Act {
    id: Uuid,
    code: String,
    name: String,
    phase_name: String,
    duration: Option<i32>,
    start: Option<NaiveDate>,
    wait: i32,
    version: i32,
    planned: Qty,
    physical: Qty,
}

impl Act {
    fn done(&self) -> bool {
        self.planned.0 > 0 && self.physical.0 >= self.planned.0
    }
    fn percent(&self) -> u8 {
        if self.planned.0 <= 0 { 0 } else { (self.physical.0.clamp(0, self.planned.0) * 100 / self.planned.0) as u8 }
    }
}

async fn acts<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<Act>> {
    let phases: HashMap<Uuid, String> = cons::phases_of(db, work_item_id).await?.into_iter().map(|p| (p.id, p.phase_name)).collect();
    let extra: HashMap<Uuid, (Option<i32>, Option<NaiveDate>, i32)> = db
        .query_all(st("SELECT id, duration_days, planned_start, wait_days FROM cp_activities WHERE work_item_id = $1", vec![work_item_id.into()]))
        .await?
        .iter()
        .map(|r| Ok((r.try_get("", "id")?, (r.try_get("", "duration_days")?, r.try_get("", "planned_start")?, r.try_get("", "wait_days")?))))
        .collect::<AppResult<_>>()?;
    Ok(cons::activities(db, work_item_id, None)
        .await?
        .into_iter()
        .filter(|a| !a.archived)
        .map(|a| {
            let (duration, start, wait) = extra.get(&a.id).copied().unwrap_or((None, None, 0));
            Act {
                phase_name: phases.get(&a.phase_id).cloned().unwrap_or_default(),
                id: a.id,
                code: a.code,
                name: a.name,
                duration,
                start,
                wait,
                version: a.version,
                planned: a.planned,
                physical: a.physical,
            }
        })
        .collect())
}

async fn links<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<Dependency>> {
    db.query_all(st(
        "SELECT d.id, d.pred_id, d.succ_id, d.lag_days, p.code AS pred_code, s.code AS succ_code
         FROM cp_dependencies d JOIN cp_activities p ON p.id = d.pred_id JOIN cp_activities s ON s.id = d.succ_id
         WHERE d.work_item_id = $1 AND p.archived_at IS NULL AND s.archived_at IS NULL ORDER BY p.order_index, s.order_index",
        vec![work_item_id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        Ok(Dependency {
            id: r.try_get("", "id")?,
            pred_id: r.try_get("", "pred_id")?,
            succ_id: r.try_get("", "succ_id")?,
            pred_code: text(r, "pred_code")?,
            succ_code: text(r, "succ_code")?,
            lag_days: r.try_get("", "lag_days")?,
        })
    })
    .collect()
}

fn cpm_links(deps: &[Dependency]) -> Vec<CpmLink> {
    deps.iter().map(|d| CpmLink { pred: d.pred_id, succ: d.succ_id, lag: d.lag_days as i64 }).collect()
}

/// The plan start: the earliest planned start of a scheduled activity, else today.
fn plan_start(acts: &[Act], today: NaiveDate) -> NaiveDate {
    acts.iter().filter(|a| a.duration.is_some()).filter_map(|a| a.start).min().unwrap_or(today)
}

/// The critical path over the scheduled activities (those with a duration).
fn plan_cpm(cal: &WorkCalendar, acts: &[Act], deps: &[Dependency], start: NaiveDate) -> Result<Cpm, ScheduleError> {
    let tasks: Vec<CpmTask> = acts
        .iter()
        .filter_map(|a| a.duration.map(|d| CpmTask { id: a.id, duration: d as i64, wait: a.wait as i64, not_before: a.start }))
        .collect();
    cpm(cal, start, &tasks, &cpm_links(deps))
}

/// Verified quantity per activity and work day.
async fn verified_daily<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<(Uuid, NaiveDate, i64)>> {
    db.query_all(st(
        "SELECT activity_id, work_date, SUM(qty_e4)::bigint AS q FROM cp_accomplishments
         WHERE work_item_id = $1 AND state IN ('Verified', 'Accepted') GROUP BY activity_id, work_date HAVING SUM(qty_e4) > 0",
        vec![work_item_id.into()],
    ))
    .await?
    .iter()
    .map(|r| Ok((r.try_get("", "activity_id")?, r.try_get("", "work_date")?, r.try_get("", "q")?)))
    .collect()
}

/// The forecast finish: the remaining work rescheduled from today (activities in progress by their verified
/// rate), the finished ones left out.
fn forecast(cal: &WorkCalendar, acts: &[Act], deps: &[Dependency], start: NaiveDate, today: NaiveDate, daily: &[(Uuid, NaiveDate, i64)]) -> Forecast {
    let verified_days = daily.iter().map(|d| d.1).collect::<HashSet<_>>().len();
    let conditional = verified_days < MIN_VERIFIED_DAYS;
    let tasks: Vec<CpmTask> = acts
        .iter()
        .filter(|a| !a.done())
        .filter_map(|a| {
            let d = a.duration? as i64;
            if a.physical.0 > 0 {
                let rates: Vec<i64> = daily.iter().filter(|x| x.0 == a.id).map(|x| x.2).collect();
                Some(CpmTask { id: a.id, duration: remaining_days(a.planned, a.physical, d, &rates).max(1), wait: a.wait as i64, not_before: None })
            } else {
                Some(CpmTask { id: a.id, duration: d, wait: a.wait as i64, not_before: a.start })
            }
        })
        .collect();
    if tasks.is_empty() {
        return Forecast { finish: None, conditional, verified_days };
    }
    let finish = cpm(cal, start.max(today), &tasks, &cpm_links(deps)).ok().map(|c| c.finish);
    Forecast { finish, conditional, verified_days }
}

// ------------------------------------------------------------------ baselines

pub const BASELINE_SELECT: &str = "
    SELECT b.id, b.kind, b.finish, b.entries, b.captured_at, u.name AS captured_by_name, v.title AS variation_title
    FROM cp_baselines b JOIN users u ON u.id = b.captured_by LEFT JOIN cp_variations v ON v.id = b.variation_id";

fn baseline(r: &QueryResult) -> AppResult<(Baseline, Vec<BaselineEntry>)> {
    let entries: serde_json::Value = r.try_get("", "entries")?;
    Ok((
        Baseline {
            id: r.try_get("", "id")?,
            kind: dec(r, "kind", "baseline")?,
            finish: r.try_get("", "finish")?,
            captured_by_name: text(r, "captured_by_name")?,
            captured_at: r.try_get("", "captured_at")?,
            variation_title: r.try_get("", "variation_title")?,
        },
        serde_json::from_value(entries).map_err(|_| convert::unreadable("baseline"))?,
    ))
}

/// Captures the current plan as a baseline (Original, or Revised from an approved variation). Needs at
/// least one scheduled activity and a plan without loops.
pub async fn capture_baseline<C: ConnectionTrait>(db: &C, item: &work_item::Model, user_id: Uuid, variation_id: Option<Uuid>, today: NaiveDate) -> AppResult<Uuid> {
    let (cal, _, _) = calendar(db, item.id).await?;
    let acts = acts(db, item.id).await?;
    let deps = links(db, item.id).await?;
    if !acts.iter().any(|a| a.duration.is_some()) {
        return Err(AppError::bad("Give at least one activity a duration before capturing a baseline."));
    }
    let plan = plan_cpm(&cal, &acts, &deps, plan_start(&acts, today)).map_err(bad)?;
    let entries: Vec<BaselineEntry> = acts
        .iter()
        .filter_map(|a| plan.dates.get(&a.id).map(|d| BaselineEntry { activity_id: a.id, code: a.code.clone(), start: d.early_start, finish: d.early_finish }))
        .collect();
    let kind = if variation_id.is_some() { BaselineKind::Revised } else { BaselineKind::Original };
    let row = db
        .query_one(st(
            "INSERT INTO cp_baselines (work_item_id, kind, variation_id, finish, entries, captured_by) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            vec![
                item.id.into(),
                convert::enc(&kind).into(),
                variation_id.into(),
                plan.finish.into(),
                serde_json::to_value(&entries).map_err(|_| AppError::bad("baseline"))?.into(),
                user_id.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("baseline"))?;
    Ok(row.try_get("", "id")?)
}

// ------------------------------------------------------------------ the page

const VARIATION_SELECT: &str = "
    SELECT v.id, v.title, v.reason, v.changes, v.state, v.requested_by, ru.name AS requested_by_name, du.name AS decided_by_name,
           v.decision_note, v.requested_at
    FROM cp_variations v JOIN users ru ON ru.id = v.requested_by LEFT JOIN users du ON du.id = v.decided_by";

pub fn variation(r: &QueryResult) -> AppResult<Variation> {
    let changes: serde_json::Value = r.try_get("", "changes")?;
    Ok(Variation {
        id: r.try_get("", "id")?,
        title: text(r, "title")?,
        reason: text(r, "reason")?,
        changes: serde_json::from_value(changes).map_err(|_| convert::unreadable("variation"))?,
        state: dec(r, "state", "variation")?,
        requested_by: r.try_get("", "requested_by")?,
        requested_by_name: text(r, "requested_by_name")?,
        decided_by_name: r.try_get("", "decided_by_name")?,
        decision_note: text(r, "decision_note")?,
        requested_at: r.try_get("", "requested_at")?,
    })
}

pub async fn one_variation<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<Variation> {
    let r = db.query_one(st(&format!("{VARIATION_SELECT} WHERE v.id = $1"), vec![id.into()])).await?.ok_or_else(|| AppError::not_found("variation"))?;
    variation(&r)
}

async fn inspections<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<Inspection>> {
    db.query_all(st(
        "SELECT i.id, i.activity_id, a.code AS activity_code, i.title, i.state, i.requested_by, ru.name AS requested_by_name,
                du.name AS decided_by_name, i.note, i.requested_at
         FROM cp_inspections i JOIN users ru ON ru.id = i.requested_by LEFT JOIN users du ON du.id = i.decided_by
         LEFT JOIN cp_activities a ON a.id = i.activity_id
         WHERE i.work_item_id = $1 ORDER BY i.requested_at DESC",
        vec![work_item_id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        Ok(Inspection {
            id: r.try_get("", "id")?,
            activity_id: r.try_get("", "activity_id")?,
            activity_code: r.try_get("", "activity_code")?,
            title: text(r, "title")?,
            state: dec(r, "state", "inspection")?,
            requested_by: r.try_get("", "requested_by")?,
            requested_by_name: text(r, "requested_by_name")?,
            decided_by_name: r.try_get("", "decided_by_name")?,
            note: text(r, "note")?,
            requested_at: r.try_get("", "requested_at")?,
        })
    })
    .collect()
}

async fn deficiencies<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<Deficiency>> {
    db.query_all(st(
        "SELECT d.id, d.inspection_id, a.code AS activity_code, d.description, d.state, d.fixed_by, fu.name AS fixed_by_name,
                vu.name AS verified_by_name, d.note, d.raised_at, d.version
         FROM cp_deficiencies d LEFT JOIN users fu ON fu.id = d.fixed_by LEFT JOIN users vu ON vu.id = d.verified_by
         LEFT JOIN cp_activities a ON a.id = d.activity_id
         WHERE d.work_item_id = $1 ORDER BY (d.state = 'Verified'), d.raised_at DESC",
        vec![work_item_id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        Ok(Deficiency {
            id: r.try_get("", "id")?,
            inspection_id: r.try_get("", "inspection_id")?,
            activity_code: r.try_get("", "activity_code")?,
            description: text(r, "description")?,
            state: dec(r, "state", "deficiency")?,
            fixed_by: r.try_get("", "fixed_by")?,
            fixed_by_name: r.try_get("", "fixed_by_name")?,
            verified_by_name: r.try_get("", "verified_by_name")?,
            note: text(r, "note")?,
            raised_at: r.try_get("", "raised_at")?,
            version: r.try_get("", "version")?,
        })
    })
    .collect()
}

/// Worker names, from the sealed profiles (the table's own name column is blank): id → (name, archived).
pub async fn worker_names<C: ConnectionTrait>(db: &C) -> AppResult<HashMap<Uuid, (String, bool)>> {
    Ok(crate::services::workforce::list_people(db).await?.iter().map(|p| p.worker()).map(|w| (w.id, (w.name, w.archived))).collect())
}

async fn assignments<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<CrewAssignment>> {
    let rows = db
        .query_all(st(
            "SELECT c.id, c.activity_id, a.code AS activity_code, c.worker_id, c.day FROM cp_assignments c JOIN cp_activities a ON a.id = c.activity_id
             WHERE c.work_item_id = $1 ORDER BY c.day, a.order_index",
            vec![work_item_id.into()],
        ))
        .await?;
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let names = worker_names(db).await?;
    rows.iter()
        .map(|r| {
            let worker_id: Uuid = r.try_get("", "worker_id")?;
            Ok(CrewAssignment {
                id: r.try_get("", "id")?,
                activity_id: r.try_get("", "activity_id")?,
                activity_code: text(r, "activity_code")?,
                worker_name: names.get(&worker_id).map(|n| n.0.clone()).unwrap_or_else(|| "No longer listed".into()),
                worker_id,
                day: r.try_get("", "day")?,
            })
        })
        .collect()
}

async fn bookings<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<EquipmentBooking>> {
    db.query_all(st(
        "SELECT b.id, b.activity_id, a.code AS activity_code, b.asset_id, s.name AS asset_name, b.starts_on, b.ends_on
         FROM cp_equipment_bookings b JOIN assets s ON s.id = b.asset_id LEFT JOIN cp_activities a ON a.id = b.activity_id
         WHERE b.work_item_id = $1 ORDER BY b.starts_on",
        vec![work_item_id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        Ok(EquipmentBooking {
            id: r.try_get("", "id")?,
            activity_id: r.try_get("", "activity_id")?,
            activity_code: r.try_get("", "activity_code")?,
            asset_id: r.try_get("", "asset_id")?,
            asset_name: text(r, "asset_name")?,
            starts_on: r.try_get("", "starts_on")?,
            ends_on: r.try_get("", "ends_on")?,
        })
    })
    .collect()
}

async fn alerts<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<ScheduleAlert>> {
    db.query_all(st(
        "SELECT l.id, l.rule, l.severity, l.state, l.message, l.due_on, l.escalated_at IS NOT NULL AS escalated, l.raised_at, u.name AS ack_name, l.note
         FROM cp_alerts l LEFT JOIN users u ON u.id = l.acknowledged_by
         WHERE l.work_item_id = $1 AND (l.state <> 'Resolved' OR l.resolved_at > now() - interval '14 days')
         ORDER BY (l.state = 'Resolved'), l.severity = 'Critical' DESC, l.raised_at DESC",
        vec![work_item_id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        Ok(ScheduleAlert {
            id: r.try_get("", "id")?,
            rule: text(r, "rule")?,
            severity: dec(r, "severity", "alert")?,
            state: dec(r, "state", "alert")?,
            message: text(r, "message")?,
            due_on: r.try_get("", "due_on")?,
            escalated: r.try_get("", "escalated")?,
            raised_at: r.try_get("", "raised_at")?,
            acknowledged_by_name: r.try_get("", "ack_name")?,
            note: text(r, "note")?,
        })
    })
    .collect()
}

async fn count<C: ConnectionTrait>(db: &C, sql: &str, id: Uuid) -> AppResult<i64> {
    Ok(db.query_one(st(sql, vec![id.into()])).await?.map(|r| r.try_get::<i64>("", "n")).transpose()?.unwrap_or(0))
}

/// Failed inspections with no later pass for the same activity (or the same project-wide check).
const FAILED_UNPASSED: &str = "
    SELECT count(*)::bigint AS n FROM cp_inspections f WHERE f.work_item_id = $1 AND f.state = 'Failed'
      AND NOT EXISTS (SELECT 1 FROM cp_inspections p WHERE p.work_item_id = f.work_item_id AND p.state = 'Passed'
                      AND p.activity_id IS NOT DISTINCT FROM f.activity_id AND p.decided_at > f.decided_at)";

/// The planned percentage by today along the latest baseline: each activity's planned share done so far,
/// through the same roll-up as the actual percentage.
async fn planned_percent<C: ConnectionTrait>(db: &C, item: &work_item::Model, cal: &WorkCalendar, entries: &[BaselineEntry], today: NaiveDate) -> AppResult<u8> {
    let phases = cons::phases_of(db, item.id).await?.into_iter().map(|p| shared::ProjectPhase { is_completed: false, ..p }).collect::<Vec<_>>();
    let by_id: HashMap<Uuid, &BaselineEntry> = entries.iter().map(|e| (e.activity_id, e)).collect();
    let acts: Vec<shared::construction::Activity> = cons::activities(db, item.id, None)
        .await?
        .into_iter()
        .map(|mut a| {
            let (done, total) = by_id.get(&a.id).map_or((0, 1), |e| {
                let total = (cal.between(e.start, e.finish) + 1).max(1);
                (cal.between(e.start, today.min(e.finish + Duration::days(1))).clamp(0, total), total)
            });
            let q = Qty(a.planned.0 * done / total);
            (a.physical, a.verified, a.accepted) = (q, q, Qty(0));
            a
        })
        .collect();
    let r: Rollup = shared::construction::rollup(&cons::rollup_input(&phases, &acts)).unwrap_or(Rollup { physical_e4: 0, verified_e4: 0, accepted_e4: 0 });
    Ok((r.physical_e4 / shared::construction::E4).clamp(0, 100) as u8)
}

/// `GET /api/construction/projects/{id}/schedule`
pub async fn load<C: ConnectionTrait>(db: &C, item: &work_item::Model, now: DateTime<Utc>) -> AppResult<ProjectSchedule> {
    let today = crate::services::construction_daily::today(now);
    let (cal, calendar_info, holidays) = calendar(db, item.id).await?;
    let acts = acts(db, item.id).await?;
    let deps = links(db, item.id).await?;
    let start = plan_start(&acts, today);
    let scheduled = acts.iter().any(|a| a.duration.is_some());
    let (plan, problem) = match plan_cpm(&cal, &acts, &deps, start) {
        Ok(p) => (Some(p), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let rows = db.query_all(st(&format!("{BASELINE_SELECT} WHERE b.work_item_id = $1 ORDER BY b.captured_at DESC"), vec![item.id.into()])).await?;
    let mut baselines = vec![];
    let mut latest_entries = vec![];
    for (i, r) in rows.iter().enumerate() {
        let (b, e) = baseline(r)?;
        if i == 0 {
            latest_entries = e;
        }
        baselines.push(b);
    }
    let base_by_id: HashMap<Uuid, &BaselineEntry> = latest_entries.iter().map(|e| (e.activity_id, e)).collect();
    let daily = verified_daily(db, item.id).await?;
    let forecast = if problem.is_none() { forecast(&cal, &acts, &deps, start, today, &daily) } else { Forecast { finish: None, conditional: true, verified_days: 0 } };
    let activities: Vec<ScheduledActivity> = acts
        .iter()
        .map(|a| {
            let dates = plan.as_ref().and_then(|p| p.dates.get(&a.id).cloned());
            let base = base_by_id.get(&a.id);
            ScheduledActivity {
                id: a.id,
                code: a.code.clone(),
                name: a.name.clone(),
                phase_name: a.phase_name.clone(),
                duration_days: a.duration,
                planned_start: a.start,
                wait_days: a.wait,
                version: a.version,
                percent: a.percent(),
                done: a.done(),
                variance_days: match (&dates, base) {
                    (Some(d), Some(b)) => Some(cal.between(b.finish, d.early_finish)),
                    _ => None,
                },
                baseline_start: base.map(|b| b.start),
                baseline_finish: base.map(|b| b.finish),
                dates,
            }
        })
        .collect();
    let next_three = match &plan {
        Some(p) => {
            let tasks: Vec<(Uuid, bool, NaiveDate, String)> =
                acts.iter().filter_map(|a| p.dates.get(&a.id).map(|d| (a.id, a.done(), d.early_start, a.code.clone()))).collect();
            next_eligible(&tasks, &cpm_links(&deps), 3)
        }
        None => vec![],
    };
    let planned_percent = match baselines.first() {
        Some(_) => Some(planned_percent(db, item, &cal, &latest_entries, today).await?),
        None => None,
    };

    // Health, one dimension at a time (never blended).
    let mut health = vec![];
    if let (Some(b), Some(f)) = (baselines.first(), forecast.finish) {
        let slip = cal.between(b.finish, f).max(0);
        let detail = if slip == 0 { format!("Forecast {f} is within the baseline finish {}.", b.finish) } else { format!("Forecast {f} is {slip} working days past the baseline finish {}.", b.finish) };
        health.push(HealthDimension { name: "Schedule".into(), level: Health::of(slip, 5), detail });
    }
    let unverified = count(
        db,
        "SELECT count(*)::bigint AS n FROM cp_accomplishments WHERE work_item_id = $1 AND state = 'Recorded' AND work_date < (now() AT TIME ZONE 'Asia/Manila')::date - 2",
        item.id,
    )
    .await?;
    health.push(HealthDimension { name: "Verification".into(), level: Health::of(unverified, 3), detail: format!("{unverified} recorded entries older than two days are waiting for verification.") });
    let look = crate::services::inventory::lookahead(db, &[(item.id, item.title.clone())], today, 14).await?;
    let short = look.iter().filter(|r| r.readiness == Readiness::Short).count() as i64;
    let at_risk = look.iter().filter(|r| r.readiness == Readiness::AtRisk).count() as i64;
    health.push(HealthDimension {
        name: "Materials".into(),
        level: if short > 0 { Health::Act } else if at_risk > 0 { Health::Watch } else { Health::Good },
        detail: format!("Next 14 days: {short} short, {at_risk} at risk."),
    });
    let failed = count(db, FAILED_UNPASSED, item.id).await?;
    let open_def = count(db, "SELECT count(*)::bigint AS n FROM cp_deficiencies WHERE work_item_id = $1 AND state <> 'Verified'", item.id).await?;
    health.push(HealthDimension {
        name: "Quality".into(),
        level: if failed > 0 { Health::Act } else if open_def > 0 { Health::Watch } else { Health::Good },
        detail: format!("{failed} failed inspections not yet passed, {open_def} deficiencies not yet verified."),
    });
    let late = count(db, "SELECT count(*)::bigint AS n FROM cp_obligations WHERE work_item_id = $1 AND late_at IS NOT NULL AND work_date >= (now() AT TIME ZONE 'Asia/Manila')::date - 7", item.id).await?;
    health.push(HealthDimension { name: "Reporting".into(), level: Health::of(late, 1), detail: format!("{late} daily updates late in the last 7 days.") });

    let variations = db
        .query_all(st(&format!("{VARIATION_SELECT} WHERE v.work_item_id = $1 ORDER BY v.requested_at DESC"), vec![item.id.into()]))
        .await?
        .iter()
        .map(variation)
        .collect::<AppResult<Vec<_>>>()?;
    Ok(ProjectSchedule {
        work_item_id: item.id,
        title: item.title.clone(),
        today,
        calendar: calendar_info,
        holidays,
        start: plan.as_ref().filter(|_| scheduled).map(|p| p.start),
        finish: plan.as_ref().filter(|_| scheduled).map(|p| p.finish),
        problem,
        activities,
        dependencies: deps,
        next_three,
        forecast,
        baseline: baselines.first().cloned(),
        baselines,
        planned_percent,
        actual_percent: item.calculated_progress.clamp(0, 100) as u8,
        health,
        variations,
        inspections: inspections(db, item.id).await?,
        deficiencies: deficiencies(db, item.id).await?,
        assignments: assignments(db, item.id).await?,
        bookings: bookings(db, item.id).await?,
        alerts: alerts(db, item.id).await?,
    })
}

/// Would `pred → succ` close a loop among the project's links?
pub async fn would_loop<C: ConnectionTrait>(db: &C, work_item_id: Uuid, pred: Uuid, succ: Uuid) -> AppResult<bool> {
    Ok(creates_cycle(&cpm_links(&links(db, work_item_id).await?), pred, succ))
}

// ------------------------------------------------------------------ sign-off gate

/// The controls a sign-off waits for (on top of the photo notes): no deficiency left unverified, no failed
/// inspection without a later pass, no critical alert still open. With none of these rows it passes.
pub async fn sign_off_gate<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<()> {
    let open_def = count(db, "SELECT count(*)::bigint AS n FROM cp_deficiencies WHERE work_item_id = $1 AND state <> 'Verified'", work_item_id).await?;
    let failed = count(db, FAILED_UNPASSED, work_item_id).await?;
    let critical = count(db, "SELECT count(*)::bigint AS n FROM cp_alerts WHERE work_item_id = $1 AND state <> 'Resolved' AND severity = 'Critical'", work_item_id).await?;
    let mut why = vec![];
    if open_def > 0 {
        why.push(format!("{open_def} deficienc{} not yet verified", if open_def == 1 { "y" } else { "ies" }));
    }
    if failed > 0 {
        why.push(format!("{failed} failed inspection{} without a later pass", if failed == 1 { "" } else { "s" }));
    }
    if critical > 0 {
        why.push(format!("{critical} critical alert{} still open", if critical == 1 { "" } else { "s" }));
    }
    if why.is_empty() {
        Ok(())
    } else {
        Err(AppError::bad(format!("This project can't be signed off yet: {}.", why.join(", "))))
    }
}

// ------------------------------------------------------------------ the alert sweep

struct Condition {
    rule: &'static str,
    key: String,
    severity: AlertSeverity,
    message: String,
}

/// What is wrong with one project right now.
async fn conditions<C: ConnectionTrait>(db: &C, item: &work_item::Model, today: NaiveDate) -> AppResult<Vec<Condition>> {
    let mut out = vec![];
    let (cal, _, _) = calendar(db, item.id).await?;
    let acts = acts(db, item.id).await?;
    let deps = links(db, item.id).await?;
    let start = plan_start(&acts, today);
    if let Ok(plan) = plan_cpm(&cal, &acts, &deps, start) {
        for a in &acts {
            if let Some(d) = plan.dates.get(&a.id) {
                if !a.done() && a.physical.0 == 0 && d.early_start < today {
                    out.push(Condition {
                        rule: "LateStart",
                        key: format!("late-start:{}:{}", a.id, d.early_start),
                        severity: if d.critical { AlertSeverity::Critical } else { AlertSeverity::Warning },
                        message: format!("{} {} was planned to start on {} and has no recorded work yet.", a.code, a.name, d.early_start),
                    });
                }
            }
        }
        let latest = db.query_one(st(&format!("{BASELINE_SELECT} WHERE b.work_item_id = $1 ORDER BY b.captured_at DESC LIMIT 1"), vec![item.id.into()])).await?;
        if let Some(r) = latest {
            let (b, _) = baseline(&r)?;
            let daily = verified_daily(db, item.id).await?;
            if let Some(f) = forecast(&cal, &acts, &deps, start, today, &daily).finish {
                let slip = cal.between(b.finish, f);
                if slip > 0 {
                    out.push(Condition {
                        rule: "BehindBaseline",
                        key: format!("behind-baseline:{}:{}", item.id, b.id),
                        severity: if slip > 5 { AlertSeverity::Critical } else { AlertSeverity::Warning },
                        message: format!("The forecast finish {f} is {slip} working days past the baseline finish {}.", b.finish),
                    });
                }
            }
        }
    }
    for r in db
        .query_all(st(
            "SELECT f.id, f.title FROM cp_inspections f WHERE f.work_item_id = $1 AND f.state = 'Failed'
               AND NOT EXISTS (SELECT 1 FROM cp_inspections p WHERE p.work_item_id = f.work_item_id AND p.state = 'Passed'
                               AND p.activity_id IS NOT DISTINCT FROM f.activity_id AND p.decided_at > f.decided_at)",
            vec![item.id.into()],
        ))
        .await?
    {
        let id: Uuid = r.try_get("", "id")?;
        out.push(Condition { rule: "FailedInspection", key: format!("failed-inspection:{id}"), severity: AlertSeverity::Critical, message: format!("Inspection \"{}\" failed and hasn't passed since.", text(&r, "title")?) });
    }
    for r in db
        .query_all(st(
            "SELECT id, description FROM cp_deficiencies WHERE work_item_id = $1 AND state <> 'Verified' AND raised_at < now() - interval '7 days'",
            vec![item.id.into()],
        ))
        .await?
    {
        let id: Uuid = r.try_get("", "id")?;
        let what: String = text(&r, "description")?.chars().take(80).collect();
        out.push(Condition { rule: "OpenDeficiency", key: format!("deficiency:{id}"), severity: AlertSeverity::Warning, message: format!("A deficiency has been open for over a week: {what}") });
    }
    Ok(out)
}

async fn tell_managers<C: ConnectionTrait>(db: &C, item: &work_item::Model, title: String, body: String) -> AppResult<()> {
    crate::services::construction_daily::tell(db, item.id, ProjectRole::Manager, Permission::ManageConstructionSchedule, title, body).await
}

fn text_array(keys: Vec<String>) -> sea_orm::Value {
    sea_orm::Value::Array(sea_orm::sea_query::ArrayType::String, Some(Box::new(keys.into_iter().map(|k| sea_orm::Value::String(Some(Box::new(k)))).collect())))
}

/// Runs every scheduler tick; idempotent. Raises an alert per new condition (once per dedupe key, never again
/// after someone resolved it by hand), raises its severity when it worsens, resolves alerts whose condition
/// cleared, and escalates open ones nobody acknowledged by their due day. Returns whether anything changed.
pub async fn sweep<C: ConnectionTrait>(db: &C, now: DateTime<Utc>) -> AppResult<bool> {
    let today = crate::services::construction_daily::today(now);
    let ids = db
        .query_all(st(
            "SELECT w.id FROM work_items w WHERE w.stream = 'CapitalProject' AND w.status IN ('InProgress', 'PendingSignOff')
               AND (EXISTS (SELECT 1 FROM cp_activities a WHERE a.work_item_id = w.id AND a.duration_days IS NOT NULL AND a.archived_at IS NULL)
                    OR EXISTS (SELECT 1 FROM cp_inspections i WHERE i.work_item_id = w.id)
                    OR EXISTS (SELECT 1 FROM cp_deficiencies d WHERE d.work_item_id = w.id)
                    OR EXISTS (SELECT 1 FROM cp_alerts l WHERE l.work_item_id = w.id AND l.state <> 'Resolved'))",
            vec![],
        ))
        .await?;
    let mut changed = false;
    for r in ids {
        let id: Uuid = r.try_get("", "id")?;
        let Some(item) = WorkItems::find_by_id(id).one(db).await? else { continue };
        let found = conditions(db, &item, today).await?;
        let keys: Vec<String> = found.iter().map(|c| c.key.clone()).collect();
        for c in &found {
            let live = db.query_one(st("SELECT id, severity FROM cp_alerts WHERE dedupe_key = $1 AND state <> 'Resolved'", vec![c.key.clone().into()])).await?;
            match live {
                Some(l) => {
                    let sev: AlertSeverity = dec(&l, "severity", "alert")?;
                    if c.severity > sev {
                        let lid: Uuid = l.try_get("", "id")?;
                        db.execute(st("UPDATE cp_alerts SET severity = $2, message = $3 WHERE id = $1", vec![lid.into(), convert::enc(&c.severity).into(), c.message.clone().into()])).await?;
                        changed = true;
                    }
                }
                None => {
                    let dismissed = db.query_one(st("SELECT 1 AS x FROM cp_alerts WHERE dedupe_key = $1 AND resolved_by IS NOT NULL", vec![c.key.clone().into()])).await?.is_some();
                    if dismissed {
                        continue;
                    }
                    db.execute(st(
                        "INSERT INTO cp_alerts (work_item_id, rule, dedupe_key, severity, message, due_on) VALUES ($1, $2, $3, $4, $5, $6)",
                        vec![id.into(), c.rule.into(), c.key.clone().into(), convert::enc(&c.severity).into(), c.message.clone().into(), (today + Duration::days(2)).into()],
                    ))
                    .await?;
                    tell_managers(db, &item, format!("{}: schedule alert", item.title), c.message.clone()).await?;
                    changed = true;
                }
            }
        }
        // Cleared conditions resolve on their own.
        let cleared = db
            .execute(st(
                "UPDATE cp_alerts SET state = 'Resolved', resolved_at = $2 WHERE work_item_id = $1 AND state <> 'Resolved' AND NOT (dedupe_key = ANY($3))",
                vec![id.into(), now.into(), text_array(keys)],
            ))
            .await?
            .rows_affected();
        changed |= cleared > 0;
        // Nobody acknowledged it by its due day: it becomes critical, once, and the managers hear again.
        let escalated = db
            .query_all(st(
                "UPDATE cp_alerts SET severity = 'Critical', escalated_at = $2 WHERE work_item_id = $1 AND state = 'Open' AND escalated_at IS NULL AND due_on < $3 RETURNING message",
                vec![id.into(), now.into(), today.into()],
            ))
            .await?;
        for e in &escalated {
            tell_managers(db, &item, format!("{}: alert escalated", item.title), format!("Not acknowledged in time: {}", text(e, "message")?)).await?;
        }
        changed |= !escalated.is_empty();
    }
    Ok(changed)
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
