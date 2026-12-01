//! Phase 6: maintenance alerts (persisted, deduplicated, escalating) and
//! report snapshots. Alerts are internal and filtered by permission; they are
//! not sent through the role-wide notification centre.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::maintenance::Priority;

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
    pub resolved_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub version: i32,
}

impl MaintAlert {
    pub fn is_live(&self, now: DateTime<Utc>) -> bool {
        self.resolved_at.is_none() && self.snoozed_until.is_none_or(|s| s <= now)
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
    pub fn label(self) -> &'static str {
        match self {
            SnapshotKind::Morning => "06:00 daily",
            SnapshotKind::Evening => "18:00 daily",
            SnapshotKind::Weekly => "Weekly",
            SnapshotKind::Monthly => "Monthly",
        }
    }
    /// One snapshot per kind and period: the day, ISO week or month.
    pub fn period_key(self, day: NaiveDate) -> String {
        match self {
            SnapshotKind::Morning => format!("{day} 06:00"),
            SnapshotKind::Evening => format!("{day} 18:00"),
            SnapshotKind::Weekly => format!("{}-W{:02}", day.iso_week().year(), day.iso_week().week()),
            SnapshotKind::Monthly => format!("{}-{:02}", day.year(), day.month()),
        }
    }
    /// The first day the snapshot's counts cover.
    pub fn period_start(self, day: NaiveDate) -> NaiveDate {
        match self {
            SnapshotKind::Morning | SnapshotKind::Evening => day,
            SnapshotKind::Weekly => day - Duration::days(day.weekday().num_days_from_monday() as i64),
            SnapshotKind::Monthly => day.with_day(1).unwrap_or(day),
        }
    }
}

/// Counts for the dashboard and for frozen report snapshots.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct MaintStats {
    pub concerns_open: [i64; 4],
    pub concerns_overdue: i64,
    pub concerns_closed_in_period: i64,
    pub work_open: i64,
    pub work_awaiting_verification: i64,
    pub work_closed_in_period: i64,
    pub inspections_due: i64,
    pub inspections_encoded: i64,
    pub inspections_missed: i64,
    pub pm_due: i64,
    pub pm_done_in_period: i64,
    pub pm_missed: i64,
    pub incidents_open: i64,
    pub incidents_in_period: i64,
    pub readings_out_of_limit_in_period: i64,
    pub equipment_out_of_service: i64,
    pub alerts_live: i64,
    pub alerts_escalated: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReportSnapshot {
    pub id: Uuid,
    pub kind: SnapshotKind,
    pub period_key: String,
    pub period_start: NaiveDate,
    pub taken_at: DateTime<Utc>,
    pub stats: MaintStats,
    #[serde(default)]
    pub taken_by: Option<Uuid>,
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
    fn snapshot_periods() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(); // a Wednesday
        assert_eq!(SnapshotKind::Morning.period_key(d), "2026-12-02 06:00");
        assert_eq!(SnapshotKind::Weekly.period_key(d), "2026-W49");
        assert_eq!(SnapshotKind::Weekly.period_start(d), NaiveDate::from_ymd_opt(2026, 11, 30).unwrap());
        assert_eq!(SnapshotKind::Monthly.period_key(d), "2026-12");
        assert_eq!(SnapshotKind::Monthly.period_start(d), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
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
}
