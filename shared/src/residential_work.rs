//! Residential work, monitoring, alerts and reports (Phase 11A): the types and the rules both sides share.
//!
//! Nothing here is live data. Every threshold, target and check below is a **proposal** until the owner
//! approves it (each one is a named constant); a reading's range stays empty until a person enters it.
//! Lifecycle, severity, due state and access state are separate things, never one status.

use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::residential::manila_today;

// ------------------------------------------------------------------ proposed constants (owner approval needed)

/// Critical alerts need immediate acknowledgement.
// proposed (D-6x): owner approval needed before production
pub const CRITICAL_ESCALATION_MINUTES: i64 = 15;
/// High alerts escalate after this many minutes.
// proposed (D-6x): owner approval needed before production
pub const HIGH_ESCALATION_MINUTES: i64 = 120;
/// Routine alerts escalate on the next working day (Monday to Friday) at this Manila hour.
// proposed (D-6x): owner approval needed before production
pub const ROUTINE_ESCALATION_HOUR: u32 = 9;
/// Quiet hours (Manila, start inclusive, end exclusive): routine notifications only, never Critical or High.
// proposed (D-6x): owner approval needed before production
pub const QUIET_HOURS: (u32, u32) = (21, 6);
/// A zone without its own thresholds warns at this many days since its last evidence ...
// proposed (D-6x): owner approval needed before production
pub const AGING_WARNING_DEFAULT_DAYS: i32 = 21;
/// ... and is overdue at this many.
// proposed (D-6x): owner approval needed before production
pub const AGING_OVERDUE_DEFAULT_DAYS: i32 = 30;
/// A completed order can match a plan when its date is within this many days of the plan's.
// proposed (D-6x): owner approval needed before production
pub const PLAN_MATCH_DAYS: i64 = 7;
/// Severity of the alert each rule opens (an overdue inspection is High; a warning is Routine).
// proposed (D-6x): owner approval needed before production
pub fn rule_severity(rule: AlertRule, overdue: bool) -> AlertSeverity {
    match rule {
        AlertRule::Critical => AlertSeverity::Critical,
        AlertRule::MonitoringMissed => AlertSeverity::High,
        AlertRule::InspectionAging if overdue => AlertSeverity::High,
        // An end of life that has passed is High; one that is coming is Routine.
        AlertRule::Eol if overdue => AlertSeverity::High,
        _ => AlertSeverity::Routine,
    }
}
/// The suggested monitoring checks, seeded as proposals: (key, label, description, event trigger).
// proposed (D-6x): owner approval needed before production
pub const SUGGESTED_CHECKS: &[(&str, &str, &str, Option<&str>)] = &[
    ("leaks", "Leaks", "Look for water leaks at fixtures, pipes and ceilings.", None),
    ("condensation", "Condensation", "Look for condensation on walls, windows and ducts.", None),
    ("mould", "Mould", "Look for mould or mildew growth.", None),
    ("cracks", "Cracks", "Look for cracks in walls, floors and structure.", None),
    ("ceilings", "Ceilings", "Check ceilings for stains, sagging or damage.", None),
    ("sealants", "Sealants", "Check sealants around windows, fixtures and joints.", None),
    ("waterproofing", "Waterproofing", "Check waterproofing of roofs, balconies and wet areas.", None),
    ("drainage", "Drainage", "Check gutters, drains and run-off.", None),
    ("paint", "Paint", "Check paint and finishes.", None),
    ("locks", "Locks", "Check locks, hinges and latches.", None),
    ("hvac", "HVAC", "Check air-conditioning and ventilation.", None),
    ("electrical", "Electrical", "Check outlets, switches, lights and panels.", None),
    ("typhoon_pre", "Typhoon pre-check", "Secure the area before a typhoon.", Some("typhoon_pre")),
    ("typhoon_post", "Typhoon post-check", "Inspect for damage after a typhoon.", Some("typhoon_post")),
];

macro_rules! text_enum {
    ($name:ident { $($v:ident),+ $(,)? }) => {
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            /// The text the database stores (the variant name).
            pub fn key(self) -> &'static str {
                match self { $($name::$v => stringify!($v)),+ }
            }
            pub fn parse(s: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|v| v.key() == s)
            }
        }
    };
}
pub(crate) use text_enum;

// ------------------------------------------------------------------ native work: lifecycle

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkLifecycle {
    Draft,
    Planned,
    Assigned,
    InProgress,
    Submitted,
    Verified,
    Closed,
    Blocked,
    Deferred,
}
text_enum!(WorkLifecycle { Draft, Planned, Assigned, InProgress, Submitted, Verified, Closed, Blocked, Deferred });

impl WorkLifecycle {
    /// Work that is still going: it can be blocked or deferred.
    pub fn is_open(self) -> bool {
        matches!(self, WorkLifecycle::Draft | WorkLifecycle::Planned | WorkLifecycle::Assigned | WorkLifecycle::InProgress | WorkLifecycle::Submitted)
    }

    /// The work was carried out and handed in: an order in one of these states counts as completed.
    pub fn is_completed(self) -> bool {
        matches!(self, WorkLifecycle::Submitted | WorkLifecycle::Verified | WorkLifecycle::Closed)
    }
}

/// Checks one move of a native work order. `submitted_by` is who handed it in (needed for Verified);
/// `can_verify` is `ManageResidentialAlerts`. The reason is required for Blocked, Deferred and a QA rejection.
pub fn check_transition(from: WorkLifecycle, to: WorkLifecycle, reason: &str, actor: Uuid, submitted_by: Option<Uuid>, can_verify: bool) -> Result<(), String> {
    use WorkLifecycle::*;
    let edge = matches!(
        (from, to),
        (Draft, Planned) | (Planned, Assigned) | (Assigned, InProgress) | (InProgress, Submitted) | (Submitted, Verified) | (Verified, Closed) | (Submitted, InProgress) | (Blocked | Deferred, Planned)
    ) || (matches!(to, Blocked | Deferred) && from.is_open());
    if !edge {
        return Err(format!("A work order can't go from {} to {}.", from.key(), to.key()));
    }
    if matches!(to, Blocked | Deferred) || (from, to) == (Submitted, InProgress) {
        if reason.trim().is_empty() {
            return Err(match to {
                Blocked => "Say what blocks this work.",
                Deferred => "Say why this work is deferred.",
                _ => "Say why the work is sent back.",
            }
            .into());
        }
    }
    if to == Verified {
        if !can_verify {
            return Err("Verifying work needs the right to handle Residential alerts.".into());
        }
        if submitted_by == Some(actor) {
            return Err("Someone other than the person who submitted the work must verify it.".into());
        }
    }
    Ok(())
}

/// An imported record is read-only history: the only thing a person can do is confirm it.
pub fn check_historical_transition(to: WorkLifecycle, can_verify: bool) -> Result<(), String> {
    if to != WorkLifecycle::Verified {
        return Err("Imported work is read-only history. A person can only confirm it as verified.".into());
    }
    if !can_verify {
        return Err("Verifying work needs the right to handle Residential alerts.".into());
    }
    Ok(())
}

// ------------------------------------------------------------------ monitoring

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResultKind {
    Observation,
    PassFail,
    Numeric,
    NotAccessible,
    NotApplicable,
}
text_enum!(ResultKind { Observation, PassFail, Numeric, NotAccessible, NotApplicable });

/// The same rules the table's CHECKs enforce.
pub fn validate_observation(kind: ResultKind, passed: Option<bool>, value: Option<f64>, reason: &str) -> Result<(), String> {
    match kind {
        ResultKind::PassFail if passed.is_none() => Err("A pass/fail check needs a pass or a fail.".into()),
        ResultKind::Numeric if value.is_none() => Err("A numeric check needs a value.".into()),
        ResultKind::Numeric if value.is_some_and(|v| !v.is_finite()) => Err("The value must be a number.".into()),
        ResultKind::NotAccessible | ResultKind::NotApplicable if reason.trim().is_empty() => Err("Say why: a check that could not be done or does not apply needs a reason.".into()),
        _ => Ok(()),
    }
}

/// A reading is in range when each bound a person entered holds; with no range there is nothing to fail.
pub fn in_range(value: f64, min: Option<f64>, max: Option<f64>) -> bool {
    min.map_or(true, |m| value >= m) && max.map_or(true, |m| value <= m)
}

/// Whether the result proves the place was checked and fine: a Pass, an Observation, a Numeric in range.
/// A failed check, "not accessible" and "not applicable" are not coverage.
pub fn counts_as_evidence(kind: ResultKind, passed: Option<bool>, value: Option<f64>, min: Option<f64>, max: Option<f64>) -> bool {
    match kind {
        ResultKind::Observation => true,
        ResultKind::PassFail => passed == Some(true),
        ResultKind::Numeric => value.is_some_and(|v| in_range(v, min, max)),
        ResultKind::NotAccessible | ResultKind::NotApplicable => false,
    }
}

/// A failed pass/fail, or a reading outside a range a person entered, creates a finding.
pub fn needs_finding(kind: ResultKind, passed: Option<bool>, value: Option<f64>, min: Option<f64>, max: Option<f64>) -> bool {
    match kind {
        ResultKind::PassFail => passed == Some(false),
        ResultKind::Numeric => value.is_some_and(|v| !in_range(v, min, max)),
        _ => false,
    }
}

/// A check that was carried out moves the next due date; "not accessible" and "not applicable" do not.
pub fn advances_schedule(kind: ResultKind) -> bool {
    matches!(kind, ResultKind::Observation | ResultKind::PassFail | ResultKind::Numeric)
}

pub fn next_due_after(observed: NaiveDate, frequency_days: Option<i32>) -> Option<NaiveDate> {
    frequency_days.filter(|d| *d > 0).map(|d| observed + Duration::days(d as i64))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FindingSeverity {
    Critical,
    High,
    Routine,
}
text_enum!(FindingSeverity { Critical, High, Routine });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindingStatus {
    Open,
    Resolved,
    Verified,
}
text_enum!(FindingStatus { Open, Resolved, Verified });

// ------------------------------------------------------------------ inspection aging

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aging {
    /// No evidence at all: never OK and never overdue.
    Unknown,
    Current,
    Warning,
    Overdue,
}

/// Where a zone stands, from the date of its last evidence. A zone's own thresholds win over the proposed defaults.
pub fn inspection_aging(last_evidence: Option<NaiveDate>, today: NaiveDate, warning: Option<i32>, overdue: Option<i32>) -> Aging {
    let Some(last) = last_evidence else { return Aging::Unknown };
    let days = (today - last).num_days().max(0);
    let (warn, over) = (warning.unwrap_or(AGING_WARNING_DEFAULT_DAYS) as i64, overdue.unwrap_or(AGING_OVERDUE_DEFAULT_DAYS) as i64);
    if days >= over {
        Aging::Overdue
    } else if days >= warn {
        Aging::Warning
    } else {
        Aging::Current
    }
}

// ------------------------------------------------------------------ plan reconciliation

/// A candidate match between a plan and a completed order: `None` unless the dates are close enough and
/// rooms or task labels overlap. The score is 40 for the same zone and activity, up to 20 for how close the
/// dates are, and 20 each for shared rooms and shared task labels.
pub fn plan_match(day_diff: i64, shared_rooms: usize, shared_labels: usize) -> Option<(i32, Vec<String>)> {
    let apart = day_diff.abs();
    if apart > PLAN_MATCH_DAYS || (shared_rooms == 0 && shared_labels == 0) {
        return None;
    }
    let mut reasons = vec!["Same zone and activity".to_string(), if apart == 0 { "Same date".into() } else { format!("Dated {apart} day(s) apart") }];
    let mut score = 40 + (20 - 2 * apart as i32).max(0);
    if shared_rooms > 0 {
        score += 20;
        reasons.push(format!("{shared_rooms} room(s) in common"));
    }
    if shared_labels > 0 {
        score += 20;
        reasons.push(format!("{shared_labels} task label(s) in common"));
    }
    Some((score, reasons))
}

// ------------------------------------------------------------------ alerts

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertRule {
    Critical,
    PastScheduledDate,
    DueToday,
    InspectionAging,
    MonitoringMissed,
    StaleReminder,
    IncompleteChecklist,
    // Phase 12A: assets, access permissions and replacements.
    AssetRepair,
    Eol,
    PermissionBlocked,
    Replacement,
}
text_enum!(AlertRule { Critical, PastScheduledDate, DueToday, InspectionAging, MonitoringMissed, StaleReminder, IncompleteChecklist, AssetRepair, Eol, PermissionBlocked, Replacement });

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AlertSeverity {
    Critical,
    High,
    Routine,
}
text_enum!(AlertSeverity { Critical, High, Routine });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertLifecycle {
    Open,
    Acknowledged,
    Assigned,
    Resolved,
    Verified,
}
text_enum!(AlertLifecycle { Open, Acknowledged, Assigned, Resolved, Verified });

impl AlertLifecycle {
    /// Still needs someone: acknowledging or assigning never resolves.
    pub fn is_open(self) -> bool {
        matches!(self, AlertLifecycle::Open | AlertLifecycle::Acknowledged | AlertLifecycle::Assigned)
    }
}

/// What the sweep does with a condition that holds right now, given the alert already stored for its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepAction {
    Create,
    /// An Open, Acknowledged or Assigned alert exists: keep it as it is.
    Keep,
    /// A Resolved or Verified alert whose condition returned: back to Open.
    Reopen,
}

pub fn sweep_action(existing: Option<AlertLifecycle>) -> SweepAction {
    match existing {
        None => SweepAction::Create,
        Some(l) if l.is_open() => SweepAction::Keep,
        Some(_) => SweepAction::Reopen,
    }
}

/// Checks a lifecycle move and who may make it. Acknowledge and assign move an open alert; resolve needs a
/// note; verify needs a resolved alert and a different person from the one who resolved it.
pub fn check_alert_move(from: AlertLifecycle, to: AlertLifecycle, note: &str, actor: Uuid, resolved_by: Option<Uuid>) -> Result<(), String> {
    use AlertLifecycle::*;
    let ok = matches!((from, to), (Open, Acknowledged) | (Open | Acknowledged | Assigned, Assigned) | (Open | Acknowledged | Assigned, Resolved) | (Resolved, Verified));
    if !ok {
        return Err(format!("An alert can't go from {} to {}.", from.key(), to.key()));
    }
    if to == Resolved && note.trim().is_empty() {
        return Err("Say what was done to resolve this alert.".into());
    }
    if to == Verified && resolved_by == Some(actor) {
        return Err("Someone other than the person who resolved the alert must verify it.".into());
    }
    Ok(())
}

fn manila() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid offset")
}

/// The start of a Manila day, as the instant it begins.
pub fn manila_midnight(d: NaiveDate) -> DateTime<Utc> {
    manila().from_local_datetime(&d.and_hms_opt(0, 0, 0).expect("midnight")).single().expect("Manila has no daylight saving").with_timezone(&Utc)
}

fn is_working_day(d: NaiveDate) -> bool {
    !matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// When an alert opened at `opened` must be acted on: 15 minutes for Critical, 2 hours for High, and for
/// Routine the next working day at 09:00 Manila time (all proposed).
pub fn escalation_due(opened: DateTime<Utc>, severity: AlertSeverity) -> DateTime<Utc> {
    match severity {
        AlertSeverity::Critical => opened + Duration::minutes(CRITICAL_ESCALATION_MINUTES),
        AlertSeverity::High => opened + Duration::minutes(HIGH_ESCALATION_MINUTES),
        AlertSeverity::Routine => {
            let mut day = manila_today(opened) + Duration::days(1);
            while !is_working_day(day) {
                day += Duration::days(1);
            }
            let local = day.and_hms_opt(ROUTINE_ESCALATION_HOUR, 0, 0).expect("a valid hour");
            manila().from_local_datetime(&local).single().expect("Manila has no daylight saving").with_timezone(&Utc)
        }
    }
}

/// Whether quiet hours apply: only routine notifications are held back, never Critical or High.
pub fn quiet_now(now: DateTime<Utc>, severity: AlertSeverity) -> bool {
    use chrono::Timelike;
    let hour = now.with_timezone(&manila()).hour();
    let (from, to) = QUIET_HOURS;
    severity == AlertSeverity::Routine && (hour >= from || hour < to)
}

/// The deadline an alert is ordered by: its own due time, else its escalation time.
pub fn deadline(due_at: Option<DateTime<Utc>>, escalation_due_at: DateTime<Utc>) -> DateTime<Utc> {
    due_at.unwrap_or(escalation_due_at)
}

// ------------------------------------------------------------------ reports (JSON and CSV)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    Daily,
    Weekly,
    Monthly,
}
text_enum!(ReportKind { Daily, Weekly, Monthly });

impl ReportKind {
    /// `daily`, `weekly` or `monthly` in the URL.
    pub fn from_path(s: &str) -> Option<ReportKind> {
        Self::ALL.iter().copied().find(|k| k.key().eq_ignore_ascii_case(s))
    }
}

/// One figure. `value` is `None` when there is no data: shown as "No data", never as 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    pub key: String,
    pub label: String,
    pub value: Option<f64>,
    /// A rate between 0 and 1, shown as a percentage.
    pub percent: bool,
    pub note: String,
}

impl Metric {
    pub fn count(key: &str, label: &str, value: Option<i64>) -> Metric {
        Metric { key: key.into(), label: label.into(), value: value.map(|v| v as f64), percent: false, note: String::new() }
    }

    pub fn rate(key: &str, label: &str, num: i64, den: i64, note: &str) -> Metric {
        Metric { key: key.into(), label: label.into(), value: (den > 0).then(|| num as f64 / den as f64), percent: true, note: note.into() }
    }

    pub fn display(&self) -> String {
        match self.value {
            None => "No data".into(),
            Some(v) if self.percent => format!("{:.0}%", v * 100.0),
            Some(v) => format!("{v:.0}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Breakdown {
    pub label: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportSection {
    pub title: String,
    pub metrics: Vec<Metric>,
    pub breakdown: Vec<Breakdown>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidentialReport {
    pub kind: ReportKind,
    pub date: NaiveDate,
    /// First and last day the report covers (Manila dates).
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub generated_at: DateTime<Utc>,
    /// When the imported snapshot was taken; `None` when nothing was imported.
    pub snapshot_exported_at: Option<DateTime<Utc>>,
    pub sections: Vec<ReportSection>,
}

/// A CSV cell: a cell starting with `=`, `+`, `-` or `@` (or a tab or return) is prefixed with `'` so a
/// spreadsheet never runs it as a formula; quoted when it holds a comma, quote or line break.
pub fn csv_cell(s: &str) -> String {
    let guarded = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

impl ResidentialReport {
    /// The report as CSV: a confidentiality line and the generation time first, then one row per figure.
    pub fn csv(&self) -> String {
        let mut out = format!("Confidential: internal\r\nGenerated at,{}\r\n", csv_cell(&self.generated_at.to_rfc3339()));
        out.push_str(&format!("Report,{}\r\nFrom,{}\r\nTo,{}\r\nSection,Item,Value,Note\r\n", self.kind.key(), self.from, self.to));
        for s in &self.sections {
            for m in &s.metrics {
                out.push_str(&[csv_cell(&s.title), csv_cell(&m.label), csv_cell(&m.display()), csv_cell(&m.note)].join(","));
                out.push_str("\r\n");
            }
            for b in &s.breakdown {
                out.push_str(&[csv_cell(&s.title), csv_cell(&b.label), b.count.to_string(), String::new()].join(","));
                out.push_str("\r\n");
            }
        }
        out
    }
}

// ------------------------------------------------------------------ API types

/// A person-entered work order (a native order starts as a Draft, or Planned with a date).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderNew {
    pub zone_id: Uuid,
    pub activity_type_id: Option<Uuid>,
    pub scheduled_date: Option<NaiveDate>,
    pub estimated_minutes: Option<i32>,
    /// Zone-wide stays explicit: it never implies that every room was inspected.
    #[serde(default)]
    pub zone_wide: bool,
    #[serde(default)]
    pub room_ids: Vec<Uuid>,
    /// Custom task labels; empty takes the activity's presets.
    #[serde(default)]
    pub task_labels: Vec<String>,
    #[serde(default)]
    pub assignee_ids: Vec<Uuid>,
    #[serde(default)]
    pub notes: String,
    /// Who reported it, for a kiosk or paper hand-off (as opposed to who entered it).
    #[serde(default)]
    pub reporter: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderPatch {
    pub version: i32,
    pub scheduled_date: Option<NaiveDate>,
    pub estimated_minutes: Option<i32>,
    pub zone_wide: Option<bool>,
    pub room_ids: Option<Vec<Uuid>>,
    pub assignee_ids: Option<Vec<Uuid>>,
    pub notes: Option<String>,
    pub reporter: Option<String>,
    /// When the work really started and ended (separate from when it was entered).
    pub actual_start: Option<DateTime<Utc>>,
    pub actual_end: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionRequest {
    pub to: WorkLifecycle,
    pub reason: Option<String>,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskView {
    pub id: Uuid,
    pub label: String,
    pub sort_order: i32,
    pub done: bool,
    pub done_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderView {
    pub id: Uuid,
    pub zone_id: Option<Uuid>,
    pub origin: String,
    /// `None` for imported history, which keeps its own status.
    pub lifecycle: Option<String>,
    pub version: i32,
    pub zone_wide: bool,
    pub activity_type_id: Option<Uuid>,
    pub scheduled_date: Option<NaiveDate>,
    pub estimated_minutes: Option<i32>,
    pub actual_start: Option<DateTime<Utc>>,
    pub actual_end: Option<DateTime<Utc>>,
    pub room_ids: Vec<Uuid>,
    pub assignee_ids: Vec<Uuid>,
    pub from_plan_id: Option<Uuid>,
    pub tasks: Vec<TaskView>,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanMatchRow {
    pub id: Uuid,
    pub plan_id: Uuid,
    pub work_order_id: Uuid,
    pub score: i32,
    pub reasons: Vec<String>,
    pub status: String,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
    pub plan_date: Option<NaiveDate>,
    pub order_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecideRequest {
    pub confirm: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconcileResult {
    /// Candidates now waiting for a person to decide.
    pub candidates: i64,
    /// Of those, new in this run.
    pub added: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckEntry {
    pub key: String,
    pub label: String,
    pub description: String,
    pub event_trigger: Option<String>,
    /// A suggestion until the owner approves it.
    pub proposed: bool,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckUpdate {
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub event_trigger: Option<String>,
    pub proposed: bool,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefinitionNew {
    pub zone_id: Uuid,
    pub room_id: Option<Uuid>,
    pub equipment_id: Option<Uuid>,
    pub check_key: String,
    pub frequency_days: Option<i32>,
    #[serde(default)]
    pub method: String,
    /// Left empty until a qualified person enters them; never defaulted.
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    pub unit: Option<String>,
    pub responsible_user_id: Option<Uuid>,
    pub next_due: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DefinitionPatch {
    pub version: i32,
    pub frequency_days: Option<i32>,
    pub method: Option<String>,
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    pub unit: Option<String>,
    pub responsible_user_id: Option<Uuid>,
    pub next_due: Option<NaiveDate>,
    pub active: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefinitionRow {
    pub id: Uuid,
    pub zone_id: Uuid,
    pub zone_name: Option<String>,
    pub room_id: Option<Uuid>,
    pub equipment_id: Option<Uuid>,
    pub check_key: String,
    pub check_label: String,
    pub frequency_days: Option<i32>,
    pub method: String,
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    pub unit: Option<String>,
    pub responsible_user_id: Option<Uuid>,
    pub next_due: Option<NaiveDate>,
    pub active: bool,
    pub version: i32,
    pub last_evidence: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationNew {
    pub observed_at: DateTime<Utc>,
    pub result_kind: ResultKind,
    pub passed: Option<bool>,
    pub value: Option<f64>,
    pub reason: Option<String>,
    #[serde(default)]
    pub note: String,
    /// Who reported it, for a kiosk or paper hand-off.
    #[serde(default)]
    pub reporter: String,
    /// The severity of the finding a failed check or an out-of-range reading creates (High unless set).
    pub finding_severity: Option<FindingSeverity>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationRow {
    pub id: Uuid,
    pub definition_id: Uuid,
    pub zone_id: Uuid,
    pub observed_at: DateTime<Utc>,
    pub entered_at: DateTime<Utc>,
    pub result_kind: ResultKind,
    pub passed: Option<bool>,
    pub value: Option<f64>,
    pub reason: Option<String>,
    pub needs_review: bool,
    /// Set when the observation created a finding.
    pub finding_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingNew {
    pub zone_id: Uuid,
    pub room_id: Option<Uuid>,
    pub equipment_id: Option<Uuid>,
    pub observation_id: Option<Uuid>,
    pub work_order_id: Option<Uuid>,
    pub severity: FindingSeverity,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingRow {
    pub id: Uuid,
    pub zone_id: Uuid,
    pub zone_name: Option<String>,
    pub room_id: Option<Uuid>,
    pub equipment_id: Option<Uuid>,
    pub observation_id: Option<Uuid>,
    pub work_order_id: Option<Uuid>,
    pub severity: FindingSeverity,
    pub status: FindingStatus,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub verified_at: Option<DateTime<Utc>>,
    pub version: i32,
}

/// Resolving or verifying a finding or an alert: the version read, and a note.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ActionRequest {
    pub version: i32,
    #[serde(default)]
    pub note: String,
    /// For assign: who now owns the alert.
    pub owner_user_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlertRow {
    pub id: Uuid,
    pub rule: AlertRule,
    pub entity: String,
    pub entity_id: Uuid,
    pub occurrence: String,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
    pub severity: AlertSeverity,
    pub lifecycle: AlertLifecycle,
    pub due_at: Option<DateTime<Utc>>,
    pub escalation_due_at: DateTime<Utc>,
    pub evidence: serde_json::Value,
    pub owner_user_id: Option<Uuid>,
    pub next_action: String,
    pub opened_at: DateTime<Utc>,
    pub acknowledged_at: Option<DateTime<Utc>>,
    pub assigned_at: Option<DateTime<Utc>>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub verified_at: Option<DateTime<Utc>>,
    pub reopened_count: i32,
    pub version: i32,
    /// Quiet hours hold back a routine alert's notification (the dashboard still lists it).
    #[serde(default)]
    pub quiet: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SweepSummary {
    pub created: i64,
    pub reopened: i64,
    pub kept: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorkLifecycle::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn the_happy_path_and_every_other_edge() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let ok = |from, to, reason: &str| check_transition(from, to, reason, a, Some(b), true);
        for (from, to) in [(Draft, Planned), (Planned, Assigned), (Assigned, InProgress), (InProgress, Submitted), (Submitted, Verified), (Verified, Closed)] {
            assert_eq!(ok(from, to, ""), Ok(()), "{from:?} -> {to:?}");
        }
        // Everything else is refused.
        let allowed = [(Draft, Planned), (Planned, Assigned), (Assigned, InProgress), (InProgress, Submitted), (Submitted, Verified), (Verified, Closed), (Submitted, InProgress)];
        for from in WorkLifecycle::ALL {
            for to in WorkLifecycle::ALL {
                let blocking = matches!(to, Blocked | Deferred) && from.is_open();
                let back = matches!(from, Blocked | Deferred) && *to == Planned;
                if !allowed.contains(&(*from, *to)) && !blocking && !back {
                    assert!(ok(*from, *to, "because").is_err(), "{from:?} -> {to:?} must be refused");
                }
            }
        }
        assert!(ok(Draft, Verified, "x").is_err() && ok(Closed, Planned, "x").is_err());
    }

    #[test]
    fn blocked_deferred_and_qa_rejection_need_a_reason_and_return_to_planned() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        for from in [Draft, Planned, Assigned, InProgress, Submitted] {
            for to in [Blocked, Deferred] {
                assert!(check_transition(from, to, "  ", a, None, false).is_err(), "{from:?} -> {to:?} needs a reason");
                assert_eq!(check_transition(from, to, "Access refused", a, None, false), Ok(()));
            }
        }
        for from in [Verified, Closed, Blocked, Deferred] {
            assert!(check_transition(from, Blocked, "x", a, None, false).is_err(), "{from:?} is not open");
        }
        assert_eq!(check_transition(Blocked, Planned, "", a, None, false), Ok(()));
        assert_eq!(check_transition(Deferred, Planned, "", a, None, false), Ok(()));
        // QA rejection.
        assert!(check_transition(Submitted, InProgress, "", a, Some(b), true).is_err());
        assert_eq!(check_transition(Submitted, InProgress, "Redo the sealant", a, Some(b), true), Ok(()));
    }

    #[test]
    fn verifying_needs_the_right_and_a_different_person_from_the_submitter() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert!(check_transition(Submitted, Verified, "", b, Some(b), true).is_err(), "not the person who submitted");
        assert!(check_transition(Submitted, Verified, "", a, Some(b), false).is_err(), "needs the permission");
        assert_eq!(check_transition(Submitted, Verified, "", a, Some(b), true), Ok(()));
        // Imported history: only a confirmation, only with the right.
        assert!(check_historical_transition(Planned, true).is_err() && check_historical_transition(Closed, true).is_err());
        assert!(check_historical_transition(Verified, false).is_err());
        assert_eq!(check_historical_transition(Verified, true), Ok(()));
        assert!(Submitted.is_completed() && Closed.is_completed() && !InProgress.is_completed());
        assert!(WorkLifecycle::ALL.iter().all(|l| WorkLifecycle::parse(l.key()) == Some(*l)));
    }

    #[test]
    fn observation_rules_match_the_table_checks() {
        use ResultKind::*;
        assert!(validate_observation(PassFail, None, None, "").is_err());
        assert!(validate_observation(PassFail, Some(false), None, "").is_ok());
        assert!(validate_observation(Numeric, None, None, "").is_err());
        assert!(validate_observation(Numeric, None, Some(f64::NAN), "").is_err());
        assert!(validate_observation(Numeric, None, Some(3.5), "").is_ok());
        for k in [NotAccessible, NotApplicable] {
            assert!(validate_observation(k, None, None, "  ").is_err(), "{k:?} needs a reason");
            assert!(validate_observation(k, None, None, "Locked").is_ok());
        }
        assert!(validate_observation(Observation, None, None, "").is_ok());
    }

    #[test]
    fn evidence_findings_and_the_schedule_follow_the_result() {
        use ResultKind::*;
        let range = (Some(10.0), Some(20.0));
        assert!(counts_as_evidence(Observation, None, None, None, None));
        assert!(counts_as_evidence(PassFail, Some(true), None, None, None) && !counts_as_evidence(PassFail, Some(false), None, None, None));
        assert!(counts_as_evidence(Numeric, None, Some(15.0), range.0, range.1) && !counts_as_evidence(Numeric, None, Some(25.0), range.0, range.1));
        assert!(!counts_as_evidence(NotAccessible, None, None, None, None) && !counts_as_evidence(NotApplicable, None, None, None, None));
        assert!(needs_finding(PassFail, Some(false), None, None, None) && !needs_finding(PassFail, Some(true), None, None, None));
        assert!(needs_finding(Numeric, None, Some(25.0), range.0, range.1) && needs_finding(Numeric, None, Some(9.99), range.0, range.1));
        assert!(!needs_finding(Numeric, None, Some(10.0), range.0, range.1) && !needs_finding(Numeric, None, Some(20.0), range.0, range.1), "the bounds are in range");
        assert!(!needs_finding(Numeric, None, Some(1e9), None, None), "no range entered, nothing can fail");
        assert!(needs_finding(Numeric, None, Some(5.0), Some(10.0), None) && !needs_finding(Numeric, None, Some(5.0), None, Some(10.0)));
        assert!(!needs_finding(Observation, None, None, None, None) && !needs_finding(NotAccessible, None, None, None, None));
        assert!(advances_schedule(PassFail) && !advances_schedule(NotAccessible) && !advances_schedule(NotApplicable));
        assert_eq!(next_due_after(d("2026-12-06"), Some(30)), Some(d("2027-01-05")));
        assert_eq!(next_due_after(d("2026-12-06"), None), None);
        assert_eq!(next_due_after(d("2026-12-06"), Some(0)), None);
    }

    #[test]
    fn aging_boundaries_zone_thresholds_and_no_evidence() {
        let today = d("2026-12-31");
        let ago = |n: i64| Some(today - Duration::days(n));
        assert_eq!(inspection_aging(None, today, Some(1), Some(2)), Aging::Unknown, "no evidence is never OK and never overdue");
        assert_eq!(inspection_aging(ago(20), today, None, None), Aging::Current);
        assert_eq!(inspection_aging(ago(21), today, None, None), Aging::Warning, "warning at the 21st day");
        assert_eq!(inspection_aging(ago(29), today, None, None), Aging::Warning);
        assert_eq!(inspection_aging(ago(30), today, None, None), Aging::Overdue, "overdue at the 30th day");
        // The zone's own thresholds win over the defaults.
        assert_eq!(inspection_aging(ago(14), today, Some(14), Some(60)), Aging::Warning);
        assert_eq!(inspection_aging(ago(40), today, Some(14), Some(60)), Aging::Warning);
        assert_eq!(inspection_aging(ago(60), today, Some(14), Some(60)), Aging::Overdue);
        assert_eq!(inspection_aging(ago(25), today, None, Some(60)), Aging::Warning, "one threshold set, the other default");
        assert_eq!(inspection_aging(Some(today + Duration::days(3)), today, None, None), Aging::Current, "a future date is not old");
    }

    #[test]
    fn plan_matches_need_close_dates_and_shared_rooms_or_labels() {
        assert_eq!(plan_match(8, 2, 2), None);
        assert_eq!(plan_match(-8, 2, 2), None);
        assert_eq!(plan_match(0, 0, 0), None, "same zone and activity alone is not enough");
        let (score, reasons) = plan_match(0, 1, 1).unwrap();
        assert_eq!(score, 100);
        assert!(reasons.iter().any(|r| r.contains("room")) && reasons.iter().any(|r| r.contains("label")));
        assert_eq!(plan_match(-7, 1, 0).unwrap().0, 40 + 6 + 20, "a week apart still matches");
        assert!(plan_match(3, 1, 0).unwrap().0 > plan_match(6, 1, 0).unwrap().0, "nearer dates score higher");
    }

    #[test]
    fn the_sweep_creates_keeps_and_reopens() {
        use AlertLifecycle::*;
        assert_eq!(sweep_action(None), SweepAction::Create);
        for l in [Open, Acknowledged, Assigned] {
            assert_eq!(sweep_action(Some(l)), SweepAction::Keep, "{l:?} is kept, never duplicated");
        }
        for l in [Resolved, Verified] {
            assert_eq!(sweep_action(Some(l)), SweepAction::Reopen, "{l:?} reopens when the condition returns");
        }
    }

    #[test]
    fn alert_moves_acknowledging_never_resolves_and_the_verifier_differs() {
        use AlertLifecycle::*;
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(check_alert_move(Open, Acknowledged, "", a, None), Ok(()));
        assert!(Acknowledged.is_open() && Assigned.is_open() && !Resolved.is_open());
        assert!(check_alert_move(Open, Resolved, " ", a, None).is_err(), "resolving needs a note");
        assert_eq!(check_alert_move(Acknowledged, Resolved, "Fixed the seal", a, None), Ok(()));
        assert!(check_alert_move(Open, Verified, "", a, None).is_err(), "verify only after resolve");
        assert!(check_alert_move(Resolved, Verified, "", a, Some(a)).is_err(), "not the resolver");
        assert_eq!(check_alert_move(Resolved, Verified, "", b, Some(a)), Ok(()));
        assert!(check_alert_move(Resolved, Acknowledged, "", a, None).is_err() && check_alert_move(Verified, Resolved, "x", a, None).is_err());
    }

    #[test]
    fn escalation_targets_and_quiet_hours() {
        // Wednesday 2026-12-02 10:00 Manila.
        let opened = at("2026-12-02T02:00:00Z");
        assert_eq!(escalation_due(opened, AlertSeverity::Critical), at("2026-12-02T02:15:00Z"));
        assert_eq!(escalation_due(opened, AlertSeverity::High), at("2026-12-02T04:00:00Z"));
        assert_eq!(escalation_due(opened, AlertSeverity::Routine), at("2026-12-03T01:00:00Z"), "next day 09:00 Manila");
        // Friday evening 2026-12-04 20:00 Manila: the next working day is Monday.
        assert_eq!(escalation_due(at("2026-12-04T12:00:00Z"), AlertSeverity::Routine), at("2026-12-07T01:00:00Z"));
        // 23:30 Manila on Friday: the Manila day decides, so still Monday.
        assert_eq!(escalation_due(at("2026-12-04T15:30:00Z"), AlertSeverity::Routine), at("2026-12-07T01:00:00Z"), "Fri 23:30 Manila -> Mon");
        // 00:30 Manila on Saturday (16:30Z Friday): the Manila date is already Saturday.
        assert_eq!(escalation_due(at("2026-12-04T16:30:00Z"), AlertSeverity::Routine), at("2026-12-07T01:00:00Z"));
        // Quiet hours: 21:00-06:00 Manila, routine only.
        assert!(quiet_now(at("2026-12-02T13:00:00Z"), AlertSeverity::Routine), "21:00 Manila");
        assert!(quiet_now(at("2026-12-01T21:59:00Z"), AlertSeverity::Routine), "05:59 Manila");
        assert!(!quiet_now(at("2026-12-01T22:00:00Z"), AlertSeverity::Routine), "06:00 Manila");
        assert!(!quiet_now(at("2026-12-02T12:59:00Z"), AlertSeverity::Routine), "20:59 Manila");
        assert!(!quiet_now(at("2026-12-02T14:00:00Z"), AlertSeverity::Critical), "never Critical");
        assert!(!quiet_now(at("2026-12-02T14:00:00Z"), AlertSeverity::High));
        assert_eq!(deadline(None, opened), opened);
        assert_eq!(deadline(Some(at("2026-12-01T00:00:00Z")), opened), at("2026-12-01T00:00:00Z"));
        assert!(AlertSeverity::Critical < AlertSeverity::High && AlertSeverity::High < AlertSeverity::Routine, "sorts severity first");
    }

    #[test]
    fn the_local_midnight_is_the_day_boundary() {
        // 15:59:59 UTC is 23:59:59 Manila; one second later it is the next day.
        assert_eq!(manila_today(at("2026-12-05T15:59:59Z")), d("2026-12-05"));
        assert_eq!(manila_today(at("2026-12-05T16:00:00Z")), d("2026-12-06"));
        assert_eq!(rule_severity(AlertRule::Critical, false), AlertSeverity::Critical);
        assert_eq!(rule_severity(AlertRule::InspectionAging, true), AlertSeverity::High);
        assert_eq!(rule_severity(AlertRule::InspectionAging, false), AlertSeverity::Routine);
        assert_eq!(rule_severity(AlertRule::DueToday, false), AlertSeverity::Routine);
        assert!(AlertRule::ALL.iter().all(|r| AlertRule::parse(r.key()) == Some(*r)));
    }

    #[test]
    fn the_csv_guards_formulas_and_shows_no_data_not_zero() {
        for bad in ["=1+1", "+1", "-1", "@SUM(A1)"] {
            assert_eq!(csv_cell(bad), format!("'{bad}"), "{bad}");
        }
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("=\"x\",1"), "\"'=\"\"x\"\",1\"", "guarded before quoting");
        let none = Metric::count("m", "Missing", None);
        let zero = Metric::count("z", "Zero", Some(0));
        assert_eq!((none.display().as_str(), zero.display().as_str()), ("No data", "0"));
        assert_eq!(Metric::rate("r", "Rate", 0, 0, "").display(), "No data", "no eligible tasks is not 0%");
        assert_eq!(Metric::rate("r", "Rate", 0, 4, "").display(), "0%");
        assert_eq!(Metric::rate("r", "Rate", 3, 4, "").display(), "75%");
        let report = ResidentialReport {
            kind: ReportKind::Daily,
            date: d("2026-12-06"),
            from: d("2026-12-06"),
            to: d("2026-12-06"),
            generated_at: at("2026-12-06T01:00:00Z"),
            snapshot_exported_at: None,
            sections: vec![ReportSection { title: "=Totals".into(), metrics: vec![none, zero], breakdown: vec![Breakdown { label: "-roster".into(), count: 2 }] }],
        };
        let csv = report.csv();
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(lines[0], "Confidential: internal");
        assert!(lines[1].starts_with("Generated at,2026-12-06T01:00:00"));
        assert!(csv.contains("'=Totals,Missing,No data,"), "{csv}");
        assert!(csv.contains("'=Totals,Zero,0,"));
        assert!(csv.contains("'=Totals,'-roster,2,"), "every cell is guarded");
        assert_eq!(ReportKind::from_path("weekly"), Some(ReportKind::Weekly));
        assert_eq!(ReportKind::from_path("yearly"), None);
    }

    #[test]
    fn the_suggested_checks_are_the_proposed_catalogue() {
        let keys: Vec<_> = SUGGESTED_CHECKS.iter().map(|c| c.0).collect();
        assert_eq!(keys.len(), 14);
        for k in ["leaks", "condensation", "mould", "cracks", "ceilings", "sealants", "waterproofing", "drainage", "paint", "locks", "hvac", "electrical", "typhoon_pre", "typhoon_post"] {
            assert!(keys.contains(&k), "{k}");
        }
        assert!(SUGGESTED_CHECKS.iter().all(|c| c.3.is_some() == c.0.starts_with("typhoon")));
        assert_eq!((CRITICAL_ESCALATION_MINUTES, HIGH_ESCALATION_MINUTES, AGING_WARNING_DEFAULT_DAYS, AGING_OVERDUE_DEFAULT_DAYS, PLAN_MATCH_DAYS), (15, 120, 21, 30, 7));
    }
}
