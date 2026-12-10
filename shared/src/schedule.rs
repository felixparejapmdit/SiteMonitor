//! Construction schedule (Phase 30 / B5): working calendars, the critical path, forecasts, health, and the
//! types of the schedule API. Pure, so it runs (and is tested) without a database.
//!
//! Day arithmetic counts **working days** on a project calendar (weekdays plus holidays). Every loop is
//! capped (`MAX_SPAN`), so a calendar full of holidays can't hang a request.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::money::Qty;

/// Monday is bit 0, Sunday bit 6.
pub const MON_TO_SAT: i16 = 0b011_1111;
pub const ALL_DAYS: i16 = 0b111_1111;
/// The longest stretch any schedule may cover, in calendar days (ten years).
pub const MAX_SPAN: i64 = 3660;
pub const MAX_DURATION: i32 = 1000;
pub const MAX_WAIT: i32 = 365;
pub const MAX_LAG: i32 = 365;
/// Fewer verified working days than this and a forecast is only indicative (`conditional`).
pub const MIN_VERIFIED_DAYS: usize = 3;
pub const WEEKDAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    /// No weekday is a working day.
    NoWorkingDays,
    /// The dependencies loop back on themselves.
    Cycle,
    /// The schedule would run past `MAX_SPAN`.
    TooLong,
}

impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoWorkingDays => "The calendar needs at least one working weekday.",
            Self::Cycle => "That link would make the activities wait for each other in a loop.",
            Self::TooLong => "The schedule runs past ten years. Check the durations and links.",
        })
    }
}

impl std::error::Error for ScheduleError {}

/// A project's working calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkCalendar {
    weekdays: i16,
    holidays: HashSet<NaiveDate>,
}

impl WorkCalendar {
    pub fn new(weekdays: i16, holidays: impl IntoIterator<Item = NaiveDate>) -> Result<Self, ScheduleError> {
        if weekdays & ALL_DAYS == 0 || weekdays & !ALL_DAYS != 0 {
            return Err(ScheduleError::NoWorkingDays);
        }
        Ok(Self { weekdays, holidays: holidays.into_iter().collect() })
    }

    pub fn is_working(&self, d: NaiveDate) -> bool {
        self.weekdays & (1 << d.weekday().num_days_from_monday()) != 0 && !self.holidays.contains(&d)
    }

    /// `d`, or the first working day after it.
    pub fn snap(&self, d: NaiveDate) -> Result<NaiveDate, ScheduleError> {
        (0..MAX_SPAN).map(|i| d + Duration::days(i)).find(|x| self.is_working(*x)).ok_or(ScheduleError::TooLong)
    }

    /// The working day `n` working days after `d` (`d` snapped forward first; `n` = 0 gives that day).
    pub fn add(&self, d: NaiveDate, n: i64) -> Result<NaiveDate, ScheduleError> {
        let mut day = self.snap(d)?;
        let mut left = n.max(0);
        let limit = d + Duration::days(MAX_SPAN);
        while left > 0 {
            day += Duration::days(1);
            if day > limit {
                return Err(ScheduleError::TooLong);
            }
            if self.is_working(day) {
                left -= 1;
            }
        }
        Ok(day)
    }

    /// The working day `n` working days before `d` (a non-working `d` counts from the working day before it).
    pub fn sub(&self, d: NaiveDate, n: i64) -> Result<NaiveDate, ScheduleError> {
        let limit = d - Duration::days(MAX_SPAN);
        let mut day = d;
        while !self.is_working(day) {
            day -= Duration::days(1);
            if day < limit {
                return Err(ScheduleError::TooLong);
            }
        }
        let mut left = n.max(0);
        while left > 0 {
            day -= Duration::days(1);
            if day < limit {
                return Err(ScheduleError::TooLong);
            }
            if self.is_working(day) {
                left -= 1;
            }
        }
        Ok(day)
    }

    /// Working days from `from` up to (not including) `to`; negative when `to` is earlier.
    pub fn between(&self, from: NaiveDate, to: NaiveDate) -> i64 {
        let (a, b, sign) = if from <= to { (from, to, 1) } else { (to, from, -1) };
        let span = (b - a).num_days().min(MAX_SPAN);
        sign * (0..span).filter(|i| self.is_working(a + Duration::days(*i))).count() as i64
    }
}

/// One scheduled activity: its duration and wait in working days, and the earliest day it may start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpmTask {
    pub id: Uuid,
    pub duration: i64,
    pub wait: i64,
    pub not_before: Option<NaiveDate>,
}

/// Finish-to-start: `succ` starts once `pred` finished, its wait passed and `lag` more working days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpmLink {
    pub pred: Uuid,
    pub succ: Uuid,
    pub lag: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpmDates {
    pub early_start: NaiveDate,
    pub early_finish: NaiveDate,
    pub late_start: NaiveDate,
    pub late_finish: NaiveDate,
    /// Working days the activity may slip without moving the finish.
    pub float_days: i64,
    pub critical: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpm {
    pub start: NaiveDate,
    pub finish: NaiveDate,
    pub dates: HashMap<Uuid, CpmDates>,
}

/// The activities in dependency order (Kahn), or `Cycle`. Links to unknown activities are ignored.
fn order(tasks: &[CpmTask], links: &[CpmLink]) -> Result<Vec<usize>, ScheduleError> {
    let index: HashMap<Uuid, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let mut incoming = vec![0usize; tasks.len()];
    let mut next: Vec<Vec<usize>> = vec![vec![]; tasks.len()];
    for l in links {
        if let (Some(&p), Some(&s)) = (index.get(&l.pred), index.get(&l.succ)) {
            next[p].push(s);
            incoming[s] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..tasks.len()).filter(|i| incoming[*i] == 0).rev().collect();
    let mut out = Vec::with_capacity(tasks.len());
    while let Some(i) = ready.pop() {
        out.push(i);
        for &s in &next[i] {
            incoming[s] -= 1;
            if incoming[s] == 0 {
                ready.push(s);
            }
        }
    }
    if out.len() == tasks.len() { Ok(out) } else { Err(ScheduleError::Cycle) }
}

/// Whether adding `pred → succ` would close a loop (it already reaches `pred` from `succ`).
pub fn creates_cycle(links: &[CpmLink], pred: Uuid, succ: Uuid) -> bool {
    if pred == succ {
        return true;
    }
    let mut seen = HashSet::new();
    let mut stack = vec![succ];
    while let Some(n) = stack.pop() {
        if n == pred {
            return true;
        }
        if seen.insert(n) {
            stack.extend(links.iter().filter(|l| l.pred == n).map(|l| l.succ));
        }
    }
    false
}

/// The critical path method: a forward pass for the early dates from `start`, a backward pass from the
/// latest early finish for the late dates, then the float. Works in working-day indexes, then dates.
pub fn cpm(cal: &WorkCalendar, start: NaiveDate, tasks: &[CpmTask], links: &[CpmLink]) -> Result<Cpm, ScheduleError> {
    let start = cal.snap(start)?;
    let sequence = order(tasks, links)?;
    let index: HashMap<Uuid, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let n = tasks.len();
    let mut es = vec![0i64; n];
    let mut ef = vec![0i64; n];
    for &i in &sequence {
        let t = &tasks[i];
        let mut s = match t.not_before {
            Some(d) if d > start => cal.between(start, cal.snap(d)?),
            _ => 0,
        };
        for l in links.iter().filter(|l| l.succ == t.id) {
            if let Some(&p) = index.get(&l.pred) {
                s = s.max(ef[p] + tasks[p].wait + l.lag);
            }
        }
        es[i] = s.max(0);
        ef[i] = es[i] + t.duration.max(0);
    }
    let end = ef.iter().copied().max().unwrap_or(0);
    if end > MAX_SPAN {
        return Err(ScheduleError::TooLong);
    }
    let mut lf = vec![end; n];
    for &i in sequence.iter().rev() {
        let t = &tasks[i];
        for l in links.iter().filter(|l| l.pred == t.id) {
            if let Some(&s) = index.get(&l.succ) {
                lf[i] = lf[i].min(lf[s] - tasks[s].duration.max(0) - t.wait - l.lag);
            }
        }
        lf[i] = lf[i].max(ef[i]);
    }
    // Index → date, built once (each step is one working day).
    let mut days = Vec::with_capacity(end as usize + 1);
    let mut d = start;
    for _ in 0..=end {
        days.push(d);
        d = cal.add(d, 1)?;
    }
    let at = |i: i64| days[i.clamp(0, end) as usize];
    // A finish is the last working day of the activity (a zero-length one finishes on its start day).
    let last = |s: i64, f: i64| if f > s { at(f - 1) } else { at(s) };
    let mut dates = HashMap::new();
    for i in 0..n {
        let dur = tasks[i].duration.max(0);
        let ls = lf[i] - dur;
        let float = ls - es[i];
        dates.insert(
            tasks[i].id,
            CpmDates { early_start: at(es[i]), early_finish: last(es[i], ef[i]), late_start: at(ls), late_finish: last(ls, lf[i]), float_days: float, critical: float == 0 },
        );
    }
    Ok(Cpm { start, finish: last(0, end), dates })
}

/// Remaining working days of an activity in progress: by its verified daily rate when there is one,
/// otherwise by its planned duration scaled to what is left.
pub fn remaining_days(planned: Qty, done: Qty, duration: i64, verified_daily: &[i64]) -> i64 {
    let left = (planned.0 - done.0).max(0);
    if left == 0 {
        return 0;
    }
    let worked: Vec<i64> = verified_daily.iter().copied().filter(|q| *q > 0).collect();
    if !worked.is_empty() {
        let total: i64 = worked.iter().sum();
        // ceil(left / (total / days)) without floats
        return (left * worked.len() as i64 + total - 1) / total;
    }
    if planned.0 <= 0 {
        return duration.max(0);
    }
    (duration.max(0) * left + planned.0 - 1) / planned.0
}

/// The first `n` activities not done whose predecessors are all done, earliest start first.
pub fn next_eligible(tasks: &[(Uuid, bool, NaiveDate, String)], links: &[CpmLink], n: usize) -> Vec<Uuid> {
    let done: HashSet<Uuid> = tasks.iter().filter(|t| t.1).map(|t| t.0).collect();
    let known: HashSet<Uuid> = tasks.iter().map(|t| t.0).collect();
    let mut open: Vec<&(Uuid, bool, NaiveDate, String)> = tasks
        .iter()
        .filter(|t| !t.1)
        .filter(|t| links.iter().filter(|l| l.succ == t.0 && known.contains(&l.pred)).all(|l| done.contains(&l.pred)))
        .collect();
    open.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.3.cmp(&b.3)));
    open.into_iter().take(n).map(|t| t.0).collect()
}

// ------------------------------------------------------------------ health

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Health {
    Good,
    Watch,
    Act,
}

impl Health {
    pub fn label(self) -> &'static str {
        match self {
            Self::Good => "On track",
            Self::Watch => "Watch",
            Self::Act => "Act now",
        }
    }
    /// `Good` at zero, `Watch` up to `watch_max`, `Act` beyond.
    pub fn of(count: i64, watch_max: i64) -> Self {
        if count <= 0 {
            Self::Good
        } else if count <= watch_max {
            Self::Watch
        } else {
            Self::Act
        }
    }
}

/// Health is kept in separate dimensions; it is never blended into one score.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthDimension {
    pub name: String,
    pub level: Health,
    pub detail: String,
}

// ------------------------------------------------------------------ the API

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BaselineKind {
    Original,
    Revised,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariationState {
    Requested,
    Approved,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InspectionState {
    Requested,
    Passed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeficiencyState {
    Open,
    Fixed,
    Verified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AlertSeverity {
    Info,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertState {
    Open,
    Acknowledged,
    Resolved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalendarInfo {
    /// False until someone saves the project's calendar; Monday to Saturday is used meanwhile.
    pub saved: bool,
    pub weekdays: i16,
    pub version: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Holiday {
    pub id: Uuid,
    pub day: NaiveDate,
    pub name: String,
    /// Estate-wide holidays apply to every project.
    pub estate_wide: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduledActivity {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub phase_name: String,
    pub duration_days: Option<i32>,
    pub planned_start: Option<NaiveDate>,
    pub wait_days: i32,
    pub version: i32,
    /// Physical progress, 0–100.
    pub percent: u8,
    pub done: bool,
    /// None while the activity has no duration (unscheduled).
    pub dates: Option<CpmDates>,
    /// The latest baseline's dates for it, when it was in that baseline.
    pub baseline_start: Option<NaiveDate>,
    pub baseline_finish: Option<NaiveDate>,
    /// Working days its current finish is past (+) or ahead of (−) the baseline.
    pub variance_days: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dependency {
    pub id: Uuid,
    pub pred_id: Uuid,
    pub succ_id: Uuid,
    pub pred_code: String,
    pub succ_code: String,
    pub lag_days: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    pub id: Uuid,
    pub kind: BaselineKind,
    pub finish: NaiveDate,
    pub captured_by_name: String,
    pub captured_at: DateTime<Utc>,
    pub variation_title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BaselineEntry {
    pub activity_id: Uuid,
    pub code: String,
    pub start: NaiveDate,
    pub finish: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VariationChange {
    pub activity_id: Uuid,
    pub duration_days: Option<i32>,
    pub planned_start: Option<NaiveDate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variation {
    pub id: Uuid,
    pub title: String,
    pub reason: String,
    pub changes: Vec<VariationChange>,
    pub state: VariationState,
    pub requested_by: Uuid,
    pub requested_by_name: String,
    pub decided_by_name: Option<String>,
    pub decision_note: String,
    pub requested_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inspection {
    pub id: Uuid,
    pub activity_id: Option<Uuid>,
    pub activity_code: Option<String>,
    pub title: String,
    pub state: InspectionState,
    pub requested_by: Uuid,
    pub requested_by_name: String,
    pub decided_by_name: Option<String>,
    pub note: String,
    pub requested_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deficiency {
    pub id: Uuid,
    pub inspection_id: Option<Uuid>,
    pub activity_code: Option<String>,
    pub description: String,
    pub state: DeficiencyState,
    pub fixed_by: Option<Uuid>,
    pub fixed_by_name: Option<String>,
    pub verified_by_name: Option<String>,
    pub note: String,
    pub raised_at: DateTime<Utc>,
    pub version: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CrewAssignment {
    pub id: Uuid,
    pub activity_id: Uuid,
    pub activity_code: String,
    pub worker_id: Uuid,
    pub worker_name: String,
    pub day: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EquipmentBooking {
    pub id: Uuid,
    pub activity_id: Option<Uuid>,
    pub activity_code: Option<String>,
    pub asset_id: Uuid,
    pub asset_name: String,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduleAlert {
    pub id: Uuid,
    pub rule: String,
    pub severity: AlertSeverity,
    pub state: AlertState,
    pub message: String,
    pub due_on: NaiveDate,
    pub escalated: bool,
    pub raised_at: DateTime<Utc>,
    pub acknowledged_by_name: Option<String>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    pub finish: Option<NaiveDate>,
    /// Fewer than `MIN_VERIFIED_DAYS` verified working days so far: indicative only.
    pub conditional: bool,
    pub verified_days: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSchedule {
    pub work_item_id: Uuid,
    pub title: String,
    pub today: NaiveDate,
    pub calendar: CalendarInfo,
    pub holidays: Vec<Holiday>,
    pub activities: Vec<ScheduledActivity>,
    pub dependencies: Vec<Dependency>,
    /// The plan's start and finish, when at least one activity is scheduled.
    pub start: Option<NaiveDate>,
    pub finish: Option<NaiveDate>,
    /// Set when the dependencies loop or the plan is too long; the dates are then left out.
    pub problem: Option<String>,
    pub next_three: Vec<Uuid>,
    pub forecast: Forecast,
    pub baseline: Option<Baseline>,
    pub baselines: Vec<Baseline>,
    /// Percent of the work the latest baseline planned done by today (only with a baseline).
    pub planned_percent: Option<u8>,
    pub actual_percent: u8,
    pub health: Vec<HealthDimension>,
    pub variations: Vec<Variation>,
    pub inspections: Vec<Inspection>,
    pub deficiencies: Vec<Deficiency>,
    pub assignments: Vec<CrewAssignment>,
    pub bookings: Vec<EquipmentBooking>,
    pub alerts: Vec<ScheduleAlert>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveCalendarRequest {
    pub weekdays: i16,
    /// The version it was loaded at (0 when no calendar was saved yet).
    pub version: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddHolidayRequest {
    pub day: NaiveDate,
    pub name: String,
    pub estate_wide: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActivityDatesRequest {
    pub duration_days: Option<i32>,
    pub planned_start: Option<NaiveDate>,
    pub wait_days: i32,
    pub version: i32,
}

pub fn check_dates(r: &ActivityDatesRequest) -> Result<(), String> {
    if r.duration_days.is_some_and(|d| !(1..=MAX_DURATION).contains(&d)) {
        return Err(format!("A duration is 1 to {MAX_DURATION} working days."));
    }
    if !(0..=MAX_WAIT).contains(&r.wait_days) {
        return Err(format!("Waiting time is 0 to {MAX_WAIT} working days."));
    }
    if r.duration_days.is_none() && r.planned_start.is_some() {
        return Err("Give the activity a duration before a start date.".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddDependencyRequest {
    pub pred_id: Uuid,
    pub succ_id: Uuid,
    pub lag_days: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestVariation {
    pub title: String,
    pub reason: String,
    pub changes: Vec<VariationChange>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecideRequest {
    pub approve: bool,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestInspection {
    pub activity_id: Option<Uuid>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RaiseDeficiency {
    pub activity_id: Option<Uuid>,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeficiencyAction {
    pub note: String,
    pub version: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssignCrewRequest {
    pub activity_id: Uuid,
    pub worker_id: Uuid,
    pub day: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookEquipmentRequest {
    pub activity_id: Option<Uuid>,
    pub asset_id: Uuid,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlertActionRequest {
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub id: Uuid,
    pub name: String,
}

/// `GET /api/construction/projects/{id}/resources`: names only, for the crew and equipment pickers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduleResources {
    pub workers: Vec<Named>,
    pub assets: Vec<Named>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }
    fn task(n: u128, duration: i64) -> CpmTask {
        CpmTask { id: id(n), duration, wait: 0, not_before: None }
    }
    fn link(p: u128, s: u128, lag: i64) -> CpmLink {
        CpmLink { pred: id(p), succ: id(s), lag }
    }

    #[test]
    fn calendar_counts_working_days_and_skips_holidays() {
        // 2027-03-01 is a Monday.
        let cal = WorkCalendar::new(MON_TO_SAT, [d(2027, 3, 3)]).unwrap();
        assert!(!cal.is_working(d(2027, 3, 3)), "holiday");
        assert!(!cal.is_working(d(2027, 3, 7)), "Sunday");
        assert_eq!(cal.add(d(2027, 3, 1), 0).unwrap(), d(2027, 3, 1));
        assert_eq!(cal.add(d(2027, 3, 1), 2).unwrap(), d(2027, 3, 4), "skips the Wednesday holiday");
        assert_eq!(cal.add(d(2027, 3, 6), 1).unwrap(), d(2027, 3, 8), "skips Sunday");
        assert_eq!(cal.add(d(2027, 3, 7), 0).unwrap(), d(2027, 3, 8), "a Sunday start snaps to Monday");
        assert_eq!(cal.sub(d(2027, 3, 8), 2).unwrap(), d(2027, 3, 5));
        assert_eq!(cal.between(d(2027, 3, 1), d(2027, 3, 8)), 5);
        assert_eq!(cal.between(d(2027, 3, 8), d(2027, 3, 1)), -5);
    }

    #[test]
    fn calendar_refuses_no_working_days_and_never_hangs() {
        assert_eq!(WorkCalendar::new(0, []), Err(ScheduleError::NoWorkingDays));
        assert_eq!(WorkCalendar::new(0b1000_0000, []), Err(ScheduleError::NoWorkingDays));
        // Sunday is the only working day and every Sunday for 11 years is a holiday: the search stops at the cap.
        let sundays = (0..600).map(|w| d(2027, 3, 7) + Duration::weeks(w));
        let cal = WorkCalendar::new(0b100_0000, sundays).unwrap();
        assert_eq!(cal.snap(d(2027, 3, 1)), Err(ScheduleError::TooLong));
    }

    #[test]
    fn cpm_finds_dates_float_and_the_critical_path() {
        // A(3) → B(2) → D(1) and A → C(1) → D: C has one day of float.
        let cal = WorkCalendar::new(ALL_DAYS, []).unwrap();
        let tasks = [task(1, 3), task(2, 2), task(3, 1), task(4, 1)];
        let links = [link(1, 2, 0), link(2, 4, 0), link(1, 3, 0), link(3, 4, 0)];
        let r = cpm(&cal, d(2027, 3, 1), &tasks, &links).unwrap();
        let a = &r.dates[&id(1)];
        assert_eq!((a.early_start, a.early_finish), (d(2027, 3, 1), d(2027, 3, 3)));
        let b = &r.dates[&id(2)];
        assert_eq!((b.early_start, b.early_finish, b.critical), (d(2027, 3, 4), d(2027, 3, 5), true));
        let c = &r.dates[&id(3)];
        assert_eq!((c.early_start, c.float_days, c.critical), (d(2027, 3, 4), 1, false));
        assert_eq!(c.late_start, d(2027, 3, 5));
        let e = &r.dates[&id(4)];
        assert_eq!((e.early_start, e.early_finish), (d(2027, 3, 6), d(2027, 3, 6)));
        assert_eq!(r.finish, d(2027, 3, 6));
        assert!(a.critical && e.critical);
    }

    #[test]
    fn cpm_applies_lag_wait_and_start_constraints_on_working_days() {
        // Mon–Fri. A(2, waits 1 for curing) → B(1, lag 1); C(1) may not start before Thursday.
        let cal = WorkCalendar::new(0b001_1111, []).unwrap();
        let tasks = [CpmTask { id: id(1), duration: 2, wait: 1, not_before: None }, task(2, 1), CpmTask { id: id(3), duration: 1, wait: 0, not_before: Some(d(2027, 3, 4)) }];
        let r = cpm(&cal, d(2027, 3, 1), &tasks, &[link(1, 2, 1)]).unwrap();
        // A Mon–Tue, wait Wed, lag Thu, B Fri.
        assert_eq!(r.dates[&id(2)].early_start, d(2027, 3, 5));
        assert_eq!(r.dates[&id(3)].early_start, d(2027, 3, 4));
        assert_eq!(r.dates[&id(3)].float_days, 1);
        // A start on a Saturday snaps to Monday.
        let r = cpm(&cal, d(2027, 3, 6), &[task(1, 1)], &[]).unwrap();
        assert_eq!(r.start, d(2027, 3, 8));
    }

    #[test]
    fn cpm_refuses_a_cycle_and_ignores_links_to_unscheduled_activities() {
        let cal = WorkCalendar::new(ALL_DAYS, []).unwrap();
        let tasks = [task(1, 1), task(2, 1)];
        assert_eq!(cpm(&cal, d(2027, 3, 1), &tasks, &[link(1, 2, 0), link(2, 1, 0)]), Err(ScheduleError::Cycle));
        // Activity 9 has no duration (not in the task list): its links don't count.
        let r = cpm(&cal, d(2027, 3, 1), &tasks, &[link(9, 2, 0), link(1, 9, 0)]).unwrap();
        assert_eq!(r.dates[&id(2)].early_start, d(2027, 3, 1));
        assert!(creates_cycle(&[link(1, 2, 0), link(2, 3, 0)], id(3), id(1)));
        assert!(!creates_cycle(&[link(1, 2, 0), link(2, 3, 0)], id(1), id(3)));
        assert!(creates_cycle(&[], id(1), id(1)));
        // No tasks at all: the plan is the start day.
        assert_eq!(cpm(&cal, d(2027, 3, 1), &[], &[]).unwrap().finish, d(2027, 3, 1));
    }

    #[test]
    fn remaining_days_use_verified_productivity_then_the_plan() {
        // 100 planned, 40 done, verified 10 and 20 a day → 15 a day → 4 days for 60.
        assert_eq!(remaining_days(Qty(100), Qty(40), 10, &[10, 20]), 4);
        // No verified days: 10 days planned, 60% left → 6.
        assert_eq!(remaining_days(Qty(100), Qty(40), 10, &[]), 6);
        assert_eq!(remaining_days(Qty(100), Qty(100), 10, &[5]), 0);
    }

    #[test]
    fn next_three_wait_for_their_predecessors() {
        let day = d(2027, 3, 1);
        let tasks = vec![
            (id(1), true, day, "A".to_string()),
            (id(2), false, day + Duration::days(2), "B".to_string()),
            (id(3), false, day + Duration::days(1), "C".to_string()),
            (id(4), false, day, "D".to_string()),
            (id(5), false, day + Duration::days(3), "E".to_string()),
        ];
        // D waits for B (not done); B and C wait for A (done).
        let links = [link(1, 2, 0), link(1, 3, 0), link(2, 4, 0)];
        assert_eq!(next_eligible(&tasks, &links, 3), vec![id(3), id(2), id(5)]);
    }

    #[test]
    fn health_levels() {
        assert_eq!(Health::of(0, 2), Health::Good);
        assert_eq!(Health::of(2, 2), Health::Watch);
        assert_eq!(Health::of(3, 2), Health::Act);
    }

    #[test]
    fn dates_form_is_checked() {
        let ok = ActivityDatesRequest { duration_days: Some(5), planned_start: None, wait_days: 0, version: 1 };
        assert!(check_dates(&ok).is_ok());
        assert!(check_dates(&ActivityDatesRequest { duration_days: Some(0), ..ok.clone() }).is_err());
        assert!(check_dates(&ActivityDatesRequest { wait_days: -1, ..ok.clone() }).is_err());
        assert!(check_dates(&ActivityDatesRequest { duration_days: None, planned_start: Some(d(2027, 3, 1)), ..ok }).is_err());
    }
}
