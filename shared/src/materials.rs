//! Construction materials (Phase 29 / B4): the stock ledger, reservations, requirements and procurement.
//!
//! Price-free by design: nothing here carries money. Costs stay in Financial; a linked purchase or BOQ item
//! is shown by its name, stage and dates only.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::money::Qty;

/// Where a quantity sits. Stock arrives in Quarantine and becomes usable (OnHand) once inspected.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bucket {
    Quarantine,
    OnHand,
    Issued,
    Consumed,
    Rejected,
}

impl Bucket {
    pub fn label(self) -> &'static str {
        match self {
            Bucket::Quarantine => "Awaiting inspection",
            Bucket::OnHand => "On hand",
            Bucket::Issued => "Issued",
            Bucket::Consumed => "Used",
            Bucket::Rejected => "Rejected",
        }
    }

    /// Issued and used stock belongs to the project it was issued to; the rest is pooled at the location.
    pub fn per_project(self) -> bool {
        matches!(self, Bucket::Issued | Bucket::Consumed)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum MovementKind {
    Receipt,
    Accept,
    Reject,
    Issue,
    Consume,
    Return,
    AdjustUp,
    AdjustDown,
    Transfer,
}

impl MovementKind {
    pub const ALL: [MovementKind; 9] = [
        MovementKind::Receipt,
        MovementKind::Accept,
        MovementKind::Reject,
        MovementKind::Issue,
        MovementKind::Consume,
        MovementKind::Return,
        MovementKind::AdjustUp,
        MovementKind::AdjustDown,
        MovementKind::Transfer,
    ];

    /// The buckets a movement takes stock from and to (None = outside the estate).
    /// A transfer moves on-hand stock to on hand at another location.
    pub fn buckets(self) -> (Option<Bucket>, Option<Bucket>) {
        use Bucket::*;
        match self {
            MovementKind::Receipt => (None, Some(Quarantine)),
            MovementKind::Accept => (Some(Quarantine), Some(OnHand)),
            MovementKind::Reject => (Some(Quarantine), Some(Rejected)),
            MovementKind::Issue => (Some(OnHand), Some(Issued)),
            MovementKind::Consume => (Some(Issued), Some(Consumed)),
            MovementKind::Return => (Some(Issued), Some(OnHand)),
            MovementKind::AdjustUp => (None, Some(OnHand)),
            MovementKind::AdjustDown => (Some(OnHand), None),
            MovementKind::Transfer => (Some(OnHand), Some(OnHand)),
        }
    }

    pub fn needs_reason(self) -> bool {
        matches!(self, MovementKind::Reject | MovementKind::AdjustUp | MovementKind::AdjustDown)
    }

    pub fn needs_project(self) -> bool {
        matches!(self, MovementKind::Issue | MovementKind::Consume | MovementKind::Return)
    }

    pub fn label(self) -> &'static str {
        match self {
            MovementKind::Receipt => "Receive",
            MovementKind::Accept => "Accept after inspection",
            MovementKind::Reject => "Reject after inspection",
            MovementKind::Issue => "Issue to a project",
            MovementKind::Consume => "Record as used",
            MovementKind::Return => "Return unused",
            MovementKind::AdjustUp => "Count correction: more",
            MovementKind::AdjustDown => "Count correction: less",
            MovementKind::Transfer => "Move to another location",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub unit: String,
    pub category: String,
    pub active: bool,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ItemInput {
    pub code: String,
    pub name: String,
    pub unit: String,
    pub category: String,
    pub active: bool,
    /// The version being changed; None creates.
    pub version: Option<i32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum LocationKind {
    /// A project's site store (one per project).
    Site,
    /// A shared store.
    Store,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Location {
    pub id: Uuid,
    pub name: String,
    pub kind: LocationKind,
    pub work_item_id: Option<Uuid>,
    pub project_title: Option<String>,
    pub active: bool,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocationInput {
    pub name: String,
    pub kind: LocationKind,
    pub work_item_id: Option<Uuid>,
    pub active: bool,
    pub version: Option<i32>,
}

/// One item at one location. Free = on hand − held by active reservations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StockRow {
    pub item_id: Uuid,
    pub item_code: String,
    pub item_name: String,
    pub unit: String,
    pub location_id: Uuid,
    pub location_name: String,
    pub quarantine: Qty,
    pub on_hand: Qty,
    pub reserved: Qty,
    pub free: Qty,
    /// Ordered for a project whose site this is, not yet received.
    pub incoming: Qty,
    pub issued: Qty,
    pub consumed: Qty,
    pub rejected: Qty,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MovementInput {
    /// Makes a retried post harmless: the same event is recorded once.
    pub client_event_id: Uuid,
    pub kind: MovementKind,
    pub item_id: Uuid,
    pub location_id: Uuid,
    pub to_location_id: Option<Uuid>,
    pub work_item_id: Option<Uuid>,
    pub activity_id: Option<Uuid>,
    pub plan_id: Option<Uuid>,
    /// Issuing against a reservation uses the held stock (and counts toward it).
    pub reservation_id: Option<Uuid>,
    pub bmp_batch_id: Option<Uuid>,
    pub qty: Qty,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Movement {
    pub id: Uuid,
    pub seq: i64,
    pub kind: MovementKind,
    pub item_id: Uuid,
    pub item_code: String,
    pub unit: String,
    pub location_name: String,
    pub to_location_name: Option<String>,
    pub from_bucket: Option<Bucket>,
    pub to_bucket: Option<Bucket>,
    pub work_item_id: Option<Uuid>,
    pub plan_id: Option<Uuid>,
    pub bmp_batch_id: Option<Uuid>,
    pub qty: Qty,
    pub reason: String,
    pub actor_name: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ReservationState {
    Active,
    Released,
    Issued,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReservationInput {
    pub item_id: Uuid,
    pub location_id: Uuid,
    pub requirement_id: Option<Uuid>,
    pub qty: Qty,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Reservation {
    pub id: Uuid,
    pub item_id: Uuid,
    pub item_code: String,
    pub unit: String,
    pub location_id: Uuid,
    pub location_name: String,
    pub work_item_id: Uuid,
    pub requirement_id: Option<Uuid>,
    pub qty: Qty,
    pub issued: Qty,
    pub state: ReservationState,
    pub version: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum PlanState {
    Planned,
    Requested,
    Approved,
    Ordered,
    Cancelled,
}

impl PlanState {
    pub fn label(self) -> &'static str {
        match self {
            PlanState::Planned => "Planned",
            PlanState::Requested => "Awaiting approval",
            PlanState::Approved => "Approved",
            PlanState::Ordered => "Ordered",
            PlanState::Cancelled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequirementInput {
    pub activity_id: Option<Uuid>,
    pub item_id: Uuid,
    pub qty: Qty,
    pub required_on: NaiveDate,
    pub bmp_boq_item_id: Option<Uuid>,
    pub notes: String,
    pub version: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Requirement {
    pub id: Uuid,
    pub work_item_id: Uuid,
    pub activity_id: Option<Uuid>,
    pub activity_code: Option<String>,
    pub item_id: Uuid,
    pub item_code: String,
    pub item_name: String,
    pub unit: String,
    pub qty: Qty,
    pub required_on: NaiveDate,
    pub bmp_boq_item_id: Option<Uuid>,
    /// The linked BOQ item's name; None when it is gone from Financial.
    pub boq_name: Option<String>,
    pub notes: String,
    pub reserved: Qty,
    pub plans: Vec<Plan>,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanInput {
    pub qty: Qty,
    pub lead_time_days: i32,
    pub inspection_days: i32,
    pub buffer_days: i32,
    pub version: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OrderInput {
    pub version: i32,
    pub expected_on: NaiveDate,
    pub bmp_purchase_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanStep {
    pub version: i32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Plan {
    pub id: Uuid,
    pub requirement_id: Uuid,
    pub qty: Qty,
    pub lead_time_days: i32,
    pub inspection_days: i32,
    pub buffer_days: i32,
    pub state: PlanState,
    pub requested_by: Option<Uuid>,
    pub requested_by_name: Option<String>,
    pub approved_by_name: Option<String>,
    pub expected_on: Option<NaiveDate>,
    pub bmp_purchase_id: Option<Uuid>,
    /// The linked purchase's name and stage (never its amounts); None when it is gone from Financial.
    pub purchase_label: Option<String>,
    /// Received against this plan so far (partial deliveries are allowed).
    pub delivered: Qty,
    pub reason: String,
    pub order_by: NaiveDate,
    /// Order-by dates count calendar days until working calendars arrive (B5).
    pub conditional: bool,
    pub version: i32,
}

/// The latest day to order: required − lead − inspection − buffer, in calendar days.
pub fn order_by(required_on: NaiveDate, lead: i32, inspection: i32, buffer: i32) -> NaiveDate {
    required_on - Duration::days(i64::from(lead) + i64::from(inspection) + i64::from(buffer))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Readiness {
    /// Held at the project's site for the date.
    Ready,
    /// The rest is ordered and due in time.
    Incoming,
    /// Something is under way but it doesn't cover the need in time.
    AtRisk,
    /// Nothing covers the shortfall.
    Short,
}

impl Readiness {
    pub fn label(self) -> &'static str {
        match self {
            Readiness::Ready => "Ready",
            Readiness::Incoming => "Incoming",
            Readiness::AtRisk => "At risk",
            Readiness::Short => "Short",
        }
    }
}

/// `reserved` is held at the project's site; `incoming` is ordered and expected on or before the date
/// (less what already arrived); `under_way` is any other live plan whose order-by date hasn't passed.
pub fn readiness(needed: Qty, reserved: Qty, incoming: Qty, under_way: bool) -> Readiness {
    if reserved.0 >= needed.0 {
        Readiness::Ready
    } else if reserved.0 + incoming.0 >= needed.0 {
        Readiness::Incoming
    } else if under_way {
        Readiness::AtRisk
    } else {
        Readiness::Short
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LookaheadRow {
    pub requirement_id: Uuid,
    pub work_item_id: Uuid,
    pub project_title: String,
    pub item_code: String,
    pub item_name: String,
    pub unit: String,
    pub required_on: NaiveDate,
    pub qty: Qty,
    pub reserved: Qty,
    pub incoming: Qty,
    pub shortfall: Qty,
    pub readiness: Readiness,
    /// The earliest order-by date of its live plans; None without a plan.
    pub order_by: Option<NaiveDate>,
    /// Order-by dates are calendar days for now (see `Plan::conditional`).
    pub conditional: bool,
    /// The order-by date falls inside the window (or has passed) while the need itself is further out.
    pub long_lead: bool,
}

/// A BOQ item or purchase from the project's linked Financial project, without amounts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FinancialOption {
    pub id: Uuid,
    pub label: String,
    pub unit: Option<String>,
    pub qty: Option<Qty>,
    pub date: Option<NaiveDate>,
}

/// A project's materials: its requirements (with plans), open reservations, its site store, and whether
/// its Financial project's BOQ items and purchases can be linked by this person.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ProjectMaterials {
    pub requirements: Vec<Requirement>,
    pub reservations: Vec<Reservation>,
    pub site: Option<Location>,
    pub financial: bool,
}

/// The result of posting a movement: `created` is false when the same event was already recorded.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Posted {
    pub id: Uuid,
    pub created: bool,
}

pub const LOOKAHEAD_DAYS: [i64; 4] = [3, 7, 14, 30];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_movement_moves_from_somewhere_or_to_somewhere() {
        for k in MovementKind::ALL {
            let (from, to) = k.buckets();
            assert!(from.is_some() || to.is_some(), "{k:?}");
            if k != MovementKind::Transfer {
                assert_ne!(from, to, "{k:?} moves within one bucket");
            }
        }
        assert_eq!(MovementKind::Issue.buckets(), (Some(Bucket::OnHand), Some(Bucket::Issued)));
        assert!(Bucket::Issued.per_project() && !Bucket::OnHand.per_project());
    }

    #[test]
    fn order_by_counts_back_calendar_days() {
        let d = NaiveDate::from_ymd_opt(2027, 3, 31).unwrap();
        assert_eq!(order_by(d, 20, 2, 3), NaiveDate::from_ymd_opt(2027, 3, 6).unwrap());
        assert_eq!(order_by(d, 0, 0, 0), d);
    }

    #[test]
    fn readiness_prefers_what_is_held_then_what_is_coming() {
        let q = |n: i64| Qty(n * 10_000);
        assert_eq!(readiness(q(10), q(10), q(0), false), Readiness::Ready);
        assert_eq!(readiness(q(10), q(4), q(6), false), Readiness::Incoming);
        assert_eq!(readiness(q(10), q(4), q(5), true), Readiness::AtRisk);
        assert_eq!(readiness(q(10), q(4), q(5), false), Readiness::Short);
    }
}
