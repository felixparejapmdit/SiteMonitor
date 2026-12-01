//! Maintenance workspace: paper-first field work, digital office.
//!
//! Field monitors work on uniquely numbered paper forms (SM-F01…F12); the
//! office plans, issues, encodes, assigns, verifies and reports. Each record
//! struct mirrors one `maint_*` table column for column (rows are read with
//! `to_jsonb`), so the server and the browser share one definition.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn now() -> DateTime<Utc> {
    Utc::now()
}

// ------------------------------------------------------------------ monitors (1B)

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum MonitorRole {
    ZoneMonitor,
    SubZoneMonitor,
    BackupMonitor,
}

impl MonitorRole {
    pub const ALL: [MonitorRole; 3] = [MonitorRole::ZoneMonitor, MonitorRole::SubZoneMonitor, MonitorRole::BackupMonitor];
    pub fn label(self) -> &'static str {
        match self {
            MonitorRole::ZoneMonitor => "Zone monitor",
            MonitorRole::SubZoneMonitor => "Sub-zone monitor",
            MonitorRole::BackupMonitor => "Backup monitor",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            MonitorRole::ZoneMonitor => "ZoneMonitor",
            MonitorRole::SubZoneMonitor => "SubZoneMonitor",
            MonitorRole::BackupMonitor => "BackupMonitor",
        }
    }
    pub fn is_primary(self) -> bool {
        self != MonitorRole::BackupMonitor
    }
}

/// A monitoring responsibility (not a work-area or crew assignment): who
/// inspects which zone, from when to when. History is never rewritten; an
/// assignment ends with a date and a reason.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorAssignment {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub area_id: Uuid,
    pub role: MonitorRole,
    pub effective_from: NaiveDate,
    #[serde(default)]
    pub effective_to: Option<NaiveDate>,
    /// Days and hours covered, as agreed (e.g. "Mon–Sat 07:00–16:00").
    #[serde(default)]
    pub coverage: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub ended_reason: String,
    #[serde(default)]
    pub approved_by: Option<Uuid>,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
}

impl MonitorAssignment {
    pub fn active_on(&self, day: NaiveDate) -> bool {
        self.effective_from <= day && self.effective_to.map_or(true, |end| day <= end)
    }
    /// Whether two assignments' date ranges share at least one day.
    pub fn overlaps(&self, other: &MonitorAssignment) -> bool {
        let end_a = self.effective_to.unwrap_or(NaiveDate::MAX);
        let end_b = other.effective_to.unwrap_or(NaiveDate::MAX);
        self.effective_from <= end_b && other.effective_from <= end_a
    }
}

/// One zone's monitoring on a given day: its primary monitor, backups, and problems.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoverageRow {
    pub area_id: Uuid,
    pub area_label: String,
    pub depth: usize,
    pub primary: Option<MonitorAssignment>,
    pub backups: Vec<MonitorAssignment>,
    /// No primary monitor that day.
    pub gap: bool,
    /// More than one primary monitor of the same role that day (should never happen).
    pub overlap: bool,
}

// ------------------------------------------------------------------ templates, schedules, forms (1B)

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum TemplateStatus {
    Draft,
    Published,
    Retired,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TemplateItem {
    pub key: String,
    pub label: String,
    /// Checked by a qualified technician only, never by a general monitor.
    #[serde(default)]
    pub technical_only: bool,
}

/// A versioned checklist. Published versions never change; a change is a new
/// draft version, and forms keep the version they were issued with.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChecklistTemplate {
    pub id: Uuid,
    /// One family of versions, e.g. `sm-f01-daily`.
    pub slug: String,
    /// Paper form code, e.g. `SM-F01`.
    pub form_code: String,
    pub name: String,
    pub version: i32,
    pub status: TemplateStatus,
    pub items: Vec<TemplateItem>,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub published_by: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Frequency {
    Daily,
    Weekly,
}

/// A recurring inspection: which checklist, where, how often. Changes apply
/// going forward: a schedule is ended and a new one started.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectionSchedule {
    pub id: Uuid,
    pub template_slug: String,
    pub area_id: Uuid,
    pub frequency: Frequency,
    /// 0 = Monday … 6 = Sunday, for weekly schedules.
    #[serde(default)]
    pub weekday: Option<i16>,
    /// Local "HH:MM" the paper form is due back.
    pub due_time: String,
    /// Fixed inspector; when empty, the zone's monitor on the day is used.
    #[serde(default)]
    pub assignee_worker_id: Option<Uuid>,
    pub starts_on: NaiveDate,
    #[serde(default)]
    pub ended_on: Option<NaiveDate>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
}

impl InspectionSchedule {
    /// The days in `from..=to` this schedule falls due.
    pub fn due_dates(&self, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
        let start = from.max(self.starts_on);
        let end = self.ended_on.map_or(to, |e| e.min(to));
        let mut out = vec![];
        let mut d = start;
        while d <= end {
            let due = match self.frequency {
                Frequency::Daily => true,
                Frequency::Weekly => self.weekday.is_some_and(|w| w as u32 == d.weekday().num_days_from_monday()),
            };
            if due {
                out.push(d);
            }
            d += Duration::days(1);
        }
        out
    }
    pub fn occurrence_key(&self, day: NaiveDate) -> String {
        format!("{}:{}", self.id, day)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum OccurrenceStatus {
    /// Planned; no paper form issued yet.
    Scheduled,
    /// A form went out.
    Issued,
    /// The paper came back to the office.
    Returned,
    /// Its results are in the system (Phase 2).
    Encoded,
    /// Due and no form came back; kept, never deleted.
    Missing,
    /// Not applicable that day (holiday, restricted access), with a reason.
    Excepted,
}

impl OccurrenceStatus {
    pub fn label(self) -> &'static str {
        match self {
            OccurrenceStatus::Scheduled => "Scheduled",
            OccurrenceStatus::Issued => "Issued",
            OccurrenceStatus::Returned => "Returned",
            OccurrenceStatus::Encoded => "Encoded",
            OccurrenceStatus::Missing => "Missing",
            OccurrenceStatus::Excepted => "Excepted",
        }
    }
}

/// One scheduled inspection, generated exactly once per schedule and day.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Occurrence {
    pub id: Uuid,
    pub schedule_id: Uuid,
    pub occurrence_key: String,
    pub area_id: Uuid,
    /// The template version in force when it was generated.
    pub template_id: Uuid,
    pub due_on: NaiveDate,
    pub due_time: String,
    #[serde(default)]
    pub assignee_worker_id: Option<Uuid>,
    pub status: OccurrenceStatus,
    #[serde(default)]
    pub reason: String,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum FormStatus {
    Issued,
    Returned,
    Encoded,
    Void,
    Missing,
}

impl FormStatus {
    pub fn label(self) -> &'static str {
        match self {
            FormStatus::Issued => "Issued",
            FormStatus::Returned => "Returned",
            FormStatus::Encoded => "Encoded",
            FormStatus::Void => "Void",
            FormStatus::Missing => "Missing",
        }
    }
}

/// A printed, serial-numbered paper form. Serials are never reused, voided or not.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PaperForm {
    pub id: Uuid,
    pub serial: String,
    pub form_code: String,
    pub template_id: Uuid,
    #[serde(default)]
    pub occurrence_id: Option<Uuid>,
    pub area_id: Uuid,
    #[serde(default)]
    pub assignee_worker_id: Option<Uuid>,
    #[serde(default)]
    pub due_on: Option<NaiveDate>,
    pub status: FormStatus,
    pub issued_at: DateTime<Utc>,
    #[serde(default)]
    pub issued_by: Option<Uuid>,
    #[serde(default)]
    pub returned_at: Option<DateTime<Utc>>,
    /// Who received it at the office, as written on the paper.
    #[serde(default)]
    pub received_by: String,
    /// Void / missing reason.
    #[serde(default)]
    pub reason: String,
    #[serde(default = "yes_one")]
    pub print_count: i32,
    #[serde(default)]
    pub last_printed_at: Option<DateTime<Utc>>,
}

fn yes_one() -> i32 {
    1
}

/// The register's append-only history of a form: issued, reprinted, returned, voided, missing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FormEvent {
    pub id: Uuid,
    pub form_id: Uuid,
    pub kind: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub actor: Option<Uuid>,
    pub at: DateTime<Utc>,
}

/// A form row with what the register shows next to it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FormRow {
    #[serde(flatten)]
    pub form: PaperForm,
    pub area_label: String,
    pub template_version: i32,
}

/// Everything a printed form needs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FormPrint {
    pub form: PaperForm,
    pub template: ChecklistTemplate,
    pub area_label: String,
    pub due_time: String,
}

/// `SM-F01-2026-000123`: form, year, a sequence that never repeats.
pub fn form_serial(form_code: &str, year: i32, seq: i64) -> String {
    format!("{}-{year}-{seq:06}", form_code.trim().to_uppercase())
}

/// Turns a label into a stable item key.
pub fn item_key(label: &str) -> String {
    let mut s: String = label.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    s.trim_matches('-').to_string()
}

/// Whether "HH:MM" is a real time of day.
pub fn valid_hhmm(t: &str) -> bool {
    let mut it = t.split(':');
    match (it.next().and_then(|h| h.parse::<u32>().ok()), it.next().and_then(|m| m.parse::<u32>().ok()), it.next()) {
        (Some(h), Some(m), None) => h < 24 && m < 60 && t.len() == 5,
        _ => false,
    }
}

/// SM-F01 proposed checklist (FORMS reference). Labelled "proposed": the exact
/// checklist needs management approval before it is published.
pub const SM_F01_PROPOSED: &[&str] = &[
    "Cleanliness", "Material arrangement", "Clear paths", "Paint", "Walls / ceilings", "Cracks / damage", "Water stains / leaks", "Abnormal odors",
    "Visible plumbing", "Drainage / standing water", "Lighting / visible electrical condition", "Doors / locks / gates", "Garden", "Construction housekeeping",
    "Protection of finishes", "Safety hazards", "Visible facility abnormalities", "Pending concern follow-up",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    #[test]
    fn assignments_overlap_by_dates() {
        let a: MonitorAssignment = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "worker_id": Uuid::nil(), "area_id": Uuid::nil(), "role": "ZoneMonitor", "effective_from": "2026-12-01", "effective_to": "2026-12-31"
        }))
        .unwrap();
        let mut b = a.clone();
        b.effective_from = d(12, 31);
        b.effective_to = None;
        assert!(a.overlaps(&b), "sharing the last day is an overlap");
        b.effective_from = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        assert!(!a.overlaps(&b));
        assert!(a.active_on(d(12, 15)) && !a.active_on(d(11, 30)));
    }

    #[test]
    fn schedules_fall_due_on_their_days_only() {
        let mut s: InspectionSchedule = serde_json::from_value(serde_json::json!({
            "id": Uuid::from_u128(7), "template_slug": "sm-f01-daily", "area_id": Uuid::nil(), "frequency": "Daily",
            "due_time": "16:55", "starts_on": "2026-12-02"
        }))
        .unwrap();
        // 2026-11-30 is a Monday.
        assert_eq!(s.due_dates(d(11, 30), d(12, 6)).len(), 5, "starts on the 2nd");
        s.ended_on = Some(d(12, 4));
        assert_eq!(s.due_dates(d(11, 30), d(12, 6)), vec![d(12, 2), d(12, 3), d(12, 4)], "ends going forward");
        s.ended_on = None;
        s.frequency = Frequency::Weekly;
        s.weekday = Some(4); // Friday
        assert_eq!(s.due_dates(d(11, 30), d(12, 13)), vec![d(12, 4), d(12, 11)]);
        assert_eq!(s.occurrence_key(d(12, 4)), format!("{}:2026-12-04", Uuid::from_u128(7)));
    }

    #[test]
    fn serials_and_times() {
        assert_eq!(form_serial("sm-f01", 2026, 7), "SM-F01-2026-000007");
        assert!(valid_hhmm("16:55") && valid_hhmm("00:00"));
        assert!(!valid_hhmm("24:00") && !valid_hhmm("7:5") && !valid_hhmm("16:55:00"));
        assert_eq!(item_key("Walls / ceilings"), "walls-ceilings");
    }
}
