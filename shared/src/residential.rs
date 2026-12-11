//! Residential Maintenance (Phase 10): the dashboard, zones and rooms, over the imported history.
//!
//! The server counts; these types carry the counts and the few rules both sides share
//! (windows in Manila time, zone status, the zone-scope rule). Nothing here is live data:
//! imported "completed" work is history, never a verified close.

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Proposed decision (logged for the owner): equipment whose end of life falls within this many days
/// of today, or already has, counts as an asset exception.
pub const EOL_WARNING_DAYS: i64 = 30;

// proposed: owner approval pending
/// A native work order scheduled within this many days (today included) needs a current access permission, or it raises an alert.
pub const PERMISSION_LOOKAHEAD_DAYS: i64 = 3;
// proposed: owner approval pending
/// A replacement request submitted and still undecided for more than this many days raises an alert.
pub const REPLACEMENT_DECISION_DAYS: i64 = 7;
// proposed: owner approval pending
/// A replacement request approved but not yet forwarded for more than this many days raises an alert.
pub const REPLACEMENT_PROGRESS_DAYS: i64 = 14;

/// The estate's day is the Manila day (UTC+8, no daylight saving), wherever the server runs.
pub fn manila_today(now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid offset")).date_naive()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Window {
    #[serde(rename = "today")]
    Today,
    #[default]
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
}

impl Window {
    pub const ALL: [Window; 3] = [Window::Today, Window::Week, Window::Month];

    pub fn key(self) -> &'static str {
        match self {
            Window::Today => "today",
            Window::Week => "7d",
            Window::Month => "30d",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Window::Today => "Today",
            Window::Week => "7 days",
            Window::Month => "30 days",
        }
    }

    pub fn parse(s: &str) -> Option<Window> {
        Window::ALL.into_iter().find(|w| w.key() == s)
    }

    /// First and last day (both included) counted as "in the window", starting today.
    pub fn range(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        let days = match self {
            Window::Today => 0,
            Window::Week => 6,
            Window::Month => 29,
        };
        (today, today + Duration::days(days))
    }
}

/// One count on the overview. Every one opens the records it counts (`/items?kpi=<key>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kpi {
    Due,
    PastDatePlans,
    Blocked,
    Unverified,
    AssetExceptions,
    DataQuality,
    Critical,
    MonitoringDue,
}

impl Kpi {
    pub const ALL: [Kpi; 8] = [
        Kpi::Due, Kpi::PastDatePlans, Kpi::Blocked, Kpi::Unverified, Kpi::AssetExceptions, Kpi::DataQuality, Kpi::Critical, Kpi::MonitoringDue,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Kpi::Due => "due",
            Kpi::PastDatePlans => "past_date_plans",
            Kpi::Blocked => "blocked",
            Kpi::Unverified => "unverified",
            Kpi::AssetExceptions => "asset_exceptions",
            Kpi::DataQuality => "data_quality",
            Kpi::Critical => "critical",
            Kpi::MonitoringDue => "monitoring_due",
        }
    }

    pub fn parse(s: &str) -> Option<Kpi> {
        Kpi::ALL.into_iter().find(|k| k.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kpi::Due => "Due in the window",
            Kpi::PastDatePlans => "Past-date plans",
            Kpi::Blocked => "Blocked (no access approval)",
            Kpi::Unverified => "Imported, not verified",
            Kpi::AssetExceptions => "Asset exceptions",
            Kpi::DataQuality => "Data quality",
            Kpi::Critical => "Critical alerts",
            Kpi::MonitoringDue => "Monitoring due",
        }
    }

    /// The line under each card.
    pub fn note(self) -> &'static str {
        match self {
            Kpi::Due => "Plans scheduled in the window (Manila dates).",
            Kpi::PastDatePlans => "Plans dated before today, not done, not converted and not matched to a work order. Review candidates, never overdue and never closed.",
            Kpi::Blocked => "Access requests that are not approved.",
            Kpi::Unverified => "Imported historical work orders. Nothing here was verified in SiteMonitor.",
            Kpi::AssetExceptions => "Equipment that is not OK, or reaches end of life within 30 days.",
            Kpi::DataQuality => "Open import-review items.",
            Kpi::Critical => "Open Residential alerts of Critical severity. Acknowledging one does not resolve it.",
            Kpi::MonitoringDue => "Active monitoring checks due in the window, or already missed.",
        }
    }

    /// Every count is tracked since Phase 11; `KpiCount::count` stays optional for a count that is ever unavailable.
    pub fn tracked(self) -> bool {
        true
    }
}

/// `count` is `None` for a count that is not available; it is never shown as 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KpiCount {
    pub key: String,
    pub label: String,
    pub count: Option<i64>,
    pub note: String,
}

/// The tracked counts of one zone (or of the bucket).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneCounts {
    pub due: i64,
    pub past_date_plans: i64,
    pub blocked: i64,
    pub unverified: i64,
    pub asset_exceptions: i64,
    pub data_quality: i64,
    pub critical: i64,
    pub monitoring_due: i64,
}

impl ZoneCounts {
    pub fn get(&self, k: Kpi) -> Option<i64> {
        Some(match k {
            Kpi::Due => self.due,
            Kpi::PastDatePlans => self.past_date_plans,
            Kpi::Blocked => self.blocked,
            Kpi::Unverified => self.unverified,
            Kpi::AssetExceptions => self.asset_exceptions,
            Kpi::DataQuality => self.data_quality,
            Kpi::Critical => self.critical,
            Kpi::MonitoringDue => self.monitoring_due,
        })
    }

    pub fn set(&mut self, k: Kpi, n: i64) {
        match k {
            Kpi::Due => self.due = n,
            Kpi::PastDatePlans => self.past_date_plans = n,
            Kpi::Blocked => self.blocked = n,
            Kpi::Unverified => self.unverified = n,
            Kpi::AssetExceptions => self.asset_exceptions = n,
            Kpi::DataQuality => self.data_quality = n,
            Kpi::Critical => self.critical = n,
            Kpi::MonitoringDue => self.monitoring_due = n,
        }
    }

    pub fn add(&mut self, o: &ZoneCounts) {
        for k in Kpi::ALL {
            if let (Some(a), Some(b)) = (self.get(k), o.get(k)) {
                self.set(k, a + b);
            }
        }
    }

    pub fn total(&self) -> i64 {
        Kpi::ALL.into_iter().filter_map(|k| self.get(k)).sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ZoneStatus {
    Critical,
    Attention,
    Watch,
    Unknown,
    VerifiedNormal,
}

impl ZoneStatus {
    pub fn label(self) -> &'static str {
        match self {
            ZoneStatus::Critical => "Critical",
            ZoneStatus::Attention => "Attention",
            ZoneStatus::Watch => "Watch",
            ZoneStatus::Unknown => "Unknown",
            ZoneStatus::VerifiedNormal => "Verified normal",
        }
    }
}

/// What monitoring knows about one zone (Phase 11): the checks defined, whether any evidence exists, and whether
/// every scheduled check is current. `Coverage::default()` is "nothing known".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// Active monitoring definitions in the zone.
    pub definitions: i64,
    /// At least one covering observation (a Pass, Observation or Numeric in range) exists.
    pub evidenced: bool,
    /// Every scheduled definition has covering evidence and is not past its next due date.
    pub current: bool,
    /// Findings not yet verified resolved.
    pub open_findings: i64,
    /// Active definitions past their next due date.
    pub missed: i64,
    /// Alerts in the zone still open, acknowledged or assigned.
    pub open_alerts: i64,
}

/// The status of a zone, and whether its coverage is unknown.
///
/// `VerifiedNormal` needs real coverage: at least one definition, evidence, every scheduled check current,
/// nothing open (no exception, no due work, no open finding). `coverage_unknown` is true while a zone has no
/// definitions or no evidence, even when another status wins: an exception says what is wrong, not that
/// everything else was looked at.
pub fn zone_status(c: &ZoneCounts, cov: &Coverage) -> (ZoneStatus, bool) {
    let known = cov.definitions > 0 && cov.evidenced;
    let status = if c.critical > 0 {
        ZoneStatus::Critical
    } else if c.blocked + c.past_date_plans + c.asset_exceptions + cov.missed + cov.open_findings > 0 {
        ZoneStatus::Attention
    } else if c.due + c.data_quality + c.monitoring_due > 0 {
        ZoneStatus::Watch
    } else if known && cov.current && cov.open_alerts == 0 {
        ZoneStatus::VerifiedNormal
    } else {
        ZoneStatus::Unknown
    };
    (status, !known)
}

/// The zone-scope rule: whoever is not zone-scoped sees every zone; a zone-scoped person sees a zone only
/// when it is not historical and is linked to a map zone they work in. Unlinked and historical zones are
/// office-wide only. (The server applies the same rule in SQL before any limit.)
pub fn zone_visible(zone_scoped: bool, historical: bool, linked_area: Option<Uuid>, works_in: impl Fn(Uuid) -> bool) -> bool {
    !zone_scoped || (!historical && linked_area.is_some_and(works_in))
}

/// When the snapshot was taken, and when it was imported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Freshness {
    pub exported_at: Option<DateTime<Utc>>,
    pub imported_at: DateTime<Utc>,
    pub source_hash: String,
    pub approved_override: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneRow {
    /// `None` for the "Unmapped / historical" bucket.
    pub id: Option<Uuid>,
    pub name: String,
    pub historical: bool,
    pub linked: bool,
    pub rooms: i64,
    pub counts: ZoneCounts,
    pub status: ZoneStatus,
    pub coverage_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanLine {
    pub date: Option<NaiveDate>,
    pub zone: String,
    pub activity: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleCount {
    pub rule: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panels {
    pub schedule: Vec<PlanLine>,
    pub review_by_rule: Vec<RuleCount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Overview {
    pub window: Window,
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// `None` when nothing has been imported yet.
    pub freshness: Option<Freshness>,
    pub kpis: Vec<KpiCount>,
    /// Exceptions first; the bucket row (id `None`) is last, and only for people who see everything.
    pub zones: Vec<ZoneRow>,
    pub panels: Panels,
}

/// One record behind a count. No names and no room labels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResItem {
    pub id: Uuid,
    /// plan, access, order, equipment or review.
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub date: Option<NaiveDate>,
    pub status: String,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemsPage {
    pub kpi: String,
    pub label: String,
    pub total: i64,
    pub items: Vec<ResItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneHead {
    pub id: Uuid,
    pub name: String,
    pub level: Option<String>,
    pub historical: bool,
    pub spatial_area_id: Option<Uuid>,
    pub area_label: Option<String>,
    pub overdue_threshold_days: Option<i32>,
    pub warning_threshold_days: Option<i32>,
    pub rooms: i64,
    pub counts: ZoneCounts,
    pub status: ZoneStatus,
    pub coverage_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomRow {
    pub id: Uuid,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderRow {
    pub id: Uuid,
    pub activity: String,
    pub status: String,
    /// historical_completed or historical_open: shown as "Imported, not verified" / "Imported, open".
    pub import_status: String,
    pub scheduled_date: Option<NaiveDate>,
    pub tasks: i64,
    /// `native` for work entered in SiteMonitor, `import` for the imported history.
    #[serde(default = "import_origin")]
    pub origin: String,
    /// The lifecycle of a native order; `None` for imported history.
    #[serde(default)]
    pub lifecycle: Option<String>,
    /// An imported record a person confirmed (Phase 11).
    #[serde(default)]
    pub verified: bool,
}

fn import_origin() -> String {
    "import".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanRow {
    pub id: Uuid,
    pub activity: String,
    pub status: String,
    pub scheduled_date: Option<NaiveDate>,
    pub zone_wide: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineRow {
    pub at: Option<DateTime<Utc>>,
    /// order, plan or access.
    pub kind: String,
    pub title: String,
    pub status: String,
    pub note: String,
    /// "Restricted" without ManageResidential.
    pub actor: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewRow {
    pub id: Uuid,
    pub rule: String,
    pub collection: String,
    pub source_key: String,
    pub detail: String,
    pub status: String,
    pub resolution: Option<String>,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneDetail {
    pub zone: ZoneHead,
    pub rooms: Vec<RoomRow>,
    pub orders: Vec<OrderRow>,
    pub plans: Vec<PlanRow>,
    pub timeline: Vec<TimelineRow>,
    pub review: Vec<ReviewRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkAreaRequest {
    pub spatial_area_id: Option<Uuid>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub resolution: String,
}

/// Rank for the default zone order: exceptions first (status, then KPI totals, then the export's own order).
pub fn sort_key(status: ZoneStatus, counts: &ZoneCounts, sort_order: Option<i32>, source_id: &str) -> (ZoneStatus, i64, i32, String) {
    (status, -counts.total(), sort_order.unwrap_or(i32::MAX), source_id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn windows_start_today_and_include_their_last_day() {
        let t = d("2026-12-06");
        assert_eq!(Window::Today.range(t), (t, t));
        assert_eq!(Window::Week.range(t), (t, d("2026-12-12")));
        assert_eq!(Window::Month.range(t), (t, d("2027-01-04")));
        assert_eq!(Window::parse("7d"), Some(Window::Week));
        assert_eq!(Window::parse("90d"), None);
        assert_eq!(Window::default(), Window::Week);
    }

    #[test]
    fn the_day_is_the_manila_day_not_the_servers() {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        // 16:00 UTC is midnight in Manila: the next day already.
        assert_eq!(manila_today(at("2026-12-05T15:59:59Z")), d("2026-12-05"));
        assert_eq!(manila_today(at("2026-12-05T16:00:00Z")), d("2026-12-06"));
        assert_eq!(manila_today(at("2026-12-31T16:00:00Z")), d("2027-01-01"));
    }

    #[test]
    fn every_count_is_tracked_and_keys_round_trip() {
        let c = ZoneCounts { critical: 2, monitoring_due: 3, ..Default::default() };
        assert_eq!((c.get(Kpi::Due), c.get(Kpi::Critical), c.get(Kpi::MonitoringDue)), (Some(0), Some(2), Some(3)));
        assert!(Kpi::ALL.iter().all(|k| Kpi::parse(k.key()) == Some(*k) && k.tracked()));
        let mut d = ZoneCounts::default();
        d.add(&c);
        d.add(&c);
        assert_eq!((d.critical, d.monitoring_due, d.total()), (4, 6, 10));
    }

    #[test]
    fn zone_status_ranks_exceptions_and_is_verified_normal_only_with_real_coverage() {
        let none = ZoneCounts::default();
        let nothing = Coverage::default();
        let full = Coverage { definitions: 3, evidenced: true, current: true, open_findings: 0, missed: 0, open_alerts: 0 };
        assert_eq!(zone_status(&none, &nothing), (ZoneStatus::Unknown, true), "no definitions: unknown, never verified");
        assert_eq!(zone_status(&none, &Coverage { definitions: 2, evidenced: false, current: true, open_findings: 0, missed: 0, open_alerts: 0 }), (ZoneStatus::Unknown, true), "definitions but no evidence");
        assert_eq!(zone_status(&none, &Coverage { current: false, ..full }), (ZoneStatus::Unknown, false), "evidence but a check is not current");
        assert_eq!(zone_status(&none, &full), (ZoneStatus::VerifiedNormal, false));
        assert_eq!(zone_status(&ZoneCounts { due: 1, ..none }, &full).0, ZoneStatus::Watch);
        assert_eq!(zone_status(&ZoneCounts { data_quality: 1, ..none }, &nothing), (ZoneStatus::Watch, true));
        for c in [ZoneCounts { blocked: 1, ..none }, ZoneCounts { past_date_plans: 1, ..none }, ZoneCounts { asset_exceptions: 1, ..none }] {
            assert_eq!(zone_status(&c, &nothing), (ZoneStatus::Attention, true), "coverage stays unknown when Attention wins");
        }
        assert_eq!(zone_status(&none, &Coverage { open_alerts: 1, ..full }), (ZoneStatus::Unknown, false), "an open alert blocks verified normal");
        assert_eq!(zone_status(&none, &Coverage { open_findings: 1, ..full }), (ZoneStatus::Attention, false), "an open finding is never normal");
        assert_eq!(zone_status(&none, &Coverage { missed: 1, current: false, ..full }).0, ZoneStatus::Attention, "a missed check needs attention");
        assert_eq!(zone_status(&ZoneCounts { monitoring_due: 1, ..none }, &full).0, ZoneStatus::Watch, "a check coming due is only a watch");
        assert_eq!(zone_status(&ZoneCounts { blocked: 1, critical: 2, ..none }, &nothing), (ZoneStatus::Critical, true));
        assert!(ZoneStatus::Critical < ZoneStatus::Attention && ZoneStatus::Attention < ZoneStatus::Watch && ZoneStatus::Unknown < ZoneStatus::VerifiedNormal);
    }

    #[test]
    fn counts_add_and_the_default_order_puts_exceptions_first() {
        let mut a = ZoneCounts { due: 1, blocked: 2, ..Default::default() };
        a.add(&ZoneCounts { due: 3, data_quality: 1, ..Default::default() });
        assert_eq!((a.due, a.blocked, a.data_quality, a.total()), (4, 2, 1, 7));
        let busy = sort_key(ZoneStatus::Attention, &ZoneCounts { blocked: 3, ..Default::default() }, Some(2), "z2");
        let quiet = sort_key(ZoneStatus::Attention, &ZoneCounts { blocked: 1, ..Default::default() }, Some(1), "z1");
        let tied_a = sort_key(ZoneStatus::Unknown, &ZoneCounts::default(), Some(1), "z9");
        let tied_b = sort_key(ZoneStatus::Unknown, &ZoneCounts::default(), Some(1), "z8");
        assert!(busy < quiet && quiet < tied_b && tied_b < tied_a, "status, then totals, then (sort_order, source_id)");
    }

    #[test]
    fn a_zone_scoped_person_sees_only_live_zones_linked_to_their_areas() {
        let mine = Uuid::from_u128(1);
        let works = |a: Uuid| a == mine;
        assert!(zone_visible(false, true, None, works), "the office sees unlinked and historical zones");
        assert!(zone_visible(true, false, Some(mine), works));
        assert!(!zone_visible(true, false, Some(Uuid::from_u128(2)), works), "linked to another area");
        assert!(!zone_visible(true, false, None, works), "unlinked is office-wide only");
        assert!(!zone_visible(true, true, Some(mine), works), "historical is office-wide only");
    }
}
