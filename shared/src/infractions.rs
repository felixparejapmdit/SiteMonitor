//! Infraction & disciplinary management (IDM, Phase 22): the contract between the server and the web app.
//!
//! - **No AI or OCR anywhere:** statements are typed or pasted by a person, next to the original, and verified by another.
//! - **The case status is separate from each person's finding and actions:** one person's outcome never changes another's.
//! - **Repeat counts use confirmed findings only,** and never trigger a penalty by themselves.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The marker a transcriber types where the original can't be read.
pub const UNREADABLE: &str = "[unreadable]";
/// The repeat-infraction windows, in local calendar days including today.
pub const WINDOWS: [i64; 4] = [30, 90, 180, 365];
/// The largest original (PDF or picture) accepted.
pub const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_REASON: usize = 2_000;
pub const MAX_DESCRIPTION: usize = 20_000;
pub const MAX_TRANSCRIPTION: usize = 200_000;
pub const PAGE_SIZE: u64 = 50;
/// What an original may be. Checked against the file's first bytes, never trusted from the name or the browser.
pub const ALLOWED_MIME: [&str; 4] = ["application/pdf", "image/jpeg", "image/png", "image/webp"];

macro_rules! labelled {
    ($name:ident { $($v:ident => $l:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name { $($v),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            pub fn label(self) -> &'static str { match self { $($name::$v => $l),+ } }
            /// The stored text (the variant's name).
            pub fn as_str(self) -> &'static str { match self { $($name::$v => stringify!($v)),+ } }
            pub fn parse(s: &str) -> Option<Self> { Self::ALL.iter().copied().find(|v| v.as_str() == s) }
        }
    };
}

// The office's own scale, least to most serious.
labelled!(Severity { Light => "Light", LessGrave => "Less grave", Grave => "Grave", VeryGrave => "Very grave" });
labelled!(CaseStatus {
    Reported => "Reported",
    Investigation => "Investigation & statements",
    Findings => "Findings",
    ActionApproval => "Action approval",
    Implementation => "Implementation",
    Closed => "Closed",
    Dismissed => "Dismissed",
});
labelled!(PersonRole { Respondent => "Respondent", Witness => "Witness", Reporter => "Reporter", Other => "Other" });
labelled!(FindingStatus { Pending => "Pending", Confirmed => "Confirmed", Cleared => "Cleared", Dismissed => "Dismissed", Overturned => "Overturned" });
labelled!(ActionStatus {
    Proposed => "Proposed",
    Approved => "Approved",
    Rejected => "Rejected",
    Implemented => "Implemented",
    Completed => "Completed",
    Cancelled => "Cancelled",
});
labelled!(TranscriptionStatus { Draft => "Draft", Verified => "Verified" });

impl CaseStatus {
    /// Where a case may go next. Dismissing and reopening need `DecideFindings`; every other move `RecordInfractions`.
    pub fn next(self) -> &'static [CaseStatus] {
        use CaseStatus::*;
        match self {
            Reported => &[Investigation, Dismissed],
            Investigation => &[Findings, Dismissed],
            Findings => &[ActionApproval, Closed, Investigation, Dismissed],
            ActionApproval => &[Implementation, Findings],
            Implementation => &[Closed],
            Closed | Dismissed => &[Investigation],
        }
    }

    /// Dismissing, reopening and stepping back need a written reason.
    pub fn needs_reason(self, to: CaseStatus) -> bool {
        use CaseStatus::*;
        to == Dismissed || matches!(self, Closed | Dismissed) || matches!((self, to), (Findings, Investigation) | (ActionApproval, Findings))
    }

    /// Dismissing or reopening is a decision, not a step.
    pub fn is_decision(self, to: CaseStatus) -> bool {
        to == CaseStatus::Dismissed || matches!(self, CaseStatus::Closed | CaseStatus::Dismissed)
    }

    pub fn is_open(self) -> bool {
        !matches!(self, CaseStatus::Closed | CaseStatus::Dismissed)
    }
}

/// One person's outcomes as `transition_blocker` reads them: role, current finding, action statuses.
pub type Outcome = (PersonRole, Option<FindingStatus>, Vec<ActionStatus>);

/// What a move needs from the people on the case, besides being in `next()`. `None` when nothing blocks it.
pub fn transition_blocker(to: CaseStatus, people: &[Outcome]) -> Option<&'static str> {
    let respondents = || people.iter().filter(|(r, _, _)| *r == PersonRole::Respondent);
    let pending = respondents().any(|(_, f, _)| matches!(f, None | Some(FindingStatus::Pending)));
    let actions = || people.iter().flat_map(|(_, _, a)| a.iter().copied());
    match to {
        CaseStatus::Findings if respondents().count() == 0 => Some("Tag at least one respondent before findings."),
        CaseStatus::ActionApproval if pending => Some("Every respondent needs a finding first."),
        CaseStatus::ActionApproval if actions().all(|a| a != ActionStatus::Proposed) => Some("Propose a disciplinary action first."),
        CaseStatus::Implementation if actions().any(|a| a == ActionStatus::Proposed) => Some("Approve or reject every proposed action first."),
        CaseStatus::Closed if pending => Some("Every respondent needs a finding first."),
        CaseStatus::Closed if actions().any(|a| matches!(a, ActionStatus::Proposed | ActionStatus::Approved | ActionStatus::Implemented)) => {
            Some("Complete, reject or cancel every action first.")
        }
        _ => None,
    }
}

impl FindingStatus {
    /// Whether a finding may change from `self` to `to`, and if so whether it needs a reason
    /// (any change to a decided finding does). Only a confirmed finding can be overturned.
    pub fn change(self, to: FindingStatus) -> Result<bool, &'static str> {
        if self == to {
            return Err("The finding is already that.");
        }
        if to == FindingStatus::Overturned && self != FindingStatus::Confirmed {
            return Err("Only a confirmed finding can be overturned.");
        }
        if to == FindingStatus::Pending && self == FindingStatus::Overturned {
            return Err("An overturned finding can only be confirmed again.");
        }
        Ok(self != FindingStatus::Pending)
    }
}

impl ActionStatus {
    pub fn next(self) -> &'static [ActionStatus] {
        use ActionStatus::*;
        match self {
            Proposed => &[Approved, Rejected, Cancelled],
            Approved => &[Implemented, Cancelled],
            Implemented => &[Completed, Cancelled],
            Rejected | Completed | Cancelled => &[],
        }
    }

    /// Approving and rejecting need `ApproveDiscipline` and another person than the proposer.
    pub fn is_decision(to: ActionStatus) -> bool {
        matches!(to, ActionStatus::Approved | ActionStatus::Rejected)
    }

    pub fn needs_reason(to: ActionStatus) -> bool {
        matches!(to, ActionStatus::Rejected | ActionStatus::Cancelled)
    }
}

/// One person's part in one case, as the repeat count sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CountedFinding {
    pub case_id: Uuid,
    pub incident_date: NaiveDate,
    pub role: PersonRole,
    pub finding: Option<FindingStatus>,
    pub case_status: CaseStatus,
}

/// The first day of a window of `days` local calendar days ending today (both included).
pub fn window_start(today: NaiveDate, days: i64) -> NaiveDate {
    today - Duration::days(days - 1)
}

/// Counted only as a respondent with a confirmed finding, in a case that isn't dismissed, with an incident inside the window.
pub fn counts_toward(f: &CountedFinding, today: NaiveDate, days: i64) -> bool {
    f.role == PersonRole::Respondent
        && f.finding == Some(FindingStatus::Confirmed)
        && f.case_status != CaseStatus::Dismissed
        && f.incident_date >= window_start(today, days)
        && f.incident_date <= today
}

/// Distinct confirmed cases in the window.
pub fn repeat_count(findings: &[CountedFinding], today: NaiveDate, days: i64) -> usize {
    let mut ids: Vec<Uuid> = findings.iter().filter(|f| counts_toward(f, today, days)).map(|f| f.case_id).collect();
    ids.sort();
    ids.dedup();
    ids.len()
}

/// How many `[unreadable]` markers a transcription holds.
pub fn unreadable_marks(text: &str) -> usize {
    text.matches(UNREADABLE).count()
}

/// The kind of an original from its first bytes. `None`: refused.
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [b'%', b'P', b'D', b'F', b'-', ..] => Some("application/pdf"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some("image/png"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

// ---- Catalogs and thresholds ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Category {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub default_severity: Severity,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CategoryInput {
    pub name: String,
    pub description: String,
    pub default_severity: Severity,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActionType {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActionTypeInput {
    pub name: String,
    pub description: String,
    pub active: bool,
}

/// "`min_cases` or more confirmed cases in `window_days`": an alert to review, never a penalty.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Threshold {
    pub id: Uuid,
    pub label: String,
    pub window_days: i64,
    pub min_cases: i64,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThresholdInput {
    pub label: String,
    pub window_days: i64,
    pub min_cases: i64,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Catalogs {
    pub categories: Vec<Category>,
    pub action_types: Vec<ActionType>,
    pub thresholds: Vec<Threshold>,
}

// ---- Cases ----

/// The list's filters, sent as query parameters (`/api/infractions/cases?…`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CaseQuery {
    /// Matches the reference, the location, or a tagged person's name or A-number.
    pub q: Option<String>,
    pub status: Option<CaseStatus>,
    pub category_id: Option<Uuid>,
    pub severity: Option<Severity>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub worker_id: Option<Uuid>,
    /// Archived cases only when true; the others otherwise.
    pub archived: Option<bool>,
    /// From 1.
    pub page: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaseRow {
    pub id: Uuid,
    pub reference: String,
    pub incident_date: NaiveDate,
    pub reported_date: NaiveDate,
    pub location: String,
    pub category: String,
    pub severity: Severity,
    pub status: CaseStatus,
    pub respondents: Vec<String>,
    pub people_count: i64,
    pub archived: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CasePage {
    pub rows: Vec<CaseRow>,
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaseInput {
    pub incident_date: NaiveDate,
    pub reported_date: NaiveDate,
    pub location: String,
    pub category_id: Uuid,
    pub severity: Severity,
    /// Free text when the reporter isn't tagged as a person on the case.
    pub reporter: String,
    pub description: String,
    pub remarks: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaseUpdate {
    #[serde(flatten)]
    pub input: CaseInput,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransitionInput {
    pub to: CaseStatus,
    pub reason: String,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchiveInput {
    pub archived: bool,
    pub reason: String,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    pub status: FindingStatus,
    pub reason: String,
    pub decided_by: String,
    pub decided_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Action {
    pub id: Uuid,
    pub action_type_id: Uuid,
    pub action_type: String,
    pub status: ActionStatus,
    pub reason: String,
    pub effective_from: Option<NaiveDate>,
    pub effective_to: Option<NaiveDate>,
    pub proposed_by: String,
    pub proposed_by_id: Uuid,
    pub proposed_at: DateTime<Utc>,
    pub decided_by: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    /// The reason given at the latest step (rejection, cancellation), if any.
    pub step_reason: String,
    pub implemented_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub version: i32,
}

/// One tagged person. Findings and actions exist for respondents only; `finding_history` is oldest first.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CasePerson {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub a_number: String,
    pub name: String,
    pub role: PersonRole,
    pub finding: Option<Finding>,
    pub finding_history: Vec<Finding>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaseDetail {
    pub id: Uuid,
    pub reference: String,
    pub incident_date: NaiveDate,
    pub reported_date: NaiveDate,
    pub location: String,
    pub category_id: Uuid,
    pub category: String,
    pub category_active: bool,
    pub severity: Severity,
    pub reporter: String,
    pub description: String,
    pub remarks: String,
    pub status: CaseStatus,
    pub archived: bool,
    pub version: i32,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub people: Vec<CasePerson>,
    /// Empty without `ViewInfractionEvidence`.
    pub statements: Vec<StatementRow>,
}

impl CaseDetail {
    /// The shape `transition_blocker` reads.
    pub fn outcomes(&self) -> Vec<Outcome> {
        self.people.iter().map(|p| (p.role, p.finding.as_ref().map(|f| f.status), p.actions.iter().map(|a| a.status).collect())).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TagInput {
    pub worker_id: Uuid,
    pub role: PersonRole,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoleChange {
    pub role: PersonRole,
    pub reason: String,
}

/// `expected` is the finding the person saw; the server refuses the change if it has moved since.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FindingInput {
    pub status: FindingStatus,
    pub reason: String,
    pub expected: Option<FindingStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActionInput {
    pub action_type_id: Uuid,
    pub reason: String,
    pub effective_from: Option<NaiveDate>,
    pub effective_to: Option<NaiveDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActionStep {
    pub to: ActionStatus,
    pub reason: String,
    pub version: i32,
}

/// A worker found by the personnel search (`/api/infractions/people?q=`, at least two characters).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkerHit {
    pub id: Uuid,
    pub a_number: String,
    pub name: String,
    pub department: String,
}

// ---- Statements, originals and transcription ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachmentRow {
    pub id: Uuid,
    pub statement_id: Option<Uuid>,
    pub file_name: String,
    pub mime: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub uploaded_by: String,
    pub uploaded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatementRow {
    pub id: Uuid,
    pub case_id: Uuid,
    pub case_person_id: Option<Uuid>,
    pub person: String,
    pub title: String,
    pub statement_date: NaiveDate,
    pub attachments: Vec<AttachmentRow>,
    /// `None` until the first revision is saved.
    pub transcription: Option<TranscriptionStatus>,
    pub current_revision: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatementInput {
    pub case_person_id: Option<Uuid>,
    pub title: String,
    pub statement_date: NaiveDate,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Revision {
    pub revision: i32,
    pub text: String,
    pub note: String,
    pub edited_by: String,
    pub edited_by_id: Uuid,
    pub edited_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RevisionRow {
    pub revision: i32,
    pub note: String,
    pub edited_by: String,
    pub edited_at: DateTime<Utc>,
    pub length: i64,
}

/// A statement's transcription: the current text and every earlier revision (newest first).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transcription {
    pub statement: StatementRow,
    pub case_reference: String,
    pub status: Option<TranscriptionStatus>,
    pub current: Option<Revision>,
    pub revisions: Vec<RevisionRow>,
    pub verified_revision: Option<i32>,
    pub verified_by: Option<String>,
    pub verified_at: Option<DateTime<Utc>>,
    pub unreadable_marks: usize,
}

/// A new revision. `base_revision` is the one the person edited (0 for the first); a newer one on the server refuses the save.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RevisionInput {
    pub text: String,
    pub note: String,
    pub base_revision: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerifyInput {
    pub revision: i32,
}

// ---- History, repeat monitoring and the audit trail ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WindowCount {
    pub days: i64,
    pub confirmed_cases: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThresholdAlert {
    pub threshold_id: Uuid,
    pub label: String,
    pub window_days: i64,
    pub min_cases: i64,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActionBrief {
    pub action_type: String,
    pub status: ActionStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryRow {
    pub case_id: Uuid,
    pub reference: String,
    pub incident_date: NaiveDate,
    pub category: String,
    pub severity: Severity,
    pub case_status: CaseStatus,
    pub role: PersonRole,
    pub finding: Option<FindingStatus>,
    pub actions: Vec<ActionBrief>,
    /// Whether this case counts toward the 365-day repeat total today.
    pub counted: bool,
}

/// `counts` and `alerts` need `ViewRepeatInfractions`; they are empty without it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersonHistory {
    pub worker_id: Uuid,
    pub a_number: String,
    pub name: String,
    pub counts: Vec<WindowCount>,
    pub alerts: Vec<ThresholdAlert>,
    pub rows: Vec<HistoryRow>,
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepeatRow {
    pub worker_id: Uuid,
    pub a_number: String,
    pub name: String,
    pub counts: Vec<WindowCount>,
    pub alerts: Vec<ThresholdAlert>,
}

/// People with at least one confirmed case in `window_days`, most first.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepeatPage {
    pub window_days: i64,
    pub today: NaiveDate,
    pub rows: Vec<RepeatRow>,
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
}

/// The cases behind one person's count in one window: exactly `count` rows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepeatDrill {
    pub worker_id: Uuid,
    pub name: String,
    pub window_days: i64,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub count: i64,
    pub cases: Vec<HistoryRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditRow {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    pub actor: String,
    pub entity_type: String,
    pub action: String,
    pub summary: String,
    pub reason: String,
}

// ---- Print payloads (each needs `PrintInfractions` and is logged) ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CasePrint {
    pub case: CaseDetail,
    pub printed_by: String,
    pub printed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersonPrint {
    pub history: PersonHistory,
    pub printed_by: String,
    pub printed_at: DateTime<Utc>,
}

/// A statement's current transcription; `verified` false prints it as a draft.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatementPrint {
    pub transcription: Transcription,
    pub verified: bool,
    pub printed_by: String,
    pub printed_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn f(case: u128, date: &str, role: PersonRole, finding: Option<FindingStatus>, status: CaseStatus) -> CountedFinding {
        CountedFinding { case_id: Uuid::from_u128(case), incident_date: day(date), role, finding, case_status: status }
    }

    #[test]
    fn repeat_counts_use_confirmed_respondents_in_undismissed_cases_inside_the_window() {
        use CaseStatus::{Closed, Findings, Implementation};
        use FindingStatus::{Cleared, Confirmed, Overturned, Pending};
        use PersonRole::*;
        let today = day("2026-12-08");
        let rows = [
            f(1, "2026-12-08", Respondent, Some(Confirmed), Closed),
            f(2, "2026-11-09", Respondent, Some(Confirmed), Implementation), // the 30th day back: inside
            f(3, "2026-11-08", Respondent, Some(Confirmed), Closed),         // the 31st: outside 30, inside 90
            f(4, "2026-12-01", Respondent, Some(Pending), Findings),
            f(5, "2026-12-01", Respondent, Some(Cleared), Closed),
            f(6, "2026-12-01", Respondent, Some(Overturned), Closed),
            f(7, "2026-12-01", Witness, Some(Confirmed), Closed),
            f(8, "2026-12-01", Respondent, Some(Confirmed), CaseStatus::Dismissed),
            f(9, "2026-12-09", Respondent, Some(Confirmed), Closed), // tomorrow
            f(1, "2026-12-08", Respondent, Some(Confirmed), Closed), // the same case twice counts once
        ];
        assert_eq!(window_start(today, 30), day("2026-11-09"));
        assert_eq!(repeat_count(&rows, today, 30), 2);
        assert_eq!(repeat_count(&rows, today, 90), 3);
        assert_eq!(repeat_count(&rows, today, 365), 3);
    }

    #[test]
    fn case_moves_follow_the_lifecycle_and_their_preconditions() {
        use CaseStatus::*;
        assert!(Reported.next().contains(&Investigation) && !Reported.next().contains(&Closed));
        assert!(Closed.needs_reason(Investigation) && Closed.is_decision(Investigation));
        assert!(Investigation.needs_reason(Dismissed) && !Investigation.needs_reason(Findings));
        let pending = vec![(PersonRole::Respondent, Some(FindingStatus::Pending), vec![])];
        assert!(transition_blocker(Closed, &pending).is_some());
        assert!(transition_blocker(Findings, &[(PersonRole::Witness, None, vec![])]).is_some());
        let decided = vec![(PersonRole::Respondent, Some(FindingStatus::Confirmed), vec![ActionStatus::Approved])];
        assert!(transition_blocker(Implementation, &decided).is_none());
        assert!(transition_blocker(Closed, &decided).is_some(), "an approved action still open blocks closing");
    }

    #[test]
    fn finding_and_action_changes() {
        use FindingStatus::*;
        assert_eq!(Pending.change(Confirmed), Ok(false));
        assert_eq!(Confirmed.change(Overturned), Ok(true), "a decided finding needs a reason to change");
        assert!(Cleared.change(Overturned).is_err() && Confirmed.change(Confirmed).is_err());
        assert!(ActionStatus::Proposed.next().contains(&ActionStatus::Approved));
        assert!(ActionStatus::Completed.next().is_empty());
        assert!(ActionStatus::needs_reason(ActionStatus::Rejected) && ActionStatus::is_decision(ActionStatus::Approved));
    }

    #[test]
    fn originals_are_recognised_by_their_first_bytes_and_markers_counted() {
        assert_eq!(sniff_mime(b"%PDF-1.7\n"), Some("application/pdf"));
        assert_eq!(sniff_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_mime(b"<html><script>"), None);
        assert_eq!(sniff_mime(b"MZ\x90\0"), None);
        assert_eq!(unreadable_marks("I saw [unreadable] near the [unreadable] gate"), 2);
        assert!(Severity::parse("VeryGrave") == Some(Severity::VeryGrave) && Severity::VeryGrave.label() == "Very grave" && CaseStatus::parse("Nope").is_none());
    }
}
