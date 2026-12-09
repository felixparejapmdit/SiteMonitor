//! Maintenance workspace: paper-first field work, digital office.
//!
//! Field monitors work on uniquely numbered paper forms (SM-F01…F12); the
//! office plans, issues, encodes, assigns, verifies and reports. Each record
//! struct mirrors one `maint_*` table column for column (rows are read with
//! `to_jsonb`), so the server and the browser share one definition.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::Asset;

/// Categories live inside the Maintenance workspace. Residential is reserved
/// for its importer and pages; the existing paper workflow is General.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum MaintenanceCategory {
    #[default]
    General,
    Residential,
}

impl MaintenanceCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General Maintenance",
            Self::Residential => "Residential Maintenance",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Residential => "Residential",
        }
    }
}

/// A legacy maintenance repair whose category needs an explicit decision.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaintenanceCategoryReview {
    pub table_name: String,
    pub record_id: Uuid,
    pub title: String,
    pub reason: String,
}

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

// ------------------------------------------------------------------ inspections & concerns (Phase 2)

/// A checklist result as marked on paper. A blank item is simply not encoded:
/// it is never taken as OK.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Answer {
    Ok,
    Defect,
    NotApplicable,
    NotInspected,
}

impl Answer {
    pub const ALL: [Answer; 4] = [Answer::Ok, Answer::Defect, Answer::NotApplicable, Answer::NotInspected];
    /// Filipino first, as printed on SM-F01.
    pub fn label(self) -> &'static str {
        match self {
            Answer::Ok => "Maayos",
            Answer::Defect => "May sira",
            Answer::NotApplicable => "Hindi applicable",
            Answer::NotInspected => "Hindi nasuri",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Answer::Ok => "Ok",
            Answer::Defect => "Defect",
            Answer::NotApplicable => "NotApplicable",
            Answer::NotInspected => "NotInspected",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum InspectionStatus {
    Draft,
    Submitted,
    ReturnedForCorrection,
    Accepted,
}

impl InspectionStatus {
    pub fn label(self) -> &'static str {
        match self {
            InspectionStatus::Draft => "Draft",
            InspectionStatus::Submitted => "Submitted",
            InspectionStatus::ReturnedForCorrection => "Returned for correction",
            InspectionStatus::Accepted => "Accepted",
        }
    }
}

/// One encoding of one paper form. A correction is a new revision; the
/// original stays with its reason.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Inspection {
    pub id: Uuid,
    pub form_id: Uuid,
    #[serde(default)]
    pub occurrence_id: Option<Uuid>,
    pub area_id: Uuid,
    pub template_id: Uuid,
    pub revision: i32,
    #[serde(default)]
    pub supersedes: Option<Uuid>,
    pub status: InspectionStatus,
    /// Who actually inspected (from the paper), not the account that encodes it.
    #[serde(default)]
    pub inspector_worker_id: Option<Uuid>,
    #[serde(default)]
    pub inspector_name: String,
    /// The zone monitor who reviewed and signed the paper.
    #[serde(default)]
    pub reviewer_name: String,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub received_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub late: bool,
    #[serde(default)]
    pub encoded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub encoded_at: DateTime<Utc>,
    #[serde(default)]
    pub submitted_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub reviewed_by: Option<Uuid>,
    #[serde(default)]
    pub reviewed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub correction_reason: String,
    /// Every account that saved or submitted this revision: none of them may review it.
    #[serde(default)]
    pub encoders: Vec<Uuid>,
    #[serde(default)]
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectionAnswer {
    pub inspection_id: Uuid,
    pub item_key: String,
    pub result: Answer,
    /// Why N/A or not inspected.
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub observation: String,
    #[serde(default)]
    pub location_detail: String,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    /// The SM-F02 serial written on the checklist for a defect.
    #[serde(default)]
    pub f02_ref: String,
    /// The concern this observation is recorded on (defects only).
    #[serde(default)]
    pub issue_id: Option<Uuid>,
    /// Suggested priority from the paper, used when submit creates the concern.
    #[serde(default)]
    pub new_priority: Option<Priority>,
}

/// One answer as encoded: a defect either links to an existing concern (a
/// confirmed duplicate) or asks for a new one.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AnswerInput {
    pub item_key: String,
    pub result: Option<Answer>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub observation: String,
    #[serde(default)]
    pub location_detail: String,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    #[serde(default)]
    pub f02_ref: String,
    #[serde(default)]
    pub link_issue: Option<Uuid>,
    #[serde(default)]
    pub priority: Option<Priority>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SaveInspection {
    pub form_id: Uuid,
    #[serde(default)]
    pub inspector_worker_id: Option<Uuid>,
    #[serde(default)]
    pub inspector_name: String,
    #[serde(default)]
    pub reviewer_name: String,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub ended_at: Option<DateTime<Utc>>,
    pub answers: Vec<AnswerInput>,
    #[serde(default)]
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectionSheet {
    pub inspection: Inspection,
    pub answers: Vec<AnswerInput>,
    pub serial: String,
    pub area_label: String,
    pub template: ChecklistTemplate,
    /// Checklist items left blank on paper (partial checklist).
    pub blanks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectionRow {
    #[serde(flatten)]
    pub inspection: Inspection,
    pub serial: String,
    pub area_label: String,
    pub defects: i64,
    pub blanks: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Priority {
    P1,
    P2,
    P3,
    P4,
}

impl Priority {
    pub const ALL: [Priority; 4] = [Priority::P1, Priority::P2, Priority::P3, Priority::P4];
    pub fn label(self) -> &'static str {
        match self {
            Priority::P1 => "P1 \u{b7} immediate",
            Priority::P2 => "P2 \u{b7} urgent",
            Priority::P3 => "P3 \u{b7} regular",
            Priority::P4 => "P4 \u{b7} planned",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::P1 => "P1",
            Priority::P2 => "P2",
            Priority::P3 => "P3",
            Priority::P4 => "P4",
        }
    }
}

/// The maintenance lifecycle of a concern. Work-level stages (materials,
/// verification) arrive with work orders in Phase 3.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ConcernStatus {
    Open,
    Assigned,
    InProgress,
    AwaitingMaterials,
    Mitigated,
    AwaitingVerification,
    Closed,
    Cancelled,
}

impl ConcernStatus {
    pub fn label(self) -> &'static str {
        match self {
            ConcernStatus::Open => "Open",
            ConcernStatus::Assigned => "Assigned",
            ConcernStatus::InProgress => "In progress",
            ConcernStatus::AwaitingMaterials => "Waiting (materials, approval or contractor)",
            ConcernStatus::Mitigated => "Temporarily mitigated",
            ConcernStatus::AwaitingVerification => "Awaiting verification",
            ConcernStatus::Closed => "Closed",
            ConcernStatus::Cancelled => "Cancelled",
        }
    }
    pub fn is_active(self) -> bool {
        !matches!(self, ConcernStatus::Closed | ConcernStatus::Cancelled)
    }
}

/// The maintenance side of a concern; the concern itself is a row in the one
/// shared issue registry (`decision_alerts`, domain Maintenance, origin Paper).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConcernDetail {
    pub issue_id: Uuid,
    pub priority: Priority,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub location_detail: String,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    #[serde(default)]
    pub reporter_worker_id: Option<Uuid>,
    #[serde(default)]
    pub reporter_name: String,
    #[serde(default)]
    pub discovered_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub immediate_action: String,
    #[serde(default)]
    pub notified: String,
    #[serde(default)]
    pub notified_at: Option<DateTime<Utc>>,
    /// The paper SM-F02 serial, when there is one (unique).
    #[serde(default)]
    pub f02_serial: String,
    #[serde(default)]
    pub source_inspection_id: Option<Uuid>,
    #[serde(default)]
    pub received_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub encoded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub encoded_at: DateTime<Utc>,
    pub status: ConcernStatus,
    #[serde(default)]
    pub owner_worker_id: Option<Uuid>,
    #[serde(default)]
    pub owner_department: String,
    #[serde(default)]
    pub target_date: Option<NaiveDate>,
    #[serde(default)]
    pub closed_at: Option<DateTime<Utc>>,
    /// SM-F02: the SM-F01 serial the slip refers to, and who reviewed the slip.
    #[serde(default)]
    pub related_f01_serial: String,
    #[serde(default)]
    pub reviewer_name: String,
    /// How a concern was closed without work (duplicate, not a defect, ...), with the reason.
    #[serde(default)]
    pub disposition: String,
    #[serde(default)]
    pub disposition_reason: String,
    #[serde(default)]
    pub version: i32,
}

/// One form on a zone consolidation (SM-F03).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConsolidationForm {
    pub serial: String,
    #[serde(default)]
    pub due_on: Option<NaiveDate>,
    pub status: String,
    pub area_label: String,
}

/// A concern referred to on a zone consolidation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DefectRef {
    pub issue_id: Uuid,
    pub title: String,
    #[serde(default)]
    pub f02_serial: String,
    pub priority: Priority,
    pub status: ConcernStatus,
}

/// What the register shows for a zone and period: what the zone monitor
/// checks, signs and submits on SM-F03.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ConsolidationSummary {
    pub area_label: String,
    pub expected: i32,
    pub received: i32,
    pub missing: i32,
    pub forms: Vec<ConsolidationForm>,
    pub defect_refs: Vec<DefectRef>,
    /// Open P1 and P2 concerns in the zone (proposed unresolved risks).
    pub open_risks: Vec<DefectRef>,
}

/// SM-F03 as endorsed and submitted by the zone monitor (the counts and
/// references are frozen when it is recorded).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Consolidation {
    pub id: Uuid,
    pub area_id: Uuid,
    pub period_from: NaiveDate,
    pub period_to: NaiveDate,
    pub zone_monitor_name: String,
    #[serde(default)]
    pub zone_monitor_worker_id: Option<Uuid>,
    pub expected: i32,
    pub received: i32,
    pub missing: i32,
    #[serde(default)]
    pub forms: Vec<ConsolidationForm>,
    #[serde(default)]
    pub defect_refs: Vec<DefectRef>,
    #[serde(default)]
    pub unresolved_risks: String,
    #[serde(default)]
    pub endorsement: String,
    pub submitted_at: DateTime<Utc>,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub recorded_at: DateTime<Utc>,
}

/// Authorized ways to close a concern without a verified work order.
pub const DISPOSITIONS: [&str; 4] = ["Duplicate", "Not a defect", "Resolved without a work order", "No longer applicable"];

/// A concern as the Concerns page shows it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Concern {
    pub id: Uuid,
    pub area_id: Uuid,
    pub area_label: String,
    pub title: String,
    pub description: String,
    pub created_at: DateTime<Utc>,
    pub detail: ConcernDetail,
    pub observations: i64,
    /// Set once authorized staff sent it to the owner's decision queue.
    #[serde(default)]
    pub decision_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConcernEvent {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub kind: String,
    #[serde(default)]
    pub detail: serde_json::Value,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub actor: Option<Uuid>,
    pub at: DateTime<Utc>,
}

/// A defect observed on an inspection, linked to its concern.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    pub inspection_id: Uuid,
    pub serial: String,
    pub item_key: String,
    pub observation: String,
    #[serde(default)]
    pub location_detail: String,
    pub inspected_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConcernFull {
    pub concern: Concern,
    pub events: Vec<ConcernEvent>,
    pub observations: Vec<Observation>,
}

/// SM-F02 as encoded, or the office's own record of a reported concern.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct NewConcern {
    pub area_id: Option<Uuid>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub priority: Option<Priority>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub location_detail: String,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    #[serde(default)]
    pub reporter_worker_id: Option<Uuid>,
    #[serde(default)]
    pub reporter_name: String,
    #[serde(default)]
    pub discovered_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub immediate_action: String,
    #[serde(default)]
    pub notified: String,
    #[serde(default)]
    pub notified_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub f02_serial: String,
    #[serde(default)]
    pub received_at: Option<DateTime<Utc>>,
    /// The SM-F01 serial written on the slip, and the reviewer who signed it.
    #[serde(default)]
    pub related_f01_serial: String,
    #[serde(default)]
    pub reviewer_name: String,
}

/// The paper rules for one checklist line.
pub fn check_answer(a: &AnswerInput) -> Result<(), &'static str> {
    match a.result {
        None => Ok(()),
        Some(Answer::NotApplicable | Answer::NotInspected) if a.reason.trim().is_empty() => Err("N/A and not inspected need the reason written on the form."),
        Some(Answer::Defect) if a.observation.trim().is_empty() => Err("A defect needs the observation (what was seen)."),
        _ => Ok(()),
    }
}

// ------------------------------------------------------------------ work orders (Phase 3)

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum WorkStatus {
    AwaitingAssessment,
    Assigned,
    InProgress,
    AwaitingMaterials,
    AwaitingApproval,
    AwaitingContractor,
    Mitigated,
    AwaitingVerification,
    FailedVerification,
    Closed,
    Cancelled,
}

impl WorkStatus {
    pub fn label(self) -> &'static str {
        match self {
            WorkStatus::AwaitingAssessment => "Awaiting assessment",
            WorkStatus::Assigned => "Assigned",
            WorkStatus::InProgress => "In progress",
            WorkStatus::AwaitingMaterials => "Awaiting materials",
            WorkStatus::AwaitingApproval => "Awaiting approval",
            WorkStatus::AwaitingContractor => "Awaiting contractor",
            WorkStatus::Mitigated => "Temporarily mitigated",
            WorkStatus::AwaitingVerification => "Completed, awaiting verification",
            WorkStatus::FailedVerification => "Failed verification",
            WorkStatus::Closed => "Verified and closed",
            WorkStatus::Cancelled => "Cancelled",
        }
    }
    pub fn is_open(self) -> bool {
        !matches!(self, WorkStatus::Closed | WorkStatus::Cancelled)
    }
    /// Waiting states keep the reason they are waiting.
    pub fn is_waiting(self) -> bool {
        matches!(self, WorkStatus::AwaitingMaterials | WorkStatus::AwaitingApproval | WorkStatus::AwaitingContractor)
    }
    /// Moves a person can make by hand. Completion, verification, closure,
    /// reopening and cancellation have their own endpoints and guards.
    pub fn can_move(self, to: WorkStatus) -> bool {
        use WorkStatus::*;
        let working = matches!(self, Assigned | InProgress | AwaitingMaterials | AwaitingApproval | AwaitingContractor | Mitigated | FailedVerification);
        match to {
            Assigned => self == AwaitingAssessment,
            InProgress | AwaitingMaterials | AwaitingApproval | AwaitingContractor | Mitigated => working && self != to,
            _ => false,
        }
    }
}

/// A maintenance work order: not a replacement for Service 5's daily
/// assignments, and separate from construction projects (which it may link).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkOrder {
    pub id: Uuid,
    pub wo_number: String,
    pub title: String,
    #[serde(default)]
    pub scope: String,
    pub priority: Priority,
    pub status: WorkStatus,
    #[serde(default)]
    pub status_reason: String,
    pub area_id: Uuid,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    /// An optional link to a construction project (warranty, defect follow-up).
    #[serde(default)]
    pub work_item_id: Option<Uuid>,
    #[serde(default)]
    pub lead_worker_id: Option<Uuid>,
    #[serde(default)]
    pub supervisor_name: String,
    #[serde(default)]
    pub contractor: String,
    #[serde(default)]
    pub safety_notes: String,
    #[serde(default)]
    pub materials_estimate: String,
    #[serde(default)]
    pub target_date: Option<NaiveDate>,
    #[serde(default)]
    pub warranty_until: Option<NaiveDate>,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub completed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub completed_by: Option<Uuid>,
    #[serde(default)]
    pub closed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub cancel_reason: String,
    #[serde(default)]
    pub cancel_approved_by: Option<Uuid>,
    #[serde(default)]
    pub reopen_count: i32,
    /// SM-F05: deviations and results written at completion.
    #[serde(default)]
    pub completion_results: String,
    #[serde(default)]
    pub version: i32,
}

/// One person's actual contribution (SM-F05): who did what, when.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkLog {
    pub id: Uuid,
    pub work_order_id: Uuid,
    pub worker_id: Uuid,
    pub task: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaterialUse {
    pub id: Uuid,
    pub work_order_id: Uuid,
    pub item: String,
    pub quantity: f64,
    pub unit: String,
    #[serde(default)]
    pub batch: String,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub recorded_at: DateTime<Utc>,
}

/// SM-F06: an independent verifier's result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Verification {
    pub id: Uuid,
    pub work_order_id: Uuid,
    pub verifier_worker_id: Uuid,
    #[serde(default)]
    pub criteria: String,
    #[serde(default)]
    pub tests: String,
    pub passed: bool,
    #[serde(default)]
    pub remaining_defects: String,
    #[serde(default)]
    pub follow_up: String,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkEvent {
    pub id: Uuid,
    pub work_order_id: Uuid,
    pub kind: String,
    #[serde(default)]
    pub detail: serde_json::Value,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub actor: Option<Uuid>,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkOrderRow {
    #[serde(flatten)]
    pub order: WorkOrder,
    pub area_label: String,
    pub issue_ids: Vec<Uuid>,
    pub assignees: Vec<Uuid>,
    pub contributors: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkOrderFull {
    pub row: WorkOrderRow,
    pub concerns: Vec<Concern>,
    pub logs: Vec<WorkLog>,
    pub materials: Vec<MaterialUse>,
    pub verifications: Vec<Verification>,
    pub events: Vec<WorkEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct NewWorkOrder {
    pub issue_ids: Vec<Uuid>,
    pub title: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub lead_worker_id: Option<Uuid>,
    #[serde(default)]
    pub assignees: Vec<Uuid>,
    #[serde(default)]
    pub supervisor_name: String,
    #[serde(default)]
    pub contractor: String,
    #[serde(default)]
    pub safety_notes: String,
    #[serde(default)]
    pub materials_estimate: String,
    #[serde(default)]
    pub target_date: Option<NaiveDate>,
    #[serde(default)]
    pub work_item_id: Option<Uuid>,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
}

/// A concern's status from its work orders: in progress while any is worked,
/// waiting while one waits, awaiting verification once all are done, closed
/// once all are verified. With no live work order (none yet, or all
/// cancelled), it goes back to Assigned when it has a triaged owner, else Open.
/// An order still awaiting assessment has no lead, so it doesn't count as assigned.
pub fn concern_status_from(orders: &[WorkStatus], current: ConcernStatus, has_owner: bool) -> ConcernStatus {
    if !current.is_active() {
        return current;
    }
    let unassigned = if has_owner { ConcernStatus::Assigned } else { ConcernStatus::Open };
    let live: Vec<WorkStatus> = orders.iter().copied().filter(|s| *s != WorkStatus::Cancelled).collect();
    if live.is_empty() {
        return unassigned;
    }
    if live.iter().all(|s| *s == WorkStatus::Closed) {
        return ConcernStatus::Closed;
    }
    if live.iter().all(|s| matches!(s, WorkStatus::Closed | WorkStatus::AwaitingVerification)) {
        return ConcernStatus::AwaitingVerification;
    }
    if live.iter().any(|s| matches!(s, WorkStatus::InProgress | WorkStatus::FailedVerification)) {
        return ConcernStatus::InProgress;
    }
    if live.iter().any(|s| matches!(s, WorkStatus::AwaitingMaterials | WorkStatus::AwaitingApproval | WorkStatus::AwaitingContractor)) {
        return ConcernStatus::AwaitingMaterials;
    }
    if live.iter().any(|s| *s == WorkStatus::Mitigated) {
        return ConcernStatus::Mitigated;
    }
    if live.iter().any(|s| *s == WorkStatus::Assigned) {
        return ConcernStatus::Assigned;
    }
    unassigned
}

// ------------------------------------------------------------------ preventive maintenance & assets (Phase 4)

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AssetKind {
    Pool,
    Elevator,
    Ups,
    Genset,
    WaterPurification,
    Other,
}

impl AssetKind {
    pub const ALL: [AssetKind; 6] = [AssetKind::Pool, AssetKind::Elevator, AssetKind::Ups, AssetKind::Genset, AssetKind::WaterPurification, AssetKind::Other];
    pub fn label(self) -> &'static str {
        match self {
            AssetKind::Pool => "Swimming pool",
            AssetKind::Elevator => "Elevator",
            AssetKind::Ups => "UPS",
            AssetKind::Genset => "Generator set",
            AssetKind::WaterPurification => "Water purification",
            AssetKind::Other => "Other",
        }
    }
    /// The paper log for this kind (SM-F08 pool, SM-F09 elevator, SM-F10 utility).
    pub fn form_code(self) -> &'static str {
        match self {
            AssetKind::Pool => "SM-F08",
            AssetKind::Elevator => "SM-F09",
            _ => "SM-F10",
        }
    }
    /// Suggested reading names for a new limits version; the approved
    /// values themselves always come from a qualified operator.
    pub fn suggested_parameters(self, indoor: bool) -> Vec<(&'static str, &'static str)> {
        match self {
            AssetKind::Pool => {
                let mut v = vec![("pH", ""), ("Free chlorine", "mg/L"), ("Water temperature", "\u{b0}C"), ("Filter pressure", "kPa")];
                if indoor {
                    v.push(("Air humidity", "%"));
                } else {
                    v.push(("Stabilizer (CYA)", "mg/L"));
                }
                v
            }
            AssetKind::Ups => vec![("Room temperature", "\u{b0}C"), ("Load", "%")],
            AssetKind::Genset => vec![("Fuel level", "%"), ("Battery voltage", "V")],
            AssetKind::WaterPurification => vec![("Inlet pressure", "kPa"), ("Outlet pressure", "kPa"), ("TDS", "ppm")],
            AssetKind::Elevator | AssetKind::Other => vec![],
        }
    }
    /// Observation checks for the log (recorded as written: OK, Not OK or N/A).
    /// Visual only: general monitors don't open panels, enter shafts or rescue passengers.
    pub fn suggested_checks(self, indoor: bool) -> Vec<&'static str> {
        match self {
            AssetKind::Pool => {
                let mut v = vec!["Water clarity", "Water level", "Circulation running", "Safety equipment in place"];
                if indoor {
                    v.extend(["Ventilation", "Condensation"]);
                } else {
                    v.extend(["Rainfall since last check", "Debris"]);
                }
                v
            }
            AssetKind::Elevator => vec!["Car interior and lighting", "Doors open and close smoothly", "Alarm and intercom work", "Abnormal noise or movement"],
            AssetKind::Ups => vec!["Alarms", "Battery condition (visual)"],
            AssetKind::Genset => vec!["Alarms", "Leaks", "Coolant level (visual)"],
            AssetKind::WaterPurification => vec!["Alarms", "Leaks", "Filter condition (visual)"],
            AssetKind::Other => vec![],
        }
    }
}

/// The maintenance side of a piece of equipment from the shared registry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssetProfile {
    pub asset_id: Uuid,
    pub kind: AssetKind,
    /// Pools only: indoor and outdoor pools are separate assets with separate records.
    #[serde(default)]
    pub indoor: bool,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub serial_no: String,
    #[serde(default)]
    pub contractor: String,
    #[serde(default)]
    pub certificate_no: String,
    #[serde(default)]
    pub certificate_expiry: Option<NaiveDate>,
    #[serde(default)]
    pub next_service_due: Option<NaiveDate>,
    #[serde(default)]
    pub out_of_service: bool,
    #[serde(default)]
    pub out_of_service_reason: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub version: i32,
}

/// One approved limit. A new approval is a new version (going forward); a
/// blank min or max means no limit on that side.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadingLimit {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub parameter: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    pub version: i32,
    /// The qualified operator who approved these limits.
    pub approved_by_name: String,
    pub approved_at: DateTime<Utc>,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Reading {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub taken_at: DateTime<Utc>,
    pub operator_name: String,
    #[serde(default)]
    pub operator_worker_id: Option<Uuid>,
    /// The paper log serial (SM-F08/09/10), when there is one.
    #[serde(default)]
    pub form_serial: String,
    /// Parameter → measured value.
    pub values: serde_json::Value,
    /// Visual observations (clarity, circulation, abnormal signs…).
    #[serde(default)]
    pub observations: String,
    #[serde(default)]
    pub chemical_additions: String,
    #[serde(default)]
    pub retest_of: Option<Uuid>,
    /// Parameters outside the approved limits in force when it was taken.
    #[serde(default)]
    pub out_of_limit: Vec<String>,
    #[serde(default)]
    pub limits_version: i32,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ServiceKind {
    Service,
    Inspection,
    Breakdown,
    ReturnToService,
    Certificate,
}

impl ServiceKind {
    pub const ALL: [ServiceKind; 5] = [ServiceKind::Service, ServiceKind::Inspection, ServiceKind::Breakdown, ServiceKind::ReturnToService, ServiceKind::Certificate];
    pub fn label(self) -> &'static str {
        match self {
            ServiceKind::Service => "Service",
            ServiceKind::Inspection => "Inspection",
            ServiceKind::Breakdown => "Breakdown / out of service",
            ServiceKind::ReturnToService => "Return to service",
            ServiceKind::Certificate => "Certificate",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServiceRecord {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub kind: ServiceKind,
    pub on_date: NaiveDate,
    #[serde(default)]
    pub provider: String,
    pub description: String,
    #[serde(default)]
    pub certificate_no: String,
    #[serde(default)]
    pub certificate_expiry: Option<NaiveDate>,
    #[serde(default)]
    pub next_service_due: Option<NaiveDate>,
    /// Who authorized a return to service (required for that kind).
    #[serde(default)]
    pub authorized_by_name: String,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
    #[serde(default = "now")]
    pub recorded_at: DateTime<Utc>,
}

/// A recurring preventive task for a place or a piece of equipment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PmPlan {
    pub id: Uuid,
    pub title: String,
    pub area_id: Uuid,
    #[serde(default)]
    pub asset_id: Option<Uuid>,
    pub every_days: i32,
    /// Days after the due date before it counts as missed.
    pub window_days: i32,
    #[serde(default)]
    pub qualified_role: String,
    #[serde(default)]
    pub instructions: String,
    /// Disruptive work (noise, utility cuts) avoids Quiet Days.
    #[serde(default)]
    pub disruptive: bool,
    pub starts_on: NaiveDate,
    #[serde(default)]
    pub ended_on: Option<NaiveDate>,
    #[serde(default)]
    pub approved_by: Option<Uuid>,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
}

impl PmPlan {
    pub fn due_dates(&self, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
        let end = self.ended_on.map_or(to, |e| e.min(to));
        let step = self.every_days.max(1) as i64;
        let mut out = vec![];
        let mut d = self.starts_on;
        while d <= end {
            if d >= from {
                out.push(d);
            }
            d += Duration::days(step);
        }
        out
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum PmStatus {
    Due,
    Done,
    Missed,
    Deferred,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PmOccurrence {
    pub id: Uuid,
    pub plan_id: Uuid,
    pub occurrence_key: String,
    pub due_on: NaiveDate,
    pub window_end: NaiveDate,
    pub status: PmStatus,
    /// The day is a Quiet Day and the work is disruptive: needs a new date.
    #[serde(default)]
    pub quiet_day_conflict: bool,
    #[serde(default)]
    pub done_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub done_by_worker_id: Option<Uuid>,
    #[serde(default)]
    pub notes: String,
    /// SM-F11: tasks done, exceptions found and who verified the work.
    #[serde(default)]
    pub tasks: String,
    #[serde(default)]
    pub exceptions: String,
    #[serde(default)]
    pub verified_by_name: String,
    #[serde(default)]
    pub recorded_by: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssetCard {
    pub asset: Asset,
    pub area_label: String,
    pub profile: Option<AssetProfile>,
    pub limits: Vec<ReadingLimit>,
    pub readings: Vec<Reading>,
    pub services: Vec<ServiceRecord>,
}

/// Parameters outside their approved limits (missing values are not flagged).
pub fn out_of_limits(values: &serde_json::Value, limits: &[ReadingLimit]) -> Vec<String> {
    limits
        .iter()
        .filter(|l| {
            values.get(&l.parameter).and_then(|v| v.as_f64()).is_some_and(|v| l.min.is_some_and(|m| v < m) || l.max.is_some_and(|m| v > m))
        })
        .map(|l| l.parameter.clone())
        .collect()
}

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

    #[test]
    fn checklist_lines_follow_the_paper_rules() {
        let mut a = AnswerInput { item_key: "paint".into(), result: Some(Answer::NotInspected), ..Default::default() };
        assert!(check_answer(&a).is_err(), "not inspected needs a reason");
        a.reason = "Locked room".into();
        assert!(check_answer(&a).is_ok());
        a.result = Some(Answer::Defect);
        assert!(check_answer(&a).is_err(), "a defect needs the observation");
        a.observation = "Peeling paint by the door".into();
        assert!(check_answer(&a).is_ok());
        a.result = None;
        assert!(check_answer(&a).is_ok(), "blank is allowed but stays blank, never OK");
        assert!(Priority::P1 < Priority::P3);
        assert!(!ConcernStatus::Closed.is_active() && ConcernStatus::Mitigated.is_active());
    }

    #[test]
    fn work_moves_and_concern_status_follow_the_lifecycle() {
        use WorkStatus::*;
        assert!(AwaitingAssessment.can_move(Assigned));
        assert!(Assigned.can_move(InProgress) && InProgress.can_move(AwaitingMaterials) && AwaitingMaterials.can_move(InProgress));
        assert!(FailedVerification.can_move(InProgress), "failed work goes back to work");
        assert!(!InProgress.can_move(Closed), "closing only through verification");
        assert!(!InProgress.can_move(AwaitingVerification), "completion has its own guard");
        assert!(!Closed.can_move(InProgress), "reopening has its own guard");
        assert!(!AwaitingAssessment.can_move(InProgress));
        let c = ConcernStatus::InProgress;
        assert_eq!(concern_status_from(&[], ConcernStatus::Open, false), ConcernStatus::Open);
        assert_eq!(concern_status_from(&[InProgress, Assigned], c, true), ConcernStatus::InProgress);
        assert_eq!(concern_status_from(&[AwaitingMaterials, InProgress], c, true), ConcernStatus::InProgress, "work going on wins over waiting");
        assert_eq!(concern_status_from(&[AwaitingContractor, Assigned], c, true), ConcernStatus::AwaitingMaterials);
        assert_eq!(concern_status_from(&[AwaitingVerification, Closed], c, true), ConcernStatus::AwaitingVerification);
        assert_eq!(concern_status_from(&[Closed, Cancelled], c, true), ConcernStatus::Closed, "cancelled orders don't hold a concern open");
        assert_eq!(concern_status_from(&[Cancelled], c, true), ConcernStatus::Assigned, "all work cancelled: back to its owner");
        assert_eq!(concern_status_from(&[Cancelled], c, false), ConcernStatus::Open, "and to Open when nobody owns it");
        assert_eq!(concern_status_from(&[AwaitingAssessment], ConcernStatus::Open, false), ConcernStatus::Open, "no lead yet is not assigned");
        assert_eq!(concern_status_from(&[Mitigated], c, true), ConcernStatus::Mitigated);
        assert_eq!(concern_status_from(&[InProgress], ConcernStatus::Closed, true), ConcernStatus::Closed, "a closed concern stays closed");
    }

    #[test]
    fn limits_and_pm_dates() {
        let lim = |p: &str, min: Option<f64>, max: Option<f64>| ReadingLimit {
            id: Uuid::nil(),
            asset_id: Uuid::nil(),
            parameter: p.into(),
            unit: String::new(),
            min,
            max,
            version: 1,
            approved_by_name: "Operator".into(),
            approved_at: Utc::now(),
            recorded_by: None,
        };
        let limits = vec![lim("pH", Some(7.2), Some(7.8)), lim("Free chlorine", Some(1.0), None)];
        let v = serde_json::json!({ "pH": 8.1, "Free chlorine": 2.0, "Water temperature": 40 });
        assert_eq!(out_of_limits(&v, &limits), vec!["pH".to_string()], "no limit approved for temperature: never flagged");
        assert!(out_of_limits(&serde_json::json!({ "pH": 7.4 }), &limits).is_empty(), "a missing value is not flagged");
        let plan: PmPlan = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "title": "Backwash", "area_id": Uuid::nil(), "every_days": 7, "window_days": 2, "starts_on": "2026-12-01"
        }))
        .unwrap();
        let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        assert_eq!(plan.due_dates(d(12, 5), d(12, 22)), vec![d(12, 8), d(12, 15), d(12, 22)], "every 7 days from the start");
        assert!(!AssetKind::Pool.suggested_parameters(true).iter().any(|(p, _)| p.contains("Stabilizer")), "indoor pools: no stabilizer");
        assert_eq!(AssetKind::Elevator.form_code(), "SM-F09");
    }
}
