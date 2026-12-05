//! Phase 6: maintenance alerts (persisted, deduplicated, escalating) and
//! report snapshots. Alerts are internal and filtered by permission; they are
//! not sent through the role-wide notification centre.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::maintenance::{Priority, WorkStatus};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AlertRule {
    MissedInspection,
    UnacknowledgedConcern,
    OverdueConcern,
    StaleWork,
    UnverifiedWork,
    ServiceDue,
    CertificateDue,
    OutOfLimitReading,
    MissedPreventive,
    OpenIncident,
    VacantDuty,
    AwaitingMaterials,
    OverdueWorkOrder,
    Recurrence,
}

impl AlertRule {
    pub fn label(self) -> &'static str {
        match self {
            AlertRule::MissedInspection => "Missed inspection",
            AlertRule::UnacknowledgedConcern => "Concern not yet triaged",
            AlertRule::OverdueConcern => "Concern past its target date",
            AlertRule::StaleWork => "Work order with no progress",
            AlertRule::UnverifiedWork => "Completed work not verified",
            AlertRule::ServiceDue => "Service due",
            AlertRule::CertificateDue => "Certificate expiring",
            AlertRule::OutOfLimitReading => "Reading outside limits, no retest",
            AlertRule::MissedPreventive => "Missed preventive task",
            AlertRule::OpenIncident => "Incident still open",
            AlertRule::VacantDuty => "Overnight Duty post unfilled",
            AlertRule::AwaitingMaterials => "Waiting for materials, approval or a contractor",
            AlertRule::OverdueWorkOrder => "Work order past its target date",
            AlertRule::Recurrence => "Recurring problem",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaintAlert {
    pub id: Uuid,
    pub rule: AlertRule,
    pub record_id: Uuid,
    /// rule:record:window; one alert per key, ever.
    pub dedupe_key: String,
    pub priority: Priority,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub area_id: Option<Uuid>,
    #[serde(default)]
    pub link: String,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    #[serde(default)]
    pub escalation_level: i32,
    #[serde(default)]
    pub escalated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub acknowledged_by: Option<Uuid>,
    #[serde(default)]
    pub acknowledged_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub snoozed_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub snooze_reason: String,
    #[serde(default)]
    pub snoozed_by: Option<Uuid>,
    #[serde(default)]
    pub resolved_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub version: i32,
}

impl MaintAlert {
    pub fn is_live(&self, now: DateTime<Utc>) -> bool {
        self.resolved_at.is_none() && self.snoozed_until.is_none_or(|s| s <= now)
    }
    /// Critical enough to show in every workspace: P1, or escalated and not yet acknowledged.
    pub fn is_critical(&self, now: DateTime<Utc>) -> bool {
        self.is_live(now) && self.acknowledged_at.is_none() && (self.priority == Priority::P1 || self.escalation_level > 0)
    }
}

/// Acknowledgment targets by priority (proposed: P1 5 min, P2 30 min, P3 one
/// day, P4 three days). Stored in the estate settings so the office can change them.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct AlertTargets {
    pub p1_minutes: i64,
    pub p2_minutes: i64,
    pub p3_minutes: i64,
    pub p4_minutes: i64,
}

impl Default for AlertTargets {
    fn default() -> Self {
        AlertTargets { p1_minutes: 5, p2_minutes: 30, p3_minutes: 24 * 60, p4_minutes: 3 * 24 * 60 }
    }
}

impl AlertTargets {
    pub fn ack_within(&self, p: Priority) -> Duration {
        Duration::minutes(match p {
            Priority::P1 => self.p1_minutes,
            Priority::P2 => self.p2_minutes,
            Priority::P3 => self.p3_minutes,
            Priority::P4 => self.p4_minutes,
        }
        .max(1))
    }
}

/// How far an unacknowledged alert has escalated: one level for each full
/// target period since it was first seen (escalating never resets its age), up to 3.
pub fn escalation_level(first_seen: DateTime<Utc>, now: DateTime<Utc>, target: Duration) -> i32 {
    let periods = (now - first_seen).num_seconds() / target.num_seconds().max(1);
    periods.clamp(0, 3) as i32
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum SnapshotKind {
    Morning,
    Evening,
    Weekly,
    Monthly,
}

impl SnapshotKind {
    pub const ALL: [SnapshotKind; 4] = [SnapshotKind::Morning, SnapshotKind::Evening, SnapshotKind::Weekly, SnapshotKind::Monthly];
    pub fn label(self) -> &'static str {
        match self {
            SnapshotKind::Morning => "06:00 night turnover",
            SnapshotKind::Evening => "18:00 daily maintenance",
            SnapshotKind::Weekly => "Weekly (prior week)",
            SnapshotKind::Monthly => "Monthly (prior month)",
        }
    }
    /// Local hour and minute the scheduler takes it (proposed times, PLAN 8).
    pub fn scheduled_time(self) -> (u32, u32) {
        match self {
            SnapshotKind::Morning => (6, 0),
            SnapshotKind::Evening => (18, 0),
            SnapshotKind::Weekly => (7, 0),
            SnapshotKind::Monthly => (8, 0),
        }
    }
    /// Whether the scheduler takes this kind on `day`.
    pub fn runs_on(self, day: NaiveDate) -> bool {
        match self {
            SnapshotKind::Morning | SnapshotKind::Evening => true,
            SnapshotKind::Weekly => day.weekday().num_days_from_monday() == 0,
            SnapshotKind::Monthly => day.day() == 1,
        }
    }
    /// The last day before `day` that the scheduler takes this kind: yesterday,
    /// the last Monday or the last 1st (a run a stopped server may have missed).
    pub fn previous_run(self, day: NaiveDate) -> NaiveDate {
        let yesterday = day - Duration::days(1);
        match self {
            SnapshotKind::Morning | SnapshotKind::Evening => yesterday,
            SnapshotKind::Weekly => yesterday - Duration::days(yesterday.weekday().num_days_from_monday() as i64),
            SnapshotKind::Monthly => yesterday.with_day(1).unwrap_or(yesterday),
        }
    }
    /// The days a snapshot taken on `day` covers: the duty night that ends
    /// that morning, the day itself, the prior ISO week or the prior month.
    pub fn period(self, day: NaiveDate) -> (NaiveDate, NaiveDate) {
        match self {
            SnapshotKind::Morning => (day - Duration::days(1), day),
            SnapshotKind::Evening => (day, day),
            SnapshotKind::Weekly => {
                let start = day - Duration::days(day.weekday().num_days_from_monday() as i64 + 7);
                (start, start + Duration::days(6))
            }
            SnapshotKind::Monthly => {
                let last = day.with_day(1).unwrap_or(day) - Duration::days(1);
                (last.with_day(1).unwrap_or(last), last)
            }
        }
    }
    /// One period key per kind (a later snapshot of the same period is a new revision).
    pub fn period_key(self, day: NaiveDate) -> String {
        let (start, _) = self.period(day);
        match self {
            SnapshotKind::Morning => format!("{day} 06:00"),
            SnapshotKind::Evening => format!("{day} 18:00"),
            SnapshotKind::Weekly => format!("{}-W{:02}", start.iso_week().year(), start.iso_week().week()),
            SnapshotKind::Monthly => format!("{}-{:02}", start.year(), start.month()),
        }
    }
}

/// Counts for the dashboard and for frozen report snapshots. "In period"
/// counts cover the snapshot's days; the others are the state when taken.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct MaintStats {
    // Inspection coverage (kept separate from condition).
    pub inspections_due: i64,
    pub inspections_encoded: i64,
    pub inspections_partial: i64,
    pub inspections_missed: i64,
    pub inspections_pending: i64,
    // Condition.
    pub defects_found: i64,
    // Concerns, now.
    pub concerns_open: [i64; 4],
    pub concerns_overdue: i64,
    pub concerns_aged_7: i64,
    pub concerns_aged_30: i64,
    pub concerns_closed_in_period: i64,
    pub decisions_waiting_owner: i64,
    // Work and accountability.
    pub work_open: i64,
    pub work_awaiting_verification: i64,
    pub work_closed_in_period: i64,
    pub contributions_in_period: i64,
    pub contribution_hours_in_period: f64,
    pub contributors_in_period: i64,
    pub verifications_passed_in_period: i64,
    pub verifications_failed_in_period: i64,
    // Preventive maintenance.
    pub pm_due: i64,
    pub pm_due_in_period: i64,
    pub pm_done_in_period: i64,
    pub pm_done_on_time_in_period: i64,
    pub pm_missed: i64,
    // Equipment.
    pub readings_out_of_limit_in_period: i64,
    pub equipment_out_of_service: i64,
    pub service_due_7d: i64,
    pub certificates_expiring_30d: i64,
    // Incidents: restricted, so absent for people without an incident permission.
    pub incidents_open: Option<i64>,
    pub incidents_in_period: Option<i64>,
    // Alerts.
    pub alerts_live: i64,
    pub alerts_escalated: i64,
    // The incident alerts' share of the two above: restricted, like the incident
    // counts. Absent when incidents weren't counted and in older reports.
    pub incident_alerts_live: Option<i64>,
    pub incident_alerts_escalated: Option<i64>,
}

/// A percentage, or None (shown as N/A) when nothing was due.
pub fn pct(n: i64, d: i64) -> Option<f64> {
    (d > 0).then(|| (n as f64) * 100.0 / (d as f64))
}

impl MaintStats {
    /// Complete encodings over inspections due; missing and partial forms don't count.
    pub fn inspection_completion(&self) -> Option<f64> {
        pct(self.inspections_encoded, self.inspections_due)
    }
    /// Forms encoded at all (complete or partial) over inspections due.
    pub fn inspection_coverage(&self) -> Option<f64> {
        pct(self.inspections_encoded + self.inspections_partial, self.inspections_due)
    }
    /// Preventive tasks done within their window over tasks due in the period.
    pub fn pm_compliance(&self) -> Option<f64> {
        pct(self.pm_done_on_time_in_period, self.pm_due_in_period)
    }
    /// A critical risk shows above any favourable score.
    pub fn critical_risk(&self) -> bool {
        self.concerns_open[0] > 0 || self.alerts_escalated > 0
    }
    /// As someone without an incident permission may see it: no incident
    /// counts, and incident alerts left out of the alert counts and critical risk.
    pub fn hide_incidents(&mut self) {
        self.incidents_open = None;
        self.incidents_in_period = None;
        self.alerts_live -= self.incident_alerts_live.take().unwrap_or(0);
        self.alerts_escalated -= self.incident_alerts_escalated.take().unwrap_or(0);
    }
    /// The report lines, in order, as printed and exported (critical risk first).
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let p = |v: Option<f64>| v.map(|x| format!("{x:.0}%")).unwrap_or_else(|| "N/A".into());
        let c = &self.concerns_open;
        let mut v: Vec<(&'static str, String)> = vec![
            ("Critical risk", if self.critical_risk() { "YES: an open P1 concern or an escalated alert".into() } else { "None".into() }),
            ("Inspection completion", p(self.inspection_completion())),
            ("Inspection coverage", p(self.inspection_coverage())),
            (
                "Inspections due / complete / partial / missed / pending",
                format!("{} / {} / {} / {} / {}", self.inspections_due, self.inspections_encoded, self.inspections_partial, self.inspections_missed, self.inspections_pending),
            ),
            ("Defects found (condition)", self.defects_found.to_string()),
            ("Open concerns P1 / P2 / P3 / P4", format!("{} / {} / {} / {}", c[0], c[1], c[2], c[3])),
            ("Concerns past their target date", self.concerns_overdue.to_string()),
            ("Concerns open more than 7 / 30 days", format!("{} / {}", self.concerns_aged_7, self.concerns_aged_30)),
            ("Concerns closed in the period", self.concerns_closed_in_period.to_string()),
            ("Concerns waiting in the owner's decision queue", self.decisions_waiting_owner.to_string()),
            ("Open work orders / awaiting verification", format!("{} / {}", self.work_open, self.work_awaiting_verification)),
            ("Work orders closed in the period", self.work_closed_in_period.to_string()),
            (
                "Recorded work in the period (entries / hours / people)",
                format!("{} / {:.1} / {}", self.contributions_in_period, self.contribution_hours_in_period, self.contributors_in_period),
            ),
            ("Verifications in the period (passed / failed)", format!("{} / {}", self.verifications_passed_in_period, self.verifications_failed_in_period)),
            ("Preventive compliance", p(self.pm_compliance())),
            ("Preventive tasks due now / missed", format!("{} / {}", self.pm_due, self.pm_missed)),
            ("Preventive tasks done in the period", self.pm_done_in_period.to_string()),
            ("Readings outside limits in the period", self.readings_out_of_limit_in_period.to_string()),
            ("Equipment out of service", self.equipment_out_of_service.to_string()),
            ("Service due within 7 days / certificates expiring within 30 days", format!("{} / {}", self.service_due_7d, self.certificates_expiring_30d)),
        ];
        if let (Some(open), Some(period)) = (self.incidents_open, self.incidents_in_period) {
            v.push(("Incidents open / in the period (restricted)", format!("{open} / {period}")));
        }
        v.push(("Live alerts / escalated", format!("{} / {}", self.alerts_live, self.alerts_escalated)));
        v
    }
}

/// Open work-order stages, in order: the Maintenance dashboard's repair pipeline.
pub const REPAIR_STAGES: [WorkStatus; 9] = [
    WorkStatus::AwaitingAssessment,
    WorkStatus::Assigned,
    WorkStatus::InProgress,
    WorkStatus::AwaitingMaterials,
    WorkStatus::AwaitingApproval,
    WorkStatus::AwaitingContractor,
    WorkStatus::Mitigated,
    WorkStatus::AwaitingVerification,
    WorkStatus::FailedVerification,
];

/// One zone on the Maintenance dashboard: today's monitor and the zone's own
/// open work (a sub-zone's records count in the sub-zone's row).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ZoneLoad {
    pub area_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    /// Today's primary monitor (a workforce person), if any.
    pub monitor: Option<Uuid>,
    /// Open concerns by priority, P1 to P4.
    pub concerns: [i64; 4],
    /// Open work orders by stage, in `REPAIR_STAGES` order.
    pub repairs: [i64; 9],
    /// Concerns and work orders past their target date.
    pub overdue: i64,
    /// Inspections due today, and how many of their forms are back.
    pub due_today: i64,
    pub back_today: i64,
    /// Inspections due in the six days before today whose form never came back.
    pub missing: i64,
    /// Encoded inspections waiting for someone else's review.
    pub to_review: i64,
    /// The last day an inspection here was done (its form came back).
    pub last_inspected: Option<NaiveDate>,
}

/// How a zone stands on the dashboard, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ZoneHealth {
    Clear,
    Pending,
    Attention,
}

impl ZoneLoad {
    fn stage(&self, s: WorkStatus) -> i64 {
        REPAIR_STAGES.iter().position(|x| *x == s).map_or(0, |i| self.repairs[i])
    }
    pub fn open_concerns(&self) -> i64 {
        self.concerns.iter().sum()
    }
    /// P1 and P2.
    pub fn urgent_concerns(&self) -> i64 {
        self.concerns[0] + self.concerns[1]
    }
    pub fn open_repairs(&self) -> i64 {
        self.repairs.iter().sum()
    }
    /// Assigned, in progress, temporarily mitigated, or back after a failed check.
    pub fn being_repaired(&self) -> i64 {
        [WorkStatus::Assigned, WorkStatus::InProgress, WorkStatus::Mitigated, WorkStatus::FailedVerification].iter().map(|s| self.stage(*s)).sum()
    }
    /// Waiting for materials, approval or a contractor.
    pub fn waiting(&self) -> i64 {
        REPAIR_STAGES.iter().zip(self.repairs).filter(|(s, _)| s.is_waiting()).map(|(_, n)| n).sum()
    }
    pub fn failed_checks(&self) -> i64 {
        self.stage(WorkStatus::FailedVerification)
    }
    /// Attention (red): an open P1/P2 concern, anything past its target date, or a
    /// repair that failed its check. Pending (amber): other open concerns or
    /// repairs, or a missing inspection form. Clear (green): nothing open.
    pub fn health(&self) -> ZoneHealth {
        if self.urgent_concerns() > 0 || self.overdue > 0 || self.failed_checks() > 0 {
            ZoneHealth::Attention
        } else if self.open_concerns() + self.open_repairs() + self.missing > 0 {
            ZoneHealth::Pending
        } else {
            ZoneHealth::Clear
        }
    }
    /// Adds another zone's counts to these (a sub-zone into its parent's total).
    pub fn add(&mut self, o: &ZoneLoad) {
        for (a, b) in self.concerns.iter_mut().zip(o.concerns) {
            *a += b;
        }
        for (a, b) in self.repairs.iter_mut().zip(o.repairs) {
            *a += b;
        }
        self.overdue += o.overdue;
        self.due_today += o.due_today;
        self.back_today += o.back_today;
        self.missing += o.missing;
        self.to_review += o.to_review;
        self.last_inspected = self.last_inspected.max(o.last_inspected);
    }
}

/// The Maintenance dashboard: every zone in reach, and the open incidents for
/// people who may see incidents.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MaintBoard {
    pub zones: Vec<ZoneLoad>,
    pub incidents_open: Option<i64>,
}

/// How each figure is worked out (printed with every report and CSV).
pub const KPI_NOTES: [(&str, &str); 6] = [
    ("Inspection completion", "Complete encodings divided by inspections due in the period. Missing, not returned and partial forms (any blank or not-inspected line) don't count as complete. N/A when nothing was due."),
    ("Inspection coverage", "Forms encoded at all (complete or partial) divided by inspections due. Coverage is reported separately from condition (defects found)."),
    ("Preventive compliance", "Preventive tasks done within their window divided by tasks due in the period. N/A when none were due."),
    ("Critical risk", "Any open P1 concern or any escalated alert not yet acknowledged. It is shown above every score, however good."),
    ("Aging", "Open concerns counted from when they were reported; waiting never resets the age."),
    ("Proposed targets", "95% inspection and preventive compliance; 100% verification, attribution, required testing and shift coverage; zero unattended critical issues and overdue mandatory inspections. Targets are proposals until approved."),
];

pub const CONFIDENTIALITY: &str = "Internal: maintenance office only";

fn first() -> i32 {
    1
}

fn internal() -> String {
    CONFIDENTIALITY.into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReportSnapshot {
    pub id: Uuid,
    pub kind: SnapshotKind,
    pub period_key: String,
    pub period_start: NaiveDate,
    #[serde(default)]
    pub period_end: Option<NaiveDate>,
    pub taken_at: DateTime<Utc>,
    pub stats: MaintStats,
    #[serde(default)]
    pub taken_by: Option<Uuid>,
    /// A later snapshot of the same period is a new revision; earlier ones are kept.
    #[serde(default = "first")]
    pub revision: i32,
    #[serde(default)]
    pub revision_reason: String,
    #[serde(default = "internal")]
    pub confidentiality: String,
    #[serde(default)]
    pub approved_by: Option<Uuid>,
    #[serde(default)]
    pub approved_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escalation_keeps_the_original_age() {
        let t0 = DateTime::parse_from_rfc3339("2026-12-02T00:00:00Z").unwrap().with_timezone(&Utc);
        let target = AlertTargets::default().ack_within(Priority::P2);
        assert_eq!(escalation_level(t0, t0 + Duration::minutes(29), target), 0);
        assert_eq!(escalation_level(t0, t0 + Duration::minutes(30), target), 1);
        assert_eq!(escalation_level(t0, t0 + Duration::minutes(95), target), 3);
        assert_eq!(escalation_level(t0, t0 + Duration::days(9), target), 3, "capped");
        assert_eq!(AlertTargets::default().ack_within(Priority::P1), Duration::minutes(5));
    }

    #[test]
    fn snapshot_periods_cover_the_prior_week_and_month() {
        let d = |m: u32, day: u32| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        // Monday 2026-12-07: the weekly report covers Monday 30 Nov to Sunday 6 Dec.
        assert!(SnapshotKind::Weekly.runs_on(d(12, 7)) && !SnapshotKind::Weekly.runs_on(d(12, 8)));
        assert_eq!(SnapshotKind::Weekly.period(d(12, 7)), (d(11, 30), d(12, 6)));
        assert_eq!(SnapshotKind::Weekly.period_key(d(12, 7)), "2026-W49");
        // 1 December: the monthly report covers November.
        assert!(SnapshotKind::Monthly.runs_on(d(12, 1)));
        assert_eq!(SnapshotKind::Monthly.period(d(12, 1)), (d(11, 1), d(11, 30)));
        assert_eq!(SnapshotKind::Monthly.period_key(d(12, 1)), "2026-11");
        // 06:00 covers the duty night that ends that morning; 18:00 covers the day.
        assert_eq!(SnapshotKind::Morning.period(d(12, 2)), (d(12, 1), d(12, 2)));
        assert_eq!(SnapshotKind::Evening.period_key(d(12, 2)), "2026-12-02 18:00");
        assert_eq!(SnapshotKind::Monthly.scheduled_time(), (8, 0));
    }

    #[test]
    fn the_previous_run_is_the_last_scheduled_day_before_today() {
        let d = |m: u32, day: u32| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        assert_eq!(SnapshotKind::Morning.previous_run(d(12, 1)), d(11, 30));
        assert_eq!(SnapshotKind::Evening.previous_run(d(12, 2)), d(12, 1));
        // Wednesday 2 Dec and Monday 7 Dec both look back to Monday 30 Nov; Tuesday 8 Dec to the 7th.
        assert_eq!(SnapshotKind::Weekly.previous_run(d(12, 2)), d(11, 30));
        assert_eq!(SnapshotKind::Weekly.previous_run(d(12, 7)), d(11, 30));
        assert_eq!(SnapshotKind::Weekly.previous_run(d(12, 8)), d(12, 7));
        // On the 1st it is the 1st of the month before, across a year too.
        assert_eq!(SnapshotKind::Monthly.previous_run(d(12, 2)), d(12, 1));
        assert_eq!(SnapshotKind::Monthly.previous_run(d(12, 1)), d(11, 1));
        assert_eq!(SnapshotKind::Monthly.previous_run(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()), d(12, 1));
        for k in SnapshotKind::ALL {
            assert!(k.runs_on(k.previous_run(d(12, 7))), "{k:?}");
        }
    }

    #[test]
    fn hiding_incidents_takes_incident_alerts_out_of_the_counts() {
        let mut s = MaintStats { incidents_open: Some(1), incidents_in_period: Some(1), alerts_live: 3, alerts_escalated: 1, incident_alerts_live: Some(1), incident_alerts_escalated: Some(1), ..Default::default() };
        assert!(s.critical_risk());
        s.hide_incidents();
        assert_eq!((s.incidents_open, s.incident_alerts_live, s.alerts_live, s.alerts_escalated), (None, None, 2, 0));
        assert!(!s.critical_risk(), "an escalated incident alert is no critical risk for someone who can't see it");
        // Reports taken before the share was kept stay as they are.
        let mut old: MaintStats = serde_json::from_value(serde_json::json!({ "alerts_live": 2, "alerts_escalated": 1 })).unwrap();
        old.hide_incidents();
        assert_eq!((old.alerts_live, old.alerts_escalated), (2, 1));
    }

    #[test]
    fn kpis_are_na_without_a_denominator_and_critical_risk_wins() {
        let mut s = MaintStats::default();
        assert_eq!(s.inspection_completion(), None);
        s.inspections_due = 4;
        s.inspections_encoded = 2;
        s.inspections_partial = 1;
        assert_eq!(s.inspection_completion(), Some(50.0), "partial forms don't count as complete");
        assert_eq!(s.inspection_coverage(), Some(75.0));
        assert!(!s.critical_risk());
        s.concerns_open[0] = 1;
        assert!(s.critical_risk());
        // Older snapshots without the new fields still read.
        let old: MaintStats = serde_json::from_value(serde_json::json!({ "inspections_due": 3, "incidents_open": 2 })).unwrap();
        assert_eq!((old.inspections_due, old.incidents_open), (3, Some(2)));
    }

    #[test]
    fn snoozed_alerts_come_back() {
        let t0 = DateTime::parse_from_rfc3339("2026-12-02T00:00:00Z").unwrap().with_timezone(&Utc);
        let mut a: MaintAlert = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "rule": "OverdueConcern", "record_id": Uuid::nil(), "dedupe_key": "k", "priority": "P3",
            "title": "t", "first_seen_at": t0, "last_seen_at": t0
        }))
        .unwrap();
        assert!(a.is_live(t0));
        a.snoozed_until = Some(t0 + Duration::hours(2));
        assert!(!a.is_live(t0 + Duration::hours(1)));
        assert!(a.is_live(t0 + Duration::hours(2)));
        a.resolved_at = Some(t0);
        assert!(!a.is_live(t0 + Duration::hours(3)));
    }

    #[test]
    fn a_zone_turns_red_amber_or_green() {
        let stage = |s: WorkStatus| REPAIR_STAGES.iter().position(|x| *x == s).unwrap();
        let mut z = ZoneLoad::default();
        assert_eq!(z.health(), ZoneHealth::Clear);
        z.concerns[2] = 1; // P3
        assert_eq!(z.health(), ZoneHealth::Pending);
        z.concerns[1] = 1; // P2
        assert_eq!(z.health(), ZoneHealth::Attention);
        let mut z = ZoneLoad { missing: 1, ..Default::default() };
        assert_eq!(z.health(), ZoneHealth::Pending);
        z.overdue = 1;
        assert_eq!(z.health(), ZoneHealth::Attention);
        let mut z = ZoneLoad::default();
        z.repairs[stage(WorkStatus::AwaitingMaterials)] = 2;
        z.repairs[stage(WorkStatus::InProgress)] = 1;
        assert_eq!((z.health(), z.waiting(), z.being_repaired(), z.open_repairs()), (ZoneHealth::Pending, 2, 1, 3));
        z.repairs[stage(WorkStatus::FailedVerification)] = 1;
        assert_eq!((z.health(), z.being_repaired(), z.failed_checks()), (ZoneHealth::Attention, 2, 1));
    }

    #[test]
    fn a_sub_zone_adds_into_its_parent() {
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d);
        let mut parent = ZoneLoad { concerns: [1, 0, 0, 0], overdue: 1, due_today: 1, last_inspected: day(2), ..Default::default() };
        let child = ZoneLoad { concerns: [0, 0, 2, 0], repairs: [1, 0, 0, 0, 0, 0, 0, 0, 0], due_today: 2, back_today: 1, missing: 1, to_review: 1, last_inspected: day(4), ..Default::default() };
        parent.add(&child);
        assert_eq!((parent.concerns, parent.open_repairs(), parent.overdue), ([1, 0, 2, 0], 1, 1));
        assert_eq!((parent.due_today, parent.back_today, parent.missing, parent.to_review, parent.last_inspected), (3, 1, 1, 1, day(4)));
        parent.add(&ZoneLoad::default());
        assert_eq!(parent.last_inspected, day(4), "a zone never inspected doesn't hide a later round");
    }
}
