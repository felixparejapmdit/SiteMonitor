//! Residential equipment, access permissions and replacements (Phase 12A): the rules both sides share and the
//! API shapes. Truthfulness rules: an approval is not a purchase and a purchase is not an installation (each is
//! its own stage); an access approval is not proof of entry; imported records stay read-only history.
//!
//! Names (guards, installers, submitters, responders) are sealed in the database; the API shows them only to
//! `ManageResidential` and says "Restricted" otherwise.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::residential::{PERMISSION_LOOKAHEAD_DAYS, REPLACEMENT_DECISION_DAYS, REPLACEMENT_PROGRESS_DAYS};
use crate::residential_work::text_enum;

/// A list answer: one page and the total behind it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub total: i64,
}

// ------------------------------------------------------------------ equipment

/// A record with a quantity above one is a batch (consumables), not one tracked device.
pub fn is_tracked(quantity: Option<i32>) -> bool {
    quantity.is_none_or(|q| q <= 1)
}

// proposed: owner approval pending
/// What a person can log against equipment (lower case, like the imported actions). `other` needs a description.
pub const ASSET_ACTIONS: &[&str] = &["inspected", "serviced", "repaired", "replaced", "relocated", "other"];

/// The action as stored (trimmed, lower case) and its custom text; `other` needs the text, the others take none.
pub fn check_asset_action(action: &str, custom: &str) -> Result<(String, Option<String>), String> {
    let action = action.trim().to_lowercase();
    if !ASSET_ACTIONS.contains(&action.as_str()) {
        return Err(format!("Choose one of: {}.", ASSET_ACTIONS.join(", ")));
    }
    let custom = custom.trim();
    match (action == "other", custom.is_empty()) {
        (true, true) => Err("Describe what was done when the action is \u{201c}other\u{201d}.".into()),
        (true, false) => Ok((action, Some(custom.to_string()))),
        (false, _) => Ok((action, None)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EolState {
    Passed,
    Soon,
}

/// The end-of-life alert for a date: Passed when it is before today, Soon when it falls from today to `warning_days`
/// ahead (inclusive), nothing for a missing or far date.
pub fn eol_state(eol: Option<NaiveDate>, today: NaiveDate, warning_days: i64) -> Option<EolState> {
    let eol = eol?;
    if eol < today {
        Some(EolState::Passed)
    } else if eol <= today + Duration::days(warning_days) {
        Some(EolState::Soon)
    } else {
        None
    }
}

// ------------------------------------------------------------------ access permissions

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessDecision {
    Pending,
    Approved,
    Denied,
}
text_enum!(AccessDecision { Pending, Approved, Denied });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessScope {
    WorkOrder,
    Zone,
}
text_enum!(AccessScope { WorkOrder, Zone });

/// Where an access request stands right now. Only `Current` lets work start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessState {
    /// Imported history: never a permission for native work.
    Imported,
    Pending,
    Denied,
    Revoked,
    /// Approved, but the expiry or the window has passed.
    Expired,
    /// Approved, but the window has not opened yet.
    Scheduled,
    Current,
}
text_enum!(AccessState { Imported, Pending, Denied, Revoked, Expired, Scheduled, Current });

impl AccessState {
    /// A filter value (`state=current`), in any case.
    pub fn from_filter(s: &str) -> Option<AccessState> {
        Self::ALL.iter().copied().find(|v| v.key().eq_ignore_ascii_case(s.trim()))
    }
}

/// What decides whether a native access request is current. The window is inclusive at both ends; an expiry
/// at exactly `now` has passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessTerms {
    pub decision: AccessDecision,
    pub revoked: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub window_start: Option<DateTime<Utc>>,
    pub window_end: Option<DateTime<Utc>>,
}

impl AccessTerms {
    pub fn state(&self, now: DateTime<Utc>) -> AccessState {
        if self.revoked {
            return AccessState::Revoked;
        }
        match self.decision {
            AccessDecision::Pending => AccessState::Pending,
            AccessDecision::Denied => AccessState::Denied,
            AccessDecision::Approved => {
                if self.expires_at.is_some_and(|e| e <= now) || self.window_end.is_some_and(|e| e < now) {
                    AccessState::Expired
                } else if self.window_start.is_some_and(|s| s > now) {
                    AccessState::Scheduled
                } else {
                    AccessState::Current
                }
            }
        }
    }

    /// Approved, not revoked, not expired, and inside the window when one is set.
    pub fn is_current(&self, now: DateTime<Utc>) -> bool {
        self.state(now) == AccessState::Current
    }
}

/// Work may start when the order itself, or its whole zone, has a current approval.
pub fn may_start(order_terms: &[AccessTerms], zone_terms: &[AccessTerms], now: DateTime<Utc>) -> bool {
    order_terms.iter().chain(zone_terms).any(|t| t.is_current(now))
}

pub const NO_PERMISSION: &str = "No current access permission for this work";

/// A native order scheduled today or within the lookahead needs a permission before the day comes.
pub fn permission_window(scheduled: NaiveDate, today: NaiveDate) -> bool {
    scheduled >= today && scheduled <= today + Duration::days(PERMISSION_LOOKAHEAD_DAYS)
}

// ------------------------------------------------------------------ replacements

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplacementStage {
    Submitted,
    Approved,
    Rejected,
    Forwarded,
    PoConfirmed,
    Installed,
    Verified,
    Cancelled,
}
text_enum!(ReplacementStage { Submitted, Approved, Rejected, Forwarded, PoConfirmed, Installed, Verified, Cancelled });

impl ReplacementStage {
    /// Nothing more happens: rejected, verified or cancelled.
    pub fn is_closed(self) -> bool {
        matches!(self, ReplacementStage::Rejected | ReplacementStage::Verified | ReplacementStage::Cancelled)
    }
    pub fn label(self) -> &'static str {
        match self {
            ReplacementStage::Submitted => "Submitted",
            ReplacementStage::Approved => "Approved",
            ReplacementStage::Rejected => "Rejected",
            ReplacementStage::Forwarded => "Forwarded for purchase",
            ReplacementStage::PoConfirmed => "Purchase order confirmed",
            ReplacementStage::Installed => "Installed",
            ReplacementStage::Verified => "Verified",
            ReplacementStage::Cancelled => "Cancelled",
        }
    }
    /// What the next person has to do (named for the alert).
    pub fn next_milestone(self) -> &'static str {
        match self {
            ReplacementStage::Submitted => "decide the request",
            ReplacementStage::Approved => "forward the request for purchase",
            ReplacementStage::Forwarded => "confirm the purchase order",
            ReplacementStage::PoConfirmed => "install the replacement",
            ReplacementStage::Installed => "verify the installation",
            _ => "nothing: the request is closed",
        }
    }
}

/// Checks one move of a native replacement request. Approval is not a purchase and a purchase is not an
/// installation, so there are no shortcuts. Cancelling is possible only before the installation and needs a
/// reason; rejecting needs the decision notes; the verifier must differ from the installer.
pub fn check_replacement_move(from: ReplacementStage, to: ReplacementStage, reason: &str, actor: Uuid, installer: Option<Uuid>) -> Result<(), String> {
    use ReplacementStage::*;
    if to == Cancelled {
        if !matches!(from, Submitted | Approved | Forwarded | PoConfirmed) {
            return Err(if matches!(from, Installed | Verified) {
                "A request can't be cancelled once the replacement is installed.".into()
            } else {
                format!("A {} request can't be cancelled.", from.key().to_lowercase())
            });
        }
        if reason.trim().is_empty() {
            return Err("Say why the request is cancelled.".into());
        }
        return Ok(());
    }
    if !matches!((from, to), (Submitted, Approved | Rejected) | (Approved, Forwarded) | (Forwarded, PoConfirmed) | (PoConfirmed, Installed) | (Installed, Verified)) {
        return Err(format!("A request can't go from {} to {}.", from.label().to_lowercase(), to.label().to_lowercase()));
    }
    if to == Rejected && reason.trim().is_empty() {
        return Err("Say why the request is rejected.".into());
    }
    if to == Verified && installer.is_none_or(|i| i == actor) {
        return Err("Someone other than the person who installed it must verify the installation.".into());
    }
    Ok(())
}

/// The read-only stage of an imported request, from what the export holds (decision text, forwarded time, PO flag).
/// `None` when the decision is text this version doesn't know: it is shown as it is, never guessed.
pub fn imported_stage(decision: Option<&str>, forwarded: bool, po_confirmed: Option<bool>) -> Option<ReplacementStage> {
    let decision = decision.map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty());
    match decision.as_deref() {
        Some("rejected") => Some(ReplacementStage::Rejected),
        Some("approved") | None => Some(if po_confirmed == Some(true) {
            ReplacementStage::PoConfirmed
        } else if forwarded {
            ReplacementStage::Forwarded
        } else if decision.is_some() {
            ReplacementStage::Approved
        } else {
            ReplacementStage::Submitted
        }),
        Some(_) => None,
    }
}

/// A native request that waits too long: undecided for more than the decision days, or approved and not
/// forwarded for more than the progress days. `since` is the Manila date it entered the stage.
pub fn replacement_stalled(stage: ReplacementStage, since: NaiveDate, today: NaiveDate) -> bool {
    let waited = (today - since).num_days();
    match stage {
        ReplacementStage::Submitted => waited > REPLACEMENT_DECISION_DAYS,
        ReplacementStage::Approved => waited > REPLACEMENT_PROGRESS_DAYS,
        _ => false,
    }
}

/// A follow-up past its due date and not done.
pub fn followup_overdue(due: Option<NaiveDate>, done: bool, today: NaiveDate) -> bool {
    !done && due.is_some_and(|d| d < today)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplacementScope {
    Whole,
    Part,
}
text_enum!(ReplacementScope { Whole, Part });

// ------------------------------------------------------------------ API: equipment

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquipmentRow {
    pub id: Uuid,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
    pub room_id: Option<Uuid>,
    pub room_label: String,
    pub label: Option<String>,
    pub category: Option<String>,
    pub brand: Option<String>,
    pub serial_or_batch: Option<String>,
    pub quantity: Option<i32>,
    pub tracked: bool,
    pub status: Option<String>,
    pub install_date: Option<NaiveDate>,
    pub eol_date: Option<NaiveDate>,
    /// `import` (read-only history; it can be retired or replaced) or `native`.
    pub origin: String,
    pub version: i32,
    pub retired_at: Option<DateTime<Utc>>,
    pub replaced_by: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryCount {
    pub category: Option<String>,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetEventRow {
    pub id: Uuid,
    pub equipment_id: Option<Uuid>,
    pub label: Option<String>,
    pub action: Option<String>,
    pub custom_action: Option<String>,
    pub work_order_id: Option<Uuid>,
    pub task_id: Option<Uuid>,
    pub at: Option<DateTime<Utc>>,
    pub at_raw: Option<String>,
    pub origin: String,
    /// "Restricted" without ManageResidential.
    pub actor: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkedTask {
    pub id: Uuid,
    pub label: Option<String>,
    pub status: Option<String>,
    pub work_order_id: Option<Uuid>,
    pub order_date: Option<NaiveDate>,
    pub equipment_action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquipmentDetail {
    pub equipment: EquipmentRow,
    pub lifespan_days: Option<i32>,
    /// "Restricted" without ManageResidential.
    pub installed_by: String,
    pub notes: String,
    pub retired_reason: String,
    pub parts: Vec<serde_json::Value>,
    /// Newest first.
    pub events: Vec<AssetEventRow>,
    pub tasks: Vec<LinkedTask>,
    pub replacements: Vec<ReplacementRow>,
    /// The record this one replaced, when it is the new unit of a replacement.
    pub replaces: Option<Uuid>,
}

/// What a person types for a piece of equipment (new, or the new unit of a replacement).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EquipmentSpec {
    pub label: String,
    pub category: Option<String>,
    pub brand: Option<String>,
    pub serial_or_batch: Option<String>,
    pub quantity: Option<i32>,
    pub status: String,
    pub install_date: Option<NaiveDate>,
    pub eol_date: Option<NaiveDate>,
    pub lifespan_days: Option<i32>,
    #[serde(default)]
    pub installed_by: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EquipmentNew {
    pub zone_id: Uuid,
    pub room_id: Option<Uuid>,
    #[serde(flatten)]
    pub spec: EquipmentSpec,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EquipmentPatch {
    pub version: i32,
    pub room_id: Option<Uuid>,
    pub label: Option<String>,
    pub category: Option<String>,
    pub brand: Option<String>,
    pub serial_or_batch: Option<String>,
    pub quantity: Option<i32>,
    pub status: Option<String>,
    pub install_date: Option<NaiveDate>,
    pub eol_date: Option<NaiveDate>,
    pub lifespan_days: Option<i32>,
    pub installed_by: Option<String>,
    pub notes: Option<String>,
    pub parts: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetireRequest {
    pub version: i32,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventNew {
    pub action: String,
    #[serde(default)]
    pub custom_action: String,
    #[serde(default)]
    pub note: String,
    pub work_order_id: Option<Uuid>,
}

// ------------------------------------------------------------------ API: access

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessRow {
    pub id: Uuid,
    pub origin: String,
    pub scope: Option<AccessScope>,
    pub state: AccessState,
    /// Imported history only: what the export said.
    pub imported_approved: Option<bool>,
    pub work_order_id: Option<Uuid>,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
    /// "Restricted" without ManageResidential.
    pub guard: String,
    pub requested_at: Option<DateTime<Utc>>,
    pub responded_at: Option<DateTime<Utc>>,
    pub window_start: Option<DateTime<Utc>>,
    pub window_end: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub notes: String,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessNew {
    pub scope: AccessScope,
    pub work_order_id: Option<Uuid>,
    pub zone_id: Option<Uuid>,
    pub guard_id: Option<Uuid>,
    pub window_start: Option<DateTime<Utc>>,
    pub window_end: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub notes: String,
}

/// The guard's answer, recorded by a person: an approval is a record of what the guard said, not proof of entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessRespond {
    pub decision: AccessDecision,
    pub guard_id: Option<Uuid>,
    pub responded_at: DateTime<Utc>,
    #[serde(default)]
    pub notes: String,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessRevoke {
    pub version: i32,
    pub reason: String,
}

// ------------------------------------------------------------------ API: replacements

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplacementRow {
    pub id: Uuid,
    pub origin: String,
    pub device_id: Option<Uuid>,
    pub device_label: Option<String>,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
    pub scope: Option<String>,
    pub part_name: Option<String>,
    /// Native: the stored stage. Imported: derived, read-only (`origin` says "import"). `None`: unrecognised decision text.
    pub stage: Option<ReplacementStage>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub responded_at: Option<DateTime<Utc>>,
    pub forwarded_at: Option<DateTime<Utc>>,
    pub po_confirmed: Option<bool>,
    pub po_confirmed_at: Option<DateTime<Utc>>,
    pub po_reference: Option<String>,
    pub installed_at: Option<DateTime<Utc>>,
    /// Who recorded the installation (an id, not a name): the installer can't verify it.
    pub installed_by: Option<Uuid>,
    pub verified_at: Option<DateTime<Utc>>,
    pub new_equipment_id: Option<Uuid>,
    /// "<item> - <project>" of the linked Financial purchase (Phase 17); `None` unless the caller holds Financial View.
    #[serde(default)]
    pub purchase_ref: Option<String>,
    #[serde(default)]
    pub purchase_id: Option<Uuid>,
    pub version: i32,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowupRow {
    pub id: Uuid,
    pub request_id: Option<Uuid>,
    pub responsible_user_id: Option<Uuid>,
    pub due_date: Option<NaiveDate>,
    pub note: String,
    pub done_at: Option<DateTime<Utc>>,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplacementDetail {
    pub request: ReplacementRow,
    pub followups: Vec<FollowupRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplacementNew {
    pub device_id: Uuid,
    pub scope: ReplacementScope,
    pub part_name: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplacementDecide {
    pub approve: bool,
    #[serde(default)]
    pub notes: String,
    pub version: i32,
}

/// A step with nothing to say but the version (forward, verify).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepRequest {
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoRequest {
    pub po_reference: String,
    pub confirmed_at: DateTime<Utc>,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledRequest {
    pub installed_at: DateTime<Utc>,
    /// A whole-device replacement may record the new unit: it takes the old one's zone and room, and the old
    /// record is retired and points to it. Without it nothing else changes.
    pub new_equipment: Option<EquipmentSpec>,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CancelRequest {
    pub reason: String,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowupNew {
    pub responsible_user_id: Option<Uuid>,
    pub due_date: Option<NaiveDate>,
    pub note: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn terms(decision: AccessDecision) -> AccessTerms {
        AccessTerms { decision, revoked: false, expires_at: None, window_start: None, window_end: None }
    }

    #[test]
    fn a_quantity_above_one_is_not_tracked() {
        assert!(is_tracked(None) && is_tracked(Some(1)) && is_tracked(Some(0)));
        assert!(!is_tracked(Some(2)) && !is_tracked(Some(12)));
    }

    #[test]
    fn end_of_life_is_passed_before_today_and_soon_through_day_thirty() {
        let today = d("2026-12-07");
        assert_eq!(eol_state(None, today, 30), None, "a missing date is not an alert");
        assert_eq!(eol_state(Some(d("2026-12-06")), today, 30), Some(EolState::Passed));
        assert_eq!(eol_state(Some(today), today, 30), Some(EolState::Soon), "today is not yet passed");
        assert_eq!(eol_state(Some(d("2027-01-06")), today, 30), Some(EolState::Soon), "exactly 30 days ahead");
        assert_eq!(eol_state(Some(d("2027-01-07")), today, 30), None, "31 days ahead");
    }

    #[test]
    fn an_action_is_known_and_other_needs_its_text() {
        assert_eq!(check_asset_action(" Inspected ", "ignored").unwrap(), ("inspected".into(), None));
        assert_eq!(check_asset_action("other", " cleaned the coil ").unwrap(), ("other".into(), Some("cleaned the coil".into())));
        assert!(check_asset_action("other", " ").is_err() && check_asset_action("dance", "").is_err() && check_asset_action("", "").is_err());
    }

    #[test]
    fn an_approval_is_current_only_inside_its_window_and_expiry_and_until_revoked() {
        let now = at("2026-12-07T08:00:00Z");
        let approved = terms(AccessDecision::Approved);
        assert!(approved.is_current(now), "no window and no expiry: current");
        assert_eq!(terms(AccessDecision::Pending).state(now), AccessState::Pending);
        assert_eq!(terms(AccessDecision::Denied).state(now), AccessState::Denied);
        // Expiry: the instant it passes, the permission is gone.
        let exp = |e| AccessTerms { expires_at: Some(at(e)), ..approved };
        assert!(exp("2026-12-07T08:00:01Z").is_current(now));
        assert_eq!(exp("2026-12-07T08:00:00Z").state(now), AccessState::Expired, "expiry at exactly now has passed");
        assert_eq!(exp("2026-12-07T07:59:59Z").state(now), AccessState::Expired);
        // Window: inclusive at both ends.
        let win = |s: Option<&str>, e: Option<&str>| AccessTerms { window_start: s.map(at), window_end: e.map(at), ..approved };
        assert!(win(Some("2026-12-07T08:00:00Z"), Some("2026-12-07T09:00:00Z")).is_current(now), "starts exactly now");
        assert!(win(Some("2026-12-07T07:00:00Z"), Some("2026-12-07T08:00:00Z")).is_current(now), "ends exactly now");
        assert_eq!(win(Some("2026-12-07T08:00:01Z"), None).state(now), AccessState::Scheduled);
        assert_eq!(win(Some("2026-12-07T06:00:00Z"), Some("2026-12-07T07:59:59Z")).state(now), AccessState::Expired);
        assert!(win(None, Some("2026-12-08T00:00:00Z")).is_current(now) && win(Some("2026-12-01T00:00:00Z"), None).is_current(now), "half-open windows");
        // Revocation beats everything.
        assert_eq!(AccessTerms { revoked: true, ..approved }.state(now), AccessState::Revoked);
        assert!(!AccessTerms { revoked: true, ..approved }.is_current(now));
        // Work may start with the order's own approval or the zone's; a pending one is no permission.
        assert!(may_start(&[], &[approved], now) && may_start(&[approved], &[], now));
        assert!(!may_start(&[terms(AccessDecision::Pending), AccessTerms { revoked: true, ..approved }], &[exp("2026-12-07T08:00:00Z")], now));
        assert_eq!(AccessState::from_filter(" CURRENT "), Some(AccessState::Current));
        assert_eq!(AccessState::from_filter("nope"), None);
    }

    #[test]
    fn a_permission_is_needed_from_today_through_day_three() {
        let today = d("2026-12-07");
        assert!(permission_window(today, today) && permission_window(d("2026-12-10"), today), "exactly 3 days ahead");
        assert!(!permission_window(d("2026-12-11"), today), "4 days ahead");
        assert!(!permission_window(d("2026-12-06"), today), "the past is not a lookahead");
    }

    #[test]
    fn a_replacement_moves_one_stage_at_a_time_and_never_skips_the_purchase() {
        use ReplacementStage::*;
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let ok = |f, t| check_replacement_move(f, t, "because", a, Some(b));
        for (f, t) in [(Submitted, Approved), (Submitted, Rejected), (Approved, Forwarded), (Forwarded, PoConfirmed), (PoConfirmed, Installed), (Installed, Verified)] {
            assert!(ok(f, t).is_ok(), "{f:?} -> {t:?}");
        }
        for (f, t) in [(Approved, PoConfirmed), (Approved, Installed), (Forwarded, Installed), (PoConfirmed, Verified), (Submitted, Forwarded), (Rejected, Approved), (Verified, Installed), (Cancelled, Submitted), (Approved, Submitted)] {
            assert!(ok(f, t).is_err(), "{f:?} -> {t:?} is refused");
        }
        // Cancelling: only before the installation, with a reason.
        for f in [Submitted, Approved, Forwarded, PoConfirmed] {
            assert!(ok(f, Cancelled).is_ok() && check_replacement_move(f, Cancelled, " ", a, None).is_err(), "{f:?}");
        }
        for f in [Installed, Verified, Rejected, Cancelled] {
            assert!(ok(f, Cancelled).is_err(), "{f:?} can't be cancelled");
        }
        assert!(check_replacement_move(Installed, Cancelled, "x", a, Some(b)).unwrap_err().contains("installed"));
        // Rejecting needs its notes; the verifier is another person than the installer.
        assert!(check_replacement_move(Submitted, Rejected, " ", a, None).is_err());
        assert!(check_replacement_move(Installed, Verified, "", a, Some(a)).is_err(), "the installer can't verify");
        assert!(check_replacement_move(Installed, Verified, "", a, None).is_err(), "an unknown installer can't be told apart");
        assert!(check_replacement_move(Installed, Verified, "", b, Some(a)).is_ok());
        assert!(Rejected.is_closed() && Verified.is_closed() && Cancelled.is_closed() && !Installed.is_closed());
    }

    #[test]
    fn an_imported_request_gets_a_read_only_stage_and_unknown_decisions_stay_unknown() {
        use ReplacementStage::*;
        assert_eq!(imported_stage(None, false, None), Some(Submitted));
        assert_eq!(imported_stage(Some(""), false, Some(false)), Some(Submitted));
        assert_eq!(imported_stage(Some("approved"), false, Some(false)), Some(Approved));
        assert_eq!(imported_stage(Some(" Approved "), true, None), Some(Forwarded));
        assert_eq!(imported_stage(Some("approved"), true, Some(true)), Some(PoConfirmed));
        assert_eq!(imported_stage(Some("rejected"), true, Some(true)), Some(Rejected));
        assert_eq!(imported_stage(Some("maybe"), false, None), None);
        // An import never reaches Installed: nothing in the export says so.
        assert!([Some(true), Some(false), None].iter().all(|po| !matches!(imported_stage(Some("approved"), true, *po), Some(Installed | Verified))));
    }

    #[test]
    fn a_replacement_stalls_after_seven_days_undecided_or_fourteen_unforwarded() {
        use ReplacementStage::*;
        let today = d("2026-12-31");
        assert!(!replacement_stalled(Submitted, d("2026-12-24"), today), "exactly 7 days is not more than 7");
        assert!(replacement_stalled(Submitted, d("2026-12-23"), today), "8 days");
        assert!(!replacement_stalled(Approved, d("2026-12-17"), today), "exactly 14 days");
        assert!(replacement_stalled(Approved, d("2026-12-16"), today), "15 days");
        assert!(!replacement_stalled(Forwarded, d("2026-01-01"), today) && !replacement_stalled(Installed, d("2026-01-01"), today), "later stages have their own steps");
        assert!(followup_overdue(Some(d("2026-12-30")), false, today));
        assert!(!followup_overdue(Some(today), false, today) && !followup_overdue(Some(d("2026-12-30")), true, today) && !followup_overdue(None, false, today));
    }

    #[test]
    fn stage_and_state_keys_round_trip() {
        assert!(ReplacementStage::ALL.iter().all(|s| ReplacementStage::parse(s.key()) == Some(*s)));
        assert!(AccessState::ALL.iter().all(|s| AccessState::parse(s.key()) == Some(*s)));
        assert_eq!(serde_json::to_string(&ReplacementStage::PoConfirmed).unwrap(), "\"PoConfirmed\"");
        assert_eq!(serde_json::to_string(&AccessScope::WorkOrder).unwrap(), "\"WorkOrder\"");
    }
}
