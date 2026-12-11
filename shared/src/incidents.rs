//! Phase 5: night incidents (SM-F07) and duty turnovers (SM-F12), linked to
//! the existing Overnight Duty roster. The app records what happened; the
//! response itself runs through the approved DECT, security and emergency
//! channels, never through the app.

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::maintenance::Priority;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum IncidentStatus {
    Open,
    Responding,
    Mitigated,
    Closed,
}

impl IncidentStatus {
    pub const ALL: [IncidentStatus; 4] = [IncidentStatus::Open, IncidentStatus::Responding, IncidentStatus::Mitigated, IncidentStatus::Closed];
    pub fn label(self) -> &'static str {
        match self {
            IncidentStatus::Open => "Open",
            IncidentStatus::Responding => "Responding",
            IncidentStatus::Mitigated => "Made safe",
            IncidentStatus::Closed => "Closed",
        }
    }
}

/// One person on the duty roster for the night, as it stood when the incident
/// was recorded (later roster edits don't rewrite it).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct RosterSlot {
    pub duty_area_id: String,
    #[serde(default)]
    pub duty_area_name: String,
    #[serde(default)]
    pub shift_time: String,
    pub a_number: String,
    #[serde(default)]
    pub worker_id: Option<Uuid>,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Incident {
    pub id: Uuid,
    pub number: String,
    pub occurred_at: DateTime<Utc>,
    pub area_id: Uuid,
    #[serde(default)]
    pub location_detail: String,
    #[serde(default)]
    pub category: String,
    pub description: String,
    pub priority: Priority,
    pub reporter_name: String,
    #[serde(default)]
    pub reporter_worker_id: Option<Uuid>,
    #[serde(default)]
    pub form_serial: String,
    /// The night the incident belongs to (an incident at 02:00 belongs to the previous evening's duty).
    pub duty_date: NaiveDate,
    #[serde(default)]
    pub on_duty: Vec<RosterSlot>,
    #[serde(default)]
    pub outside_duty_hours: bool,
    #[serde(default)]
    pub duty_officer_worker_id: Option<Uuid>,
    #[serde(default)]
    pub duty_officer_name: String,
    #[serde(default)]
    pub dispatched_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub acknowledged_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub arrived_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub mitigated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub closed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub external_contact: String,
    #[serde(default)]
    pub external_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub actions: String,
    #[serde(default)]
    pub mitigation: String,
    #[serde(default)]
    pub handover_notes: String,
    pub status: IncidentStatus,
    #[serde(default)]
    pub issue_id: Option<Uuid>,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IncidentEvent {
    pub id: Uuid,
    pub incident_id: Uuid,
    pub kind: String,
    #[serde(default)]
    pub detail: serde_json::Value,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub actor: Option<Uuid>,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IncidentFull {
    pub incident: Incident,
    pub area_label: String,
    pub responders: Vec<Uuid>,
    pub events: Vec<IncidentEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct NewIncident {
    pub occurred_at: Option<DateTime<Utc>>,
    pub area_id: Option<Uuid>,
    #[serde(default)]
    pub location_detail: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    pub priority: Option<Priority>,
    #[serde(default)]
    pub reporter_name: String,
    #[serde(default)]
    pub reporter_worker_id: Option<Uuid>,
    #[serde(default)]
    pub form_serial: String,
    #[serde(default)]
    pub duty_officer_worker_id: Option<Uuid>,
    #[serde(default)]
    pub duty_officer_name: String,
}

/// The daily duty turnover (SM-F12). The incoming person acknowledges it
/// under their own account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Turnover {
    pub id: Uuid,
    /// None is an estate-wide turnover, readable only by office-wide staff.
    #[serde(default)]
    pub area_id: Option<Uuid>,
    pub duty_date: NaiveDate,
    pub outgoing_name: String,
    #[serde(default)]
    pub outgoing_worker_id: Option<Uuid>,
    pub incoming_name: String,
    #[serde(default)]
    pub incoming_worker_id: Option<Uuid>,
    /// Explicit account identity; a name or personnel record is not a login.
    #[serde(default)]
    pub incoming_user_id: Option<Uuid>,
    #[serde(default)]
    pub unresolved: String,
    #[serde(default)]
    pub restricted_areas: String,
    #[serde(default)]
    pub pending_actions: String,
    #[serde(default)]
    pub responsible: String,
    #[serde(default)]
    pub open_incidents: Vec<Uuid>,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub acknowledged_by: Option<Uuid>,
    #[serde(default)]
    pub acknowledged_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub version: i32,
}

/// Only the identity needed to name an incoming duty account, never its
/// contact details, assigned zones or permission overrides.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TurnoverPerson {
    pub id: Uuid,
    pub name: String,
}

/// The duty night a local time belongs to: nights run from the evening into
/// the morning, so anything before noon belongs to the previous day's night.
pub fn duty_night(local: NaiveDateTime) -> NaiveDate {
    if local.hour() < 12 {
        local.date() - Duration::days(1)
    } else {
        local.date()
    }
}

/// A duty area's shift time as Service 5 stores it: "21:00", "9:00 PM", or a
/// range such as "22:00-06:00" or "10:00 PM to 6:00 AM". Returns the start
/// and, for a range, the end.
pub fn parse_shift(s: &str) -> Option<(NaiveTime, Option<NaiveTime>)> {
    let one = |x: &str| {
        let x = x.trim().to_uppercase();
        ["%H:%M", "%H:%M:%S", "%I:%M %p", "%I:%M%p"].iter().find_map(|f| NaiveTime::parse_from_str(&x, f).ok())
    };
    let normalized = s.to_lowercase().replace(" to ", "-").replace('\u{2013}', "-");
    let mut parts = normalized.splitn(2, '-');
    let start = one(parts.next()?)?;
    let end = parts.next().and_then(one);
    Some((start, end))
}

/// Whether a local time falls inside the covered hours of its night: from the
/// earliest rostered shift start to the morning end (proposed 06:00). A start
/// before noon (such as a 02:00 watch) is on the morning after the evening.
pub fn within_duty_hours(local: NaiveDateTime, shift_starts: &[NaiveTime], morning_end: NaiveTime) -> bool {
    let night = duty_night(local);
    let Some(start) = shift_starts.iter().map(|t| if t.hour() < 12 { (night + Duration::days(1)).and_time(*t) } else { night.and_time(*t) }).min() else { return false };
    local >= start && local < (night + Duration::days(1)).and_time(morning_end)
}

/// Recorded times must follow each other: occurred, dispatched, arrived, made
/// safe, closed (acknowledgment comes after dispatch).
pub fn check_timeline(i: &Incident) -> Result<(), &'static str> {
    let chain = [Some(i.occurred_at), i.dispatched_at, i.arrived_at, i.mitigated_at, i.closed_at];
    let mut last: Option<DateTime<Utc>> = None;
    for t in chain.into_iter().flatten() {
        if last.is_some_and(|l| t < l) {
            return Err("Times must follow each other: occurred, dispatched, arrived, made safe, closed.");
        }
        last = Some(t);
    }
    if (i.acknowledged_at.is_some() || i.arrived_at.is_some()) && i.dispatched_at.is_none() {
        return Err("Record the dispatch first.");
    }
    if let (Some(a), Some(d)) = (i.acknowledged_at, i.dispatched_at) {
        if a < d {
            return Err("Acknowledgment can't be before the dispatch.");
        }
    }
    Ok(())
}

/// What a status needs before it can be set.
pub fn check_status(i: &Incident) -> Result<(), &'static str> {
    match i.status {
        IncidentStatus::Responding if i.dispatched_at.is_none() => Err("Record when responders were dispatched."),
        IncidentStatus::Mitigated if i.mitigated_at.is_none() || i.mitigation.trim().is_empty() => Err("Record when and how it was made safe."),
        IncidentStatus::Closed if i.closed_at.is_none() || i.handover_notes.trim().is_empty() => Err("Closing needs the time and the turnover notes."),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn nights_cross_midnight() {
        assert_eq!(duty_night(at(3, 2, 15)), NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(), "02:15 belongs to the previous evening");
        assert_eq!(duty_night(at(2, 22, 0)), NaiveDate::from_ymd_opt(2026, 12, 2).unwrap());
        let starts = [NaiveTime::from_hms_opt(21, 0, 0).unwrap(), NaiveTime::from_hms_opt(20, 0, 0).unwrap()];
        let six = NaiveTime::from_hms_opt(6, 0, 0).unwrap();
        assert!(within_duty_hours(at(2, 20, 0), &starts, six), "the earliest shift start counts");
        assert!(within_duty_hours(at(3, 5, 59), &starts, six));
        assert!(!within_duty_hours(at(3, 6, 0), &starts, six));
        assert!(!within_duty_hours(at(2, 19, 0), &starts, six), "before the earliest shift is not covered");
        assert!(!within_duty_hours(at(2, 22, 0), &[], six), "no roster, no covered hours");
    }

    #[test]
    fn shifts_starting_after_midnight_are_the_next_morning() {
        let t = |h: u32, m: u32| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        let split = [t(22, 0), t(2, 0)];
        assert!(!within_duty_hours(at(2, 20, 30), &split, t(6, 0)), "the 02:00 watch doesn't open the evening");
        assert!(within_duty_hours(at(2, 23, 0), &split, t(6, 0)));
        assert!(within_duty_hours(at(3, 5, 0), &split, t(6, 0)));
        assert!(!within_duty_hours(at(3, 7, 0), &split, t(6, 0)));
        assert!(!within_duty_hours(at(2, 15, 0), &[t(2, 0)], t(6, 0)), "a lone 02:00 start covers only the small hours");
        assert!(within_duty_hours(at(3, 3, 0), &[t(2, 0)], t(6, 0)));
    }

    #[test]
    fn shift_times_as_service5_stores_them() {
        let t = |h: u32, m: u32| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        assert_eq!(parse_shift("21:00"), Some((t(21, 0), None)));
        assert_eq!(parse_shift("22:00-06:00"), Some((t(22, 0), Some(t(6, 0)))));
        assert_eq!(parse_shift(" 22:00 - 06:00 "), Some((t(22, 0), Some(t(6, 0)))));
        assert_eq!(parse_shift("9:00 PM"), Some((t(21, 0), None)));
        assert_eq!(parse_shift("10:00 PM to 6:00 AM"), Some((t(22, 0), Some(t(6, 0)))));
        assert_eq!(parse_shift("night"), None);
    }

    #[test]
    fn timeline_and_status_rules() {
        let t0 = DateTime::parse_from_rfc3339("2026-12-02T15:00:00Z").unwrap().with_timezone(&Utc);
        let mut i: Incident = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "number": "INC-2026-000001", "occurred_at": t0, "area_id": Uuid::nil(), "description": "Burst pipe",
            "priority": "P1", "reporter_name": "Guard", "duty_date": "2026-12-02", "status": "Open", "created_at": t0
        }))
        .unwrap();
        assert!(check_timeline(&i).is_ok());
        i.arrived_at = Some(t0 + Duration::minutes(5));
        assert!(check_timeline(&i).is_err(), "arrival needs a dispatch");
        i.dispatched_at = Some(t0 + Duration::minutes(10));
        assert!(check_timeline(&i).is_err(), "arrival before dispatch");
        i.arrived_at = Some(t0 + Duration::minutes(15));
        assert!(check_timeline(&i).is_ok());
        i.status = IncidentStatus::Mitigated;
        assert!(check_status(&i).is_err());
        i.mitigated_at = Some(t0 + Duration::minutes(30));
        i.mitigation = "Main valve closed".into();
        assert!(check_status(&i).is_ok());
        i.status = IncidentStatus::Closed;
        i.closed_at = Some(t0 + Duration::hours(2));
        assert!(check_status(&i).is_err(), "closing needs turnover notes");
        i.handover_notes = "Plumber booked 08:00".into();
        assert!(check_status(&i).is_ok() && check_timeline(&i).is_ok());
    }
}
