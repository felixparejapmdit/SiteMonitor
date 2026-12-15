//! The sample Infractions records that Settings → "Load sample data" brings in with the sample estate and workforce:
//! categories, action types, repeat thresholds and seven cases at every stage, filed against the sample workers
//! (`workforce_sample`). Written through the normal IDM services, so references, sealed text and the audit trail are
//! the same as for a case recorded by hand. The `idm_` tables are estate tables: Load sample data has just emptied them.

use chrono::Duration;
use std::collections::HashMap;

use sea_orm::ConnectionTrait;
use shared::access::INFRACTIONS;
use shared::infractions::*;
use shared::{AccessOverrides, User, UserRole};
use uuid::Uuid;

use super::infractions as svc;
use super::infractions_evidence as ev;
use crate::error::AppResult;
use crate::state::CurrentUser;

/// (name, description, default severity)
const CATEGORIES: &[(&str, &str, Severity)] = &[
    ("Tardiness", "Late arrival or leaving the site early without permission.", Severity::Light),
    ("No personal protective equipment", "Working without a hard hat, vest, boots or harness where required.", Severity::Grave),
    ("Insubordination", "Refusing a reasonable instruction from a supervisor.", Severity::LessGrave),
    ("Damage to company property", "Careless or deliberate damage to tools, equipment or materials.", Severity::Grave),
    ("Theft", "Taking company or co-worker property.", Severity::VeryGrave),
];

const ACTION_TYPES: &[(&str, &str)] = &[
    ("Verbal warning", "Recorded conversation with the worker."),
    ("Written warning", "Signed written notice kept on file."),
    ("Suspension", "Unpaid suspension for a set number of days."),
    ("Termination", "End of employment after due process."),
];

/// One sample case: where it ends up, and who is on it (sample A#s from `workforce_sample`).
struct Sample {
    days_ago: i64,
    category: usize,
    location: &'static str,
    reporter: &'static str,
    description: &'static str,
    respondent: &'static str,
    witness: Option<&'static str>,
    /// (title, typed text; empty for none)
    statement: Option<(&'static str, &'static str)>,
    end: End,
}

enum End {
    Reported,
    Investigation,
    /// Finding confirmed, case left at Findings.
    Findings,
    /// Finding confirmed and this action type proposed, waiting for someone else's approval.
    ActionApproval(usize),
    Closed,
    Dismissed(&'static str),
}

const CASES: &[Sample] = &[
    Sample { days_ago: 4, category: 0, location: "Hall site gate", reporter: "Gate guard", description: "Arrived at 8:45 for a 7:30 start without notice.", respondent: "104", witness: Some("103"), statement: None, end: End::Reported },
    Sample {
        days_ago: 8,
        category: 1,
        location: "Garden gazebo roof",
        reporter: "Safety officer",
        description: "Seen working on the gazebo roof without a harness.",
        respondent: "107",
        witness: Some("105"),
        statement: Some(("Statement of the respondent", "I took the harness off for a few minutes to reach the conduit. I know I should not have.")),
        end: End::Investigation,
    },
    Sample { days_ago: 16, category: 2, location: "Contractor workshop", reporter: "Foreman", description: "Refused to move materials to the staging area when asked twice.", respondent: "112", witness: None, statement: Some(("Foreman's report", "")), end: End::Findings },
    Sample { days_ago: 23, category: 3, location: "Retaining wall terrace", reporter: "Site engineer", description: "Concrete vibrator left running in water and burned out.", respondent: "109", witness: Some("108"), statement: None, end: End::ActionApproval(1) },
    Sample { days_ago: 60, category: 0, location: "Main gate", reporter: "Timekeeper", description: "Arrived 50 minutes late.", respondent: "104", witness: None, statement: None, end: End::Closed },
    Sample { days_ago: 25, category: 0, location: "Main gate", reporter: "Timekeeper", description: "Left the site at 2 pm without permission.", respondent: "104", witness: None, statement: None, end: End::Closed },
    Sample { days_ago: 33, category: 4, location: "Tool room", reporter: "Storekeeper", description: "Grinder reported missing after the shift.", respondent: "116", witness: None, statement: None, end: End::Dismissed("The grinder was found in the gazebo site box; no theft.") },
];

/// Loads the sample, credited to `admin` (the person who pressed Load sample data). Their saved access is not changed:
/// the IDM grants exist only for these writes, because every IDM right is off by default, even for an office admin.
pub async fn load(db: &impl ConnectionTrait, admin: &User) -> AppResult<()> {
    let mut u = admin.clone();
    u.permissions = AccessOverrides { granted: INFRACTIONS.to_vec(), revoked: vec![] }.effective(UserRole::OfficeAdmin);
    let me = CurrentUser(u);
    // A-numbers are sealed in the profile (the plain column is blank), so read the people the normal way.
    let by_a: HashMap<String, Uuid> = super::workforce::list_people(db).await?.iter().map(|p| p.worker()).filter(|w| !w.archived).map(|w| (w.a_number, w.id)).collect();
    let worker = |a: &str| by_a.get(a).copied();

    let mut cats = vec![];
    for (name, description, default_severity) in CATEGORIES {
        cats.push(svc::save_category(db, &me, None, &CategoryInput { name: (*name).into(), description: (*description).into(), default_severity: *default_severity, active: true }).await?.id);
    }
    let mut kinds = vec![];
    for (name, description) in ACTION_TYPES {
        kinds.push(svc::save_action_type(db, &me, None, &ActionTypeInput { name: (*name).into(), description: (*description).into(), active: true }).await?.id);
    }
    for (label, window_days, min_cases) in [("2 confirmed cases in 90 days", 90, 2), ("3 confirmed cases in a year", 365, 3)] {
        svc::save_threshold(db, &me, None, &ThresholdInput { label: label.into(), window_days, min_cases, active: true }).await?;
    }

    for s in CASES {
        // A worker missing from the sample leaves that case out rather than failing the whole load.
        let Some(respondent) = worker(s.respondent) else { continue };
        let day = svc::today() - Duration::days(s.days_ago);
        let input = CaseInput {
            incident_date: day,
            reported_date: day,
            location: s.location.into(),
            category_id: cats[s.category],
            severity: CATEGORIES[s.category].2,
            reporter: s.reporter.into(),
            description: s.description.into(),
            remarks: String::new(),
        };
        let case = svc::create_case(db, &me, &input).await?.id;
        svc::tag_person(db, &me, case, &TagInput { worker_id: respondent, role: PersonRole::Respondent }).await?;
        if let Some(a) = s.witness {
            if let Some(w) = worker(a) {
                svc::tag_person(db, &me, case, &TagInput { worker_id: w, role: PersonRole::Witness }).await?;
            }
        }
        if let Some((title, text)) = s.statement {
            let row = ev::create_statement(db, &me, case, &StatementInput { case_person_id: None, title: title.into(), statement_date: day + Duration::days(1) }).await?;
            if !text.is_empty() {
                ev::save_revision(db, &me, row.id, &RevisionInput { text: text.into(), note: "Typed from the handwritten original".into(), base_revision: 0 }).await?;
            }
        }
        match s.end {
            End::Reported => {}
            End::Investigation => move_to(db, &me, case, CaseStatus::Investigation, "").await?,
            End::Dismissed(reason) => move_to(db, &me, case, CaseStatus::Dismissed, reason).await?,
            End::Findings | End::ActionApproval(_) | End::Closed => {
                move_to(db, &me, case, CaseStatus::Investigation, "").await?;
                move_to(db, &me, case, CaseStatus::Findings, "").await?;
                let detail = svc::get_case(db, &me, case).await?;
                let Some(p) = detail.people.iter().find(|p| p.role == PersonRole::Respondent) else { continue };
                let expected = p.finding.as_ref().map(|f| f.status);
                svc::decide_finding(db, &me, p.id, &FindingInput { status: FindingStatus::Confirmed, reason: "Confirmed by the records and the witnesses.".into(), expected }).await?;
                if let End::ActionApproval(kind) = s.end {
                    let action = ActionInput { action_type_id: kinds[kind], reason: "First offence of this kind.".into(), effective_from: Some(svc::today() + Duration::days(2)), effective_to: None };
                    svc::propose_action(db, &me, p.id, &action).await?;
                    move_to(db, &me, case, CaseStatus::ActionApproval, "").await?;
                } else if let End::Closed = s.end {
                    move_to(db, &me, case, CaseStatus::Closed, "").await?;
                }
            }
        }
    }
    Ok(())
}

async fn move_to(db: &impl ConnectionTrait, me: &CurrentUser, case: Uuid, to: CaseStatus, reason: &str) -> AppResult<()> {
    let version = svc::get_case(db, me, case).await?.version;
    svc::transition(db, me, case, &TransitionInput { to, reason: reason.into(), version }).await?;
    Ok(())
}

