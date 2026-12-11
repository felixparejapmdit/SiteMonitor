//! A Maytungkulin's own portal: their job orders and profile, and the profile
//! changes they ask the office to make. Ownership always comes from the
//! signed-in account's worker link (D-02), never from the request.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::job_orders::JobOrderRequest;

/// Profile details a worker may ask to change, as (stored key, label). Every
/// change waits for the office (D-14); official ID, role, assignment, pay and
/// employment status are never on this list.
pub const REQUESTABLE: [(&str, &str); 5] = [
    ("phone", "Mobile number"),
    ("address", "Home address"),
    ("emergencyContact", "Emergency contact"),
    ("emergencyPhone", "Emergency contact's number"),
    ("emergencyRelationship", "Emergency contact's relationship to you"),
];

pub fn requestable_label(field: &str) -> Option<&'static str> {
    REQUESTABLE.iter().find(|(k, _)| *k == field).map(|(_, l)| *l)
}

/// The longest value accepted for a requested detail.
pub const MAX_VALUE: usize = 200;

/// What the worker sees of their own record: no pay, health or office notes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MyWorker {
    pub id: Uuid,
    pub a_number: String,
    pub name: String,
    pub trade: String,
    pub department: String,
    pub project_group: String,
    pub status: String,
    /// The requestable details' current values, in `REQUESTABLE` order.
    pub details: Vec<(String, String)>,
}

/// One day of a job order: where and what.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MyDay {
    pub status: String,
    pub area: String,
    pub project: String,
    pub task: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Portal {
    /// `None` until an admin links this account to a worker record.
    pub worker: Option<MyWorker>,
    pub today: MyDay,
    pub tomorrow: MyDay,
    /// The worker gets job orders at all (Service 5's "Issue a job order").
    pub issues_job_orders: bool,
    /// Their own job order print requests, newest first.
    pub job_order_requests: Vec<JobOrderRequest>,
    /// Their own profile change requests, newest first.
    pub profile_requests: Vec<ProfileRequest>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProfileRequestStatus {
    Pending,
    Approved,
    Rejected,
}

impl ProfileRequestStatus {
    pub fn label(self) -> &'static str {
        match self {
            ProfileRequestStatus::Pending => "Waiting for the office",
            ProfileRequestStatus::Approved => "Approved",
            ProfileRequestStatus::Rejected => "Not approved",
        }
    }
}

/// One detail: what it said when asked, and what the worker wants.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FieldChange {
    pub field: String,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProfileRequest {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub worker_name: String,
    pub requested_by_name: String,
    pub requested_at: DateTime<Utc>,
    pub changes: Vec<FieldChange>,
    pub reason: String,
    pub status: ProfileRequestStatus,
    #[serde(default)]
    pub reviewer_name: Option<String>,
    #[serde(default)]
    pub decided_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub decision_note: String,
}

/// `POST /api/portal/profile-requests`. Unknown fields (a worker ID, a role) are refused.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AskProfileChange {
    pub changes: Vec<FieldChange>,
    #[serde(default)]
    pub reason: String,
}

impl AskProfileChange {
    /// Why it can't be sent, if it can't (checked again on the server).
    pub fn problem(&self) -> Option<String> {
        if self.changes.is_empty() {
            return Some("Change at least one detail first.".into());
        }
        for c in &self.changes {
            let Some(label) = requestable_label(&c.field) else {
                return Some("That detail is kept by the office. Ask them to change it.".into());
            };
            if c.new.trim() == c.old.trim() {
                return Some(format!("{label} is the same as before."));
            }
            if c.new.chars().count() > MAX_VALUE {
                return Some(format!("{label} is too long."));
            }
        }
        let mut fields: Vec<&str> = self.changes.iter().map(|c| c.field.as_str()).collect();
        fields.sort_unstable();
        fields.dedup();
        if fields.len() != self.changes.len() {
            return Some("Each detail can be changed once per request.".into());
        }
        if self.reason.chars().count() > 500 {
            return Some("Please keep the reason under 500 characters.".into());
        }
        None
    }
}

/// `POST /api/portal/job-orders/requests`: ask the office to print my job order for a day.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AskMyJobOrder {
    pub date: String,
}

/// Today on the estate: Asia/Manila is UTC+8 all year, whatever zone the server
/// or the phone is set to (C-12).
pub fn estate_today(now: DateTime<Utc>) -> NaiveDate {
    (now + Duration::hours(8)).date_naive()
}

impl AskMyJobOrder {
    /// The days a worker may ask for: from yesterday to two weeks ahead.
    pub fn window(today: NaiveDate) -> (NaiveDate, NaiveDate) {
        (today - Duration::days(1), today + Duration::days(14))
    }

    /// Why it can't be sent, if it can't (checked again on the server).
    pub fn problem(&self, today: NaiveDate) -> Option<String> {
        let Ok(day) = NaiveDate::parse_from_str(&self.date, "%Y-%m-%d") else { return Some("Choose the date on the job order.".into()) };
        let (first, last) = Self::window(today);
        (day < first || day > last).then(|| format!("Choose a date from {first} to {last}: job orders can be asked for up to two weeks ahead."))
    }
}

/// `POST /api/profile-requests/{id}/approve|reject`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProfileDecision {
    pub note: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(field: &str, old: &str, new: &str) -> AskProfileChange {
        AskProfileChange { changes: vec![FieldChange { field: field.into(), old: old.into(), new: new.into() }], reason: String::new() }
    }

    #[test]
    fn only_listed_details_can_be_asked_for() {
        assert_eq!(ask("phone", "0917", "0918").problem(), None);
        for kept in ["name", "aNumber", "hourlyRate", "projectGroup", "status", "workerId", "role"] {
            assert!(ask(kept, "", "x").problem().is_some(), "{kept}");
        }
        assert!(ask("phone", "0917", " 0917 ").problem().is_some(), "unchanged");
        assert!(ask("address", "", &"x".repeat(MAX_VALUE + 1)).problem().is_some(), "too long");
        let twice = AskProfileChange { changes: vec![ask("phone", "1", "2").changes[0].clone(), ask("phone", "1", "3").changes[0].clone()], reason: String::new() };
        assert!(twice.problem().is_some());
        assert!(AskProfileChange::default().problem().is_some());
    }

    #[test]
    fn a_worker_id_or_role_in_the_request_is_refused() {
        assert!(serde_json::from_str::<AskProfileChange>(r#"{"changes":[],"worker_id":"00000000-0000-0000-0000-000000000001"}"#).is_err());
        assert!(serde_json::from_str::<FieldChange>(r#"{"field":"phone","old":"","new":"1","worker_id":"x"}"#).is_err());
        assert!(serde_json::from_str::<AskMyJobOrder>(r#"{"date":"2026-12-07","ids":["x"]}"#).is_err());
    }

    #[test]
    fn job_orders_are_asked_for_from_yesterday_to_two_weeks_ahead_in_manila() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        let ask = |d: &str| AskMyJobOrder { date: d.into() }.problem(today);
        for ok in ["2026-12-05", "2026-12-06", "2026-12-07", "2026-12-20"] {
            assert_eq!(ask(ok), None, "{ok}");
        }
        for bad in ["2026-12-04", "2026-12-21", "2027-12-07", "", "tomorrow"] {
            assert!(ask(bad).is_some(), "{bad}");
        }
        // 16:00 UTC is already midnight in Manila.
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        assert_eq!(estate_today(at("2026-12-06T15:59:59Z")), today);
        assert_eq!(estate_today(at("2026-12-06T16:00:00Z")), today + Duration::days(1));
        assert_eq!(estate_today(at("2026-12-05T16:00:00Z")), today);
    }
}
