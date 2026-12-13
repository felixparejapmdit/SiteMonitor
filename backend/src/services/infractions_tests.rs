//! Database tests for IDM (Phase 22). They skip without `SITEMONITOR_TEST_DATABASE_URL`, work in a transaction they roll back,
//! and take the estate lock because they empty the `idm_` tables first.

use chrono::{Duration, NaiveDate};
use sea_orm::{ConnectionTrait, DatabaseTransaction, TransactionTrait};
use serde_json::json;
use shared::access::{INFRACTIONS, INFRACTION_READ};
use shared::infractions::*;
use shared::{AccessOverrides, Permission, User, UserRole};
use uuid::Uuid;

use super::infractions as svc;
use super::infractions::{st, ReasonInput};
use super::infractions_evidence as ev;
use super::infractions_history as hist;
use crate::error::AppError;
use crate::state::CurrentUser;

const NOTICES: &str = "SELECT count(*) AS n FROM notifications WHERE recipient_id = $1";
const MARKS: &str = "SELECT count(*) AS n FROM idm_alert_marks";

struct Fx {
    txn: DatabaseTransaction,
    /// A real office admin holding every IDM grant.
    a: CurrentUser,
    /// A second one (approvals and verification need another person).
    b: CurrentUser,
    workers: Vec<Uuid>,
    cat: Uuid,
    kind: Uuid,
}

fn caller_as(id: Uuid, role: UserRole, granted: &[Permission]) -> CurrentUser {
    let mut u: User = serde_json::from_value(json!({ "id": id, "name": "Test", "role": role, "phone": "", "username": "", "assigned_area_ids": [] })).unwrap();
    u.permissions = AccessOverrides { granted: granted.to_vec(), revoked: vec![] }.effective(role);
    CurrentUser(u)
}

fn caller(id: Uuid, granted: &[Permission]) -> CurrentUser {
    caller_as(id, UserRole::OfficeAdmin, granted)
}

async fn real_user(txn: &DatabaseTransaction, name: &str) -> CurrentUser {
    let id = Uuid::new_v4();
    let overrides = serde_json::to_value(AccessOverrides { granted: INFRACTIONS.to_vec(), revoked: vec![] }).unwrap();
    txn.execute(st(
        "INSERT INTO users (id, name, role, phone, username, permission_overrides, is_active) VALUES ($1, $2, 'OfficeAdmin', '', $3, $4, true)",
        vec![id.into(), name.into(), format!("idm-test-{id}").into(), overrides.into()],
    ))
    .await
    .unwrap();
    caller(id, &INFRACTIONS)
}

async fn setup() -> Option<Fx> {
    let db = crate::testdb::connect().await?;
    let txn = db.begin().await.unwrap();
    crate::testdb::estate_lock(&txn).await;
    let tables: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("idm_")).collect();
    txn.execute_unprepared(&format!("TRUNCATE {}", tables.join(", "))).await.unwrap();
    let a = real_user(&txn, "Idm Test Admin A").await;
    let b = real_user(&txn, "Idm Test Admin B").await;
    let mut workers = vec![];
    for i in 0..6 {
        let id = Uuid::new_v4();
        super::workforce::save_person(&txn, id, &json!({ "name": format!("Idm Test Worker {i}"), "aNumber": format!("A9{i}00"), "department": "Test Dept" })).await.unwrap();
        workers.push(id);
    }
    let cat = svc::save_category(&txn, &a, None, &CategoryInput { name: "Tardiness".into(), description: "".into(), default_severity: Severity::Light, active: true }).await.unwrap().id;
    let kind = svc::save_action_type(&txn, &a, None, &ActionTypeInput { name: "Written warning".into(), description: "".into(), active: true }).await.unwrap().id;
    Some(Fx { txn, a, b, workers, cat, kind })
}

fn on(days_ago: i64) -> NaiveDate {
    svc::today() - Duration::days(days_ago)
}

fn input(cat: Uuid, days_ago: i64) -> CaseInput {
    CaseInput {
        incident_date: on(days_ago),
        reported_date: on(days_ago),
        location: "Gate 3".into(),
        category_id: cat,
        severity: Severity::Light,
        reporter: "Guard".into(),
        description: "Secret description xyz".into(),
        remarks: "".into(),
    }
}

fn why(s: &str) -> ReasonInput {
    ReasonInput { reason: s.into() }
}

impl Fx {
    async fn case(&self, days_ago: i64) -> CaseDetail {
        svc::create_case(&self.txn, &self.a, &input(self.cat, days_ago)).await.unwrap()
    }

    async fn tag(&self, case: Uuid, worker: usize, role: PersonRole) -> CaseDetail {
        svc::tag_person(&self.txn, &self.a, case, &TagInput { worker_id: self.workers[worker], role }).await.unwrap()
    }

    /// The tag of `worker` on the case, as the case's detail shows it.
    fn person<'a>(&self, d: &'a CaseDetail, worker: usize) -> &'a CasePerson {
        d.people.iter().find(|p| p.worker_id == self.workers[worker]).unwrap()
    }

    async fn decide(&self, person: Uuid, to: FindingStatus, expected: Option<FindingStatus>, reason: &str) -> Result<CaseDetail, AppError> {
        svc::decide_finding(&self.txn, &self.a, person, &FindingInput { status: to, reason: reason.into(), expected }).await
    }

    /// A case with `worker` confirmed as its respondent; returns (case id, tag id).
    async fn confirmed(&self, worker: usize, days_ago: i64) -> (Uuid, Uuid) {
        let c = self.case(days_ago).await;
        let d = self.tag(c.id, worker, PersonRole::Respondent).await;
        let p = self.person(&d, worker).id;
        self.decide(p, FindingStatus::Confirmed, Some(FindingStatus::Pending), "").await.unwrap();
        (c.id, p)
    }

    async fn go(&self, case: Uuid, to: CaseStatus, reason: &str) -> Result<CaseDetail, AppError> {
        let v = svc::get_case(&self.txn, &self.a, case).await.unwrap().version;
        svc::transition(&self.txn, &self.a, case, &TransitionInput { to, reason: reason.into(), version: v }).await
    }

    async fn list(&self, q: CaseQuery) -> CasePage {
        svc::list_cases(&self.txn, &self.a, &q).await.unwrap()
    }

    async fn count(&self, sql: &str, v: Vec<sea_orm::Value>) -> i64 {
        self.txn.query_one(st(sql, v)).await.unwrap().unwrap().try_get("", "n").unwrap()
    }

    async fn text(&self, sql: &str, v: Vec<sea_orm::Value>) -> String {
        self.txn.query_one(st(sql, v)).await.unwrap().unwrap().try_get("", "n").unwrap()
    }
}

fn is_conflict<T>(r: &Result<T, AppError>) -> bool {
    matches!(r, Err(AppError::Conflict(_)))
}
fn is_bad<T>(r: &Result<T, AppError>) -> bool {
    matches!(r, Err(AppError::BadRequest(_)))
}
fn is_forbidden<T>(r: &Result<T, AppError>) -> bool {
    matches!(r, Err(AppError::Forbidden(_)))
}

#[tokio::test]
async fn one_persons_finding_never_moves_another() {
    let Some(fx) = setup().await else { return };
    let c = fx.case(1).await;
    fx.tag(c.id, 0, PersonRole::Respondent).await;
    fx.tag(c.id, 1, PersonRole::Respondent).await;
    let d = fx.tag(c.id, 2, PersonRole::Witness).await;
    let (p0, p1, w) = (fx.person(&d, 0).id, fx.person(&d, 1).id, fx.person(&d, 2).id);
    assert_eq!(fx.person(&d, 0).finding.as_ref().unwrap().status, FindingStatus::Pending);
    assert!(fx.person(&d, 2).finding.is_none(), "a witness has no finding");

    fx.decide(p0, FindingStatus::Confirmed, Some(FindingStatus::Pending), "").await.unwrap();
    let d = fx.decide(p1, FindingStatus::Cleared, Some(FindingStatus::Pending), "").await.unwrap();
    assert_eq!(fx.person(&d, 0).finding.as_ref().unwrap().status, FindingStatus::Confirmed);
    assert_eq!(fx.person(&d, 1).finding.as_ref().unwrap().status, FindingStatus::Cleared);
    assert_eq!(d.status, CaseStatus::Reported, "the findings did not move the case");

    assert!(is_bad(&fx.decide(w, FindingStatus::Confirmed, None, "").await), "only a respondent has a finding");
    assert!(is_conflict(&fx.decide(p0, FindingStatus::Overturned, Some(FindingStatus::Pending), "because").await), "the person saw an older finding");
    assert!(is_conflict(&fx.decide(p1, FindingStatus::Overturned, Some(FindingStatus::Cleared), "because").await), "only a confirmed finding can be overturned");
    assert!(is_bad(&fx.decide(p0, FindingStatus::Overturned, Some(FindingStatus::Confirmed), " ").await), "a change needs a reason");

    let d = fx.decide(p0, FindingStatus::Overturned, Some(FindingStatus::Confirmed), "New evidence").await.unwrap();
    assert_eq!(fx.person(&d, 1).finding.as_ref().unwrap().status, FindingStatus::Cleared, "the other respondent is untouched");
    let steps: Vec<_> = fx.person(&d, 0).finding_history.iter().map(|f| f.status).collect();
    assert_eq!(steps, vec![FindingStatus::Pending, FindingStatus::Confirmed, FindingStatus::Overturned]);
    assert!(is_conflict(&fx.decide(p0, FindingStatus::Overturned, Some(FindingStatus::Overturned), "again").await), "overturned to overturned is refused");
    assert!(is_conflict(&fx.decide(p0, FindingStatus::Pending, Some(FindingStatus::Overturned), "back").await), "an overturned finding can only be confirmed again");
    fx.decide(p0, FindingStatus::Confirmed, Some(FindingStatus::Overturned), "Re-confirmed").await.unwrap();
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn tagging_roles_and_removal() {
    let Some(fx) = setup().await else { return };
    let c = fx.case(1).await;
    let d = fx.tag(c.id, 0, PersonRole::Witness).await;
    let p = fx.person(&d, 0).id;
    let dup = svc::tag_person(&fx.txn, &fx.a, c.id, &TagInput { worker_id: fx.workers[0], role: PersonRole::Reporter }).await;
    assert!(is_conflict(&dup), "one live tag per person per case");
    assert!(is_bad(&svc::change_role(&fx.txn, &fx.a, p, &RoleChange { role: PersonRole::Respondent, reason: "".into() }).await));
    let d = svc::change_role(&fx.txn, &fx.a, p, &RoleChange { role: PersonRole::Respondent, reason: "He was involved".into() }).await.unwrap();
    assert_eq!(fx.person(&d, 0).finding.as_ref().unwrap().status, FindingStatus::Pending);

    fx.decide(p, FindingStatus::Confirmed, Some(FindingStatus::Pending), "").await.unwrap();
    let back = svc::change_role(&fx.txn, &fx.a, p, &RoleChange { role: PersonRole::Witness, reason: "Mistake".into() }).await;
    assert!(is_conflict(&back), "a confirmed respondent stays a respondent");
    assert!(is_conflict(&svc::remove_person(&fx.txn, &fx.a, p, &why("Mistake")).await), "a decided tag can't be removed");

    let d = fx.tag(c.id, 1, PersonRole::Respondent).await;
    let q = fx.person(&d, 1).id;
    assert!(is_bad(&svc::remove_person(&fx.txn, &fx.a, q, &why("")).await));
    let d = svc::remove_person(&fx.txn, &fx.a, q, &why("Wrong person")).await.unwrap();
    assert!(d.people.iter().all(|x| x.worker_id != fx.workers[1]), "a removed tag is not shown");
    let d = fx.tag(c.id, 1, PersonRole::Witness).await;
    assert_eq!(fx.person(&d, 1).role, PersonRole::Witness, "the same person can be tagged again after removal");
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn the_case_lifecycle_and_its_preconditions() {
    let Some(fx) = setup().await else { return };
    let c = fx.case(2).await;
    let c2 = fx.case(2).await;
    assert!(c.reference.starts_with("IDM-") && c.reference.ends_with("-0001") && c2.reference.ends_with("-0002"), "{} {}", c.reference, c2.reference);
    assert_eq!(c.status, CaseStatus::Reported);

    assert!(is_conflict(&fx.go(c.id, CaseStatus::Closed, "").await), "Reported can't jump to Closed");
    fx.go(c.id, CaseStatus::Investigation, "").await.unwrap();
    assert!(is_conflict(&fx.go(c.id, CaseStatus::Findings, "").await), "findings need a respondent");
    let d = fx.tag(c.id, 0, PersonRole::Respondent).await;
    let p = fx.person(&d, 0).id;
    fx.go(c.id, CaseStatus::Findings, "").await.unwrap();
    assert!(is_conflict(&fx.go(c.id, CaseStatus::ActionApproval, "").await), "every respondent needs a finding first");
    fx.decide(p, FindingStatus::Confirmed, Some(FindingStatus::Pending), "").await.unwrap();
    assert!(is_conflict(&fx.go(c.id, CaseStatus::ActionApproval, "").await), "a proposed action is needed");

    let proposal = ActionInput { action_type_id: fx.kind, reason: "Second late arrival".into(), effective_from: Some(on(0)), effective_to: Some(on(0)) };
    let d = svc::propose_action(&fx.txn, &fx.a, p, &proposal).await.unwrap();
    let act = fx.person(&d, 0).actions[0].clone();
    assert_eq!(act.status, ActionStatus::Proposed);
    fx.go(c.id, CaseStatus::ActionApproval, "").await.unwrap();

    let step = |to, reason: &str, v| ActionStep { to, reason: reason.into(), version: v };
    let own = svc::step_action(&fx.txn, &fx.a, act.id, &step(ActionStatus::Approved, "", act.version)).await;
    assert!(is_forbidden(&own), "nobody approves their own proposal");
    let only_record = caller(fx.b.0.id, &[Permission::RecordInfractions, Permission::ViewInfractions]);
    let nope = svc::step_action(&fx.txn, &only_record, act.id, &step(ActionStatus::Approved, "", act.version)).await;
    assert!(is_forbidden(&nope), "approving needs ApproveDiscipline");
    assert!(is_conflict(&svc::step_action(&fx.txn, &fx.b, act.id, &step(ActionStatus::Approved, "", act.version + 5)).await), "a stale version");
    svc::step_action(&fx.txn, &fx.b, act.id, &step(ActionStatus::Approved, "", act.version)).await.unwrap();
    fx.go(c.id, CaseStatus::Implementation, "").await.unwrap();
    assert!(is_conflict(&fx.go(c.id, CaseStatus::Closed, "").await), "an approved action is still open");
    let a2 = svc::get_case(&fx.txn, &fx.a, c.id).await.unwrap().people[0].actions[0].clone();
    let d = svc::step_action(&fx.txn, &fx.a, a2.id, &step(ActionStatus::Implemented, "", a2.version)).await.unwrap();
    let a3 = fx.person(&d, 0).actions[0].clone();
    svc::step_action(&fx.txn, &fx.a, a3.id, &step(ActionStatus::Completed, "", a3.version)).await.unwrap();
    let closed = fx.go(c.id, CaseStatus::Closed, "").await.unwrap();
    assert_eq!(closed.status, CaseStatus::Closed);

    let edit = CaseUpdate { input: input(fx.cat, 2), version: closed.version };
    assert!(is_conflict(&svc::update_case(&fx.txn, &fx.a, c.id, &edit).await), "a closed case is read-only");
    assert!(is_conflict(&svc::tag_person(&fx.txn, &fx.a, c.id, &TagInput { worker_id: fx.workers[3], role: PersonRole::Witness }).await));
    assert!(is_bad(&fx.go(c.id, CaseStatus::Investigation, "").await), "reopening needs a reason");
    let record_only = caller(fx.a.0.id, &[Permission::RecordInfractions, Permission::ViewInfractions]);
    let reopen = svc::transition(&fx.txn, &record_only, c.id, &TransitionInput { to: CaseStatus::Investigation, reason: "New facts".into(), version: closed.version }).await;
    assert!(is_forbidden(&reopen), "reopening is a decision");
    assert_eq!(fx.go(c.id, CaseStatus::Investigation, "New facts").await.unwrap().status, CaseStatus::Investigation);

    // Dismissing: a decision with a reason, and it doesn't touch the other case.
    assert!(is_bad(&fx.go(c2.id, CaseStatus::Dismissed, "").await));
    assert_eq!(fx.go(c2.id, CaseStatus::Dismissed, "Not an infraction").await.unwrap().status, CaseStatus::Dismissed);
    assert_eq!(svc::get_case(&fx.txn, &fx.a, c.id).await.unwrap().status, CaseStatus::Investigation);

    // Archiving hides a case from the default list and keeps it in the archived one.
    let before = fx.list(CaseQuery::default()).await.total;
    let v = svc::get_case(&fx.txn, &fx.a, c2.id).await.unwrap().version;
    svc::archive(&fx.txn, &fx.a, c2.id, &ArchiveInput { archived: true, reason: "Filed".into(), version: v }).await.unwrap();
    assert_eq!(fx.list(CaseQuery::default()).await.total + 1, before);
    assert_eq!(fx.list(CaseQuery { archived: Some(true), ..Default::default() }).await.rows.len(), 1);
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn actions_follow_the_finding() {
    let Some(fx) = setup().await else { return };
    let c = fx.case(1).await;
    let d = fx.tag(c.id, 0, PersonRole::Respondent).await;
    let p = fx.person(&d, 0).id;
    let proposal = |reason: &str| ActionInput { action_type_id: fx.kind, reason: reason.into(), effective_from: None, effective_to: None };
    assert!(is_conflict(&svc::propose_action(&fx.txn, &fx.a, p, &proposal("Early")).await), "only after a confirmed finding");
    fx.decide(p, FindingStatus::Confirmed, Some(FindingStatus::Pending), "").await.unwrap();
    assert!(is_bad(&svc::propose_action(&fx.txn, &fx.a, p, &proposal("")).await), "a reason is needed");
    let backwards = ActionInput { effective_from: Some(on(0)), effective_to: Some(on(5)), ..proposal("Dates") };
    assert!(is_bad(&svc::propose_action(&fx.txn, &fx.a, p, &backwards).await));
    let retired = svc::save_action_type(&fx.txn, &fx.a, None, &ActionTypeInput { name: "Old".into(), description: "".into(), active: false }).await.unwrap();
    let old = ActionInput { action_type_id: retired.id, ..proposal("Old kind") };
    assert!(is_bad(&svc::propose_action(&fx.txn, &fx.a, p, &old).await), "a retired type can't be proposed");

    let d = svc::propose_action(&fx.txn, &fx.a, p, &proposal("Warning")).await.unwrap();
    let act = fx.person(&d, 0).actions[0].clone();
    let step = |to, reason: &str| ActionStep { to, reason: reason.into(), version: act.version };
    assert!(is_conflict(&svc::step_action(&fx.txn, &fx.a, act.id, &step(ActionStatus::Completed, "")).await), "Proposed can't jump to Completed");
    assert!(is_bad(&svc::step_action(&fx.txn, &fx.b, act.id, &step(ActionStatus::Rejected, "")).await), "a rejection needs a reason");

    // The finding is overturned after the proposal: approving is then refused.
    fx.decide(p, FindingStatus::Overturned, Some(FindingStatus::Confirmed), "Evidence withdrawn").await.unwrap();
    assert!(is_conflict(&svc::step_action(&fx.txn, &fx.b, act.id, &step(ActionStatus::Approved, "")).await));
    let d = svc::step_action(&fx.txn, &fx.b, act.id, &step(ActionStatus::Rejected, "Finding overturned")).await.unwrap();
    assert_eq!(fx.person(&d, 0).actions[0].status, ActionStatus::Rejected);
    let again = ActionStep { to: ActionStatus::Cancelled, reason: "x".into(), version: act.version + 1 };
    assert!(is_conflict(&svc::step_action(&fx.txn, &fx.a, act.id, &again).await), "a rejected action is final");
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn repeat_counts_match_the_shared_rule_in_every_window() {
    let Some(fx) = setup().await else { return };
    let today = svc::today();
    let mut counted = vec![];
    // The edges of every window, each as its own confirmed case.
    for days in [0, 29, 30, 89, 90, 179, 180, 364, 365, 400] {
        let (case, _) = fx.confirmed(0, days).await;
        counted.push(CountedFinding { case_id: case, incident_date: on(days), role: PersonRole::Respondent, finding: Some(FindingStatus::Confirmed), case_status: CaseStatus::Reported });
    }
    // Cases that must not count: pending, cleared, overturned, witness, dismissed.
    let c = fx.case(1).await;
    fx.tag(c.id, 0, PersonRole::Respondent).await;
    let c = fx.case(1).await;
    let d = fx.tag(c.id, 0, PersonRole::Respondent).await;
    fx.decide(fx.person(&d, 0).id, FindingStatus::Cleared, Some(FindingStatus::Pending), "").await.unwrap();
    let (_, tag) = fx.confirmed(0, 2).await;
    fx.decide(tag, FindingStatus::Overturned, Some(FindingStatus::Confirmed), "Wrong").await.unwrap();
    let c = fx.case(3).await;
    fx.tag(c.id, 0, PersonRole::Witness).await;
    let (dismissed, _) = fx.confirmed(0, 4).await;
    fx.go(dismissed, CaseStatus::Dismissed, "Not an infraction").await.unwrap();

    for (i, days) in WINDOWS.iter().enumerate() {
        let want = shared::infractions::repeat_count(&counted, today, *days) as i64;
        assert_eq!(svc::counts_for(&fx.txn, fx.workers[0], today).await.unwrap()[i], want, "window {days}");
    }
    assert_eq!(shared::infractions::repeat_count(&counted, today, 30), 2);
    assert_eq!(shared::infractions::repeat_count(&counted, today, 365), 8, "the 365th day back is outside the window");

    let h = hist::person_history(&fx.txn, &fx.a, fx.workers[0], None).await.unwrap();
    let from_history: Vec<i64> = h.counts.iter().map(|c| c.confirmed_cases).collect();
    assert_eq!(from_history, vec![2, 4, 6, 8]);
    assert_eq!(h.rows.iter().filter(|r| r.counted).count(), 8, "the rows say which cases count");

    for days in WINDOWS {
        let drill = hist::repeat_drill(&fx.txn, &fx.a, fx.workers[0], days).await.unwrap();
        assert_eq!(drill.cases.len() as i64, drill.count, "the drill lists exactly the counted cases ({days})");
    }
    let page = hist::repeat_page(&fx.txn, &fx.a, 365, None).await.unwrap();
    let row = page.rows.iter().find(|r| r.worker_id == fx.workers[0]).unwrap();
    assert_eq!(row.counts.iter().map(|c| c.confirmed_cases).collect::<Vec<_>>(), from_history);
    assert!(page.rows.iter().all(|r| r.worker_id != fx.workers[1]), "someone without a confirmed case isn't listed");

    // Moving the incident date out of a window drops the count.
    let (case, _) = fx.confirmed(1, 10).await;
    assert_eq!(svc::counts_for(&fx.txn, fx.workers[1], today).await.unwrap(), [1, 1, 1, 1]);
    let d = svc::get_case(&fx.txn, &fx.a, case).await.unwrap();
    let upd = CaseUpdate { input: input(fx.cat, 100), version: d.version };
    svc::update_case(&fx.txn, &fx.a, case, &upd).await.unwrap();
    assert_eq!(svc::counts_for(&fx.txn, fx.workers[1], today).await.unwrap(), [0, 0, 1, 1]);
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn a_threshold_marks_and_notifies_once_and_never_names_anyone() {
    let Some(fx) = setup().await else { return };
    let me = fx.a.0.id;
    let t = ThresholdInput { label: "Two in 90".into(), window_days: 90, min_cases: 2, active: true };
    let th = svc::save_threshold(&fx.txn, &fx.a, None, &t).await.unwrap();
    let dup = svc::save_threshold(&fx.txn, &fx.a, None, &ThresholdInput { label: "Again".into(), ..t.clone() }).await;
    assert!(is_conflict(&dup));
    assert!(is_bad(&svc::save_threshold(&fx.txn, &fx.a, None, &ThresholdInput { window_days: 45, ..t.clone() }).await));

    fx.confirmed(0, 5).await;
    assert_eq!(fx.count(MARKS, vec![]).await, 0);
    let (_, p2) = fx.confirmed(0, 6).await;
    assert_eq!(fx.count(MARKS, vec![]).await, 1);
    assert_eq!(fx.count(NOTICES, vec![me.into()]).await, 1, "one notice to each person who may see repeat infractions");
    let body = fx.text("SELECT title || ' ' || body AS n FROM notifications WHERE recipient_id = $1 ORDER BY created_at DESC LIMIT 1", vec![me.into()]).await;
    assert!(!body.contains("Idm Test") && !body.contains("IDM-") && !body.contains("A900"), "the notice names neither person nor case: {body}");

    let (_, p3) = fx.confirmed(0, 7).await;
    assert_eq!(fx.count(NOTICES, vec![me.into()]).await, 1, "a third case does not notify again");
    fx.decide(p3, FindingStatus::Overturned, Some(FindingStatus::Confirmed), "Wrong").await.unwrap();
    assert_eq!(fx.count(NOTICES, vec![me.into()]).await, 1);
    fx.decide(p2, FindingStatus::Overturned, Some(FindingStatus::Confirmed), "Wrong").await.unwrap();
    assert_eq!(fx.count(MARKS, vec![]).await, 0, "below the threshold the mark goes");
    fx.decide(p2, FindingStatus::Confirmed, Some(FindingStatus::Overturned), "Right after all").await.unwrap();
    assert_eq!(fx.count(NOTICES, vec![me.into()]).await, 2, "reaching it again is new");

    // Saving a threshold re-reads the people who already reached it, without telling anyone.
    svc::save_threshold(&fx.txn, &fx.a, None, &ThresholdInput { label: "One in 365".into(), window_days: 365, min_cases: 1, active: true }).await.unwrap();
    assert_eq!(fx.count(MARKS, vec![]).await, 2);
    assert_eq!(fx.count(NOTICES, vec![me.into()]).await, 2);
    let h = hist::person_history(&fx.txn, &fx.a, fx.workers[0], None).await.unwrap();
    assert_eq!(h.alerts.len(), 2);
    svc::save_threshold(&fx.txn, &fx.a, Some(th.id), &ThresholdInput { active: false, ..t }).await.unwrap();
    assert_eq!(fx.count("SELECT count(*) AS n FROM idm_alert_marks WHERE threshold_id = $1", vec![th.id.into()]).await, 0);

    // The nightly re-check: once the cases age out of every window, the person's marks go without any write about them.
    let mine = "SELECT count(*) AS n FROM idm_alert_marks WHERE worker_id = $1";
    assert!(fx.count(mine, vec![fx.workers[0].into()]).await > 0);
    fx.txn
        .execute(sea_orm::Statement::from_sql_and_values(
            sea_orm::DatabaseBackend::Postgres,
            "UPDATE idm_cases SET incident_date = current_date - 400, reported_date = current_date - 400 WHERE id IN (SELECT case_id FROM idm_case_people WHERE worker_id = $1)",
            vec![fx.workers[0].into()],
        ))
        .await
        .unwrap();
    assert!(svc::recheck_marks(&fx.txn).await.unwrap() >= 1);
    assert_eq!(fx.count(mine, vec![fx.workers[0].into()]).await, 0, "aged out, so no mark");
    assert_eq!(fx.count(NOTICES, vec![me.into()]).await, 2, "and nobody is told");
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn transcription_revisions_verification_and_the_append_only_trail() {
    let Some(fx) = setup().await else { return };
    let c = fx.case(1).await;
    let s = ev::create_statement(&fx.txn, &fx.a, c.id, &StatementInput { case_person_id: None, title: "Guard statement".into(), statement_date: on(0) }).await.unwrap();
    assert!(s.transcription.is_none());
    let rev = |text: &str, base| RevisionInput { text: text.into(), note: "".into(), base_revision: base };
    assert!(is_bad(&ev::save_revision(&fx.txn, &fx.a, s.id, &rev("  ", 0)).await));
    let t = ev::save_revision(&fx.txn, &fx.a, s.id, &rev("I saw him arrive late at [unreadable] gate", 0)).await.unwrap();
    assert_eq!((t.status, t.unreadable_marks, t.current.as_ref().unwrap().revision), (Some(TranscriptionStatus::Draft), 1, 1));
    assert!(is_conflict(&ev::save_revision(&fx.txn, &fx.a, s.id, &rev("Stale edit", 0)).await), "someone saved a newer revision");
    let t = ev::save_revision(&fx.txn, &fx.a, s.id, &rev("I saw him arrive late at the gate", 1)).await.unwrap();
    assert_eq!(t.revisions.len(), 2, "every revision is listed, newest first");
    assert_eq!(t.revisions[0].revision, 2);
    assert_eq!(ev::read_revision(&fx.txn, &fx.a, s.id, 1).await.unwrap().text, "I saw him arrive late at [unreadable] gate");

    assert!(is_forbidden(&ev::verify(&fx.txn, &fx.a, s.id, &VerifyInput { revision: 2 }).await), "the writer doesn't verify");
    assert!(is_conflict(&ev::verify(&fx.txn, &fx.b, s.id, &VerifyInput { revision: 1 }).await), "only the current revision can be verified");
    let t = ev::verify(&fx.txn, &fx.b, s.id, &VerifyInput { revision: 2 }).await.unwrap();
    assert_eq!((t.status, t.verified_revision), (Some(TranscriptionStatus::Verified), Some(2)));
    let t = ev::save_revision(&fx.txn, &fx.a, s.id, &rev("I saw him arrive late at the main gate", 2)).await.unwrap();
    assert_eq!(t.status, Some(TranscriptionStatus::Draft), "an edit makes it a draft again");

    let without = caller(fx.a.0.id, &[Permission::ViewInfractions, Permission::RecordInfractions]);
    assert!(is_forbidden(&ev::read_transcription(&fx.txn, &without, s.id).await), "the text needs the evidence grant");
    assert!(svc::get_case(&fx.txn, &without, c.id).await.unwrap().statements.is_empty());

    // Sealed at rest.
    let raw = fx.text("SELECT string_agg(text_sealed::text, ' ') AS n FROM idm_transcription_revisions", vec![]).await;
    assert!(!raw.contains("arrive late"), "the text is not stored in the clear");
    let raw = fx.text("SELECT description_sealed::text AS n FROM idm_cases LIMIT 1", vec![]).await;
    assert!(!raw.contains("Secret description"));

    // Findings, revisions and the audit trail can't be changed or deleted, not even by SQL.
    let d = fx.tag(c.id, 0, PersonRole::Respondent).await;
    fx.decide(fx.person(&d, 0).id, FindingStatus::Confirmed, Some(FindingStatus::Pending), "").await.unwrap();
    for sql in [
        "UPDATE idm_findings SET status = 'Pending'",
        "DELETE FROM idm_findings",
        "UPDATE idm_transcription_revisions SET note = 'x'",
        "DELETE FROM idm_transcription_revisions",
        "UPDATE idm_audit_events SET action = 'x'",
        "DELETE FROM idm_audit_events",
    ] {
        let sp = fx.txn.begin().await.unwrap();
        assert!(sp.execute_unprepared(sql).await.is_err(), "{sql} must be refused");
        sp.rollback().await.unwrap();
    }
    let trail = svc::audit_trail(&fx.txn, &fx.a, c.id).await.unwrap();
    assert!(trail.iter().any(|r| r.action == "created") && trail.iter().any(|r| r.action == "verified"));
    assert!(trail.iter().all(|r| !r.summary.contains("arrive late")), "the trail never holds statement text");
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn originals_are_checked_by_their_bytes_and_stored_by_their_hash() {
    let Some(fx) = setup().await else { return };
    let dir = std::env::temp_dir().join(format!("idm-test-{}", Uuid::new_v4()));
    let c = fx.case(1).await;
    let s = ev::create_statement(&fx.txn, &fx.a, c.id, &StatementInput { case_person_id: None, title: "Statement".into(), statement_date: on(0) }).await.unwrap();
    let pdf = b"%PDF-1.7\nhello original".to_vec();
    let up = ev::upload(&fx.txn, &fx.a, &dir, c.id, "../../evil name?.pdf", Some(s.id), &pdf).await.unwrap();
    let sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&pdf));
    assert_eq!((up.mime.as_str(), up.sha256.as_str(), up.size_bytes), ("application/pdf", sha.as_str(), pdf.len() as i64));
    assert!(!up.file_name.contains('/') && !up.file_name.contains('\\') && !up.file_name.contains('?'), "{}", up.file_name);
    let on_disk = std::fs::read(dir.join("infractions").join(&sha)).unwrap();
    assert!(on_disk != pdf && !on_disk.windows(4).any(|w| w == b"%PDF"), "the original is encrypted on disk");
    assert_eq!(crate::services::vault::open_bytes(on_disk).unwrap(), pdf);

    let (bytes, mime, _) = ev::open_original(&fx.txn, &fx.a, &dir, up.id).await.unwrap();
    assert_eq!((bytes, mime.as_str()), (pdf.clone(), "application/pdf"));
    assert!(is_bad(&ev::upload(&fx.txn, &fx.a, &dir, c.id, "a.pdf", None, b"<html><script>alert(1)</script>").await), "a page renamed .pdf");
    assert!(is_bad(&ev::upload(&fx.txn, &fx.a, &dir, c.id, "a.pdf", None, b"").await));
    let png = [&[0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..], b"data"].concat();
    assert!(is_bad(&ev::upload(&fx.txn, &fx.a, &dir, c.id, "scan", None, &png).await), "an original needs its statement");
    assert_eq!(ev::upload(&fx.txn, &fx.a, &dir, c.id, "scan", Some(s.id), &png).await.unwrap().mime, "image/png");
    let d = svc::get_case(&fx.txn, &fx.a, c.id).await.unwrap();
    assert_eq!(d.statements[0].attachments.len(), 2, "both originals sit under their statement");

    let viewer = caller(fx.a.0.id, &[Permission::ViewInfractions]);
    assert!(is_forbidden(&ev::open_original(&fx.txn, &viewer, &dir, up.id).await), "originals need the evidence grant");
    assert!(is_bad(&ev::remove_original(&fx.txn, &fx.a, up.id, &why("")).await), "removing needs a reason");
    ev::remove_original(&fx.txn, &fx.a, up.id, &why("Wrong file")).await.unwrap();
    assert!(ev::open_original(&fx.txn, &fx.a, &dir, up.id).await.is_err(), "a removed original can't be opened");

    fx.go(c.id, CaseStatus::Dismissed, "Not an infraction").await.unwrap();
    assert!(is_conflict(&ev::upload(&fx.txn, &fx.a, &dir, c.id, "b.pdf", None, &pdf).await), "a dismissed case takes no new files");
    let _ = std::fs::remove_dir_all(&dir);
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn people_search_the_case_list_and_the_catalogs() {
    let Some(fx) = setup().await else { return };
    let hits = svc::search_people(&fx.txn, &fx.a, "idm test worker 3").await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].a_number.as_str(), hits[0].department.as_str()), ("A9300", "Test Dept"));
    assert_eq!(svc::search_people(&fx.txn, &fx.a, "a9300").await.unwrap().len(), 1, "an A-number finds a person too");
    assert!(svc::search_people(&fx.txn, &fx.a, "i").await.unwrap().is_empty(), "one character searches nothing");
    assert!(svc::search_people(&fx.txn, &fx.a, "%%").await.unwrap().is_empty(), "% is a plain character");
    let viewer = caller(fx.a.0.id, &[Permission::ViewInfractions]);
    assert!(is_forbidden(&svc::search_people(&fx.txn, &viewer, "idm").await), "tagging someone needs Record");

    let c = fx.case(3).await;
    fx.tag(c.id, 4, PersonRole::Respondent).await;
    let other = fx.case(20).await;
    assert_eq!(fx.list(CaseQuery { q: Some(c.reference.clone()), ..Default::default() }).await.total, 1);
    assert_eq!(fx.list(CaseQuery { q: Some("idm test worker 4".into()), ..Default::default() }).await.rows[0].id, c.id);
    assert_eq!(fx.list(CaseQuery { worker_id: Some(fx.workers[4]), ..Default::default() }).await.total, 1);
    let recent = fx.list(CaseQuery { from: Some(on(10)), ..Default::default() }).await;
    assert_eq!(recent.rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![c.id]);
    let old = fx.list(CaseQuery { to: Some(on(10)), ..Default::default() }).await;
    assert_eq!(old.rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![other.id]);
    assert_eq!(fx.list(CaseQuery { status: Some(CaseStatus::Closed), ..Default::default() }).await.total, 0);
    assert_eq!(fx.list(CaseQuery::default()).await.rows.iter().map(|r| r.respondents.len()).sum::<usize>(), 1);

    // Catalogs: names are unique ignoring case, a retired category can't open a case, and reading needs View or Manage.
    let dup = svc::save_category(&fx.txn, &fx.a, None, &CategoryInput { name: "tardiness".into(), description: "".into(), default_severity: Severity::Light, active: true }).await;
    assert!(is_conflict(&dup));
    let cat = svc::save_category(&fx.txn, &fx.a, Some(fx.cat), &CategoryInput { name: "Tardiness".into(), description: "".into(), default_severity: Severity::Light, active: false }).await.unwrap();
    assert!(!cat.active);
    assert!(is_bad(&svc::create_case(&fx.txn, &fx.a, &input(fx.cat, 1)).await));
    assert_eq!(svc::catalogs(&fx.txn, &viewer).await.unwrap().categories.len(), 1, "a retired category stays listed");
    let manager = caller(fx.a.0.id, &[Permission::ManageInfractionSettings]);
    assert!(svc::catalogs(&fx.txn, &manager).await.is_ok());
    assert!(is_forbidden(&svc::catalogs(&fx.txn, &caller(fx.a.0.id, &[])).await));
    fx.txn.rollback().await.unwrap();
}

#[tokio::test]
async fn printing_is_logged_and_each_view_needs_its_own_grant() {
    let Some(fx) = setup().await else { return };
    let (case, _) = fx.confirmed(0, 1).await;
    let p = hist::print_case(&fx.txn, &fx.a, case).await.unwrap();
    assert_eq!(p.case.id, case);
    hist::print_person(&fx.txn, &fx.a, fx.workers[0]).await.unwrap();
    let trail = svc::audit_trail(&fx.txn, &fx.a, case).await.unwrap();
    assert!(trail.iter().any(|r| r.action == "printed"), "a print leaves a row");

    let vip_like = caller(fx.a.0.id, &INFRACTION_READ);
    assert!(hist::print_case(&fx.txn, &vip_like, case).await.is_ok());
    assert!(hist::repeat_page(&fx.txn, &vip_like, 30, None).await.is_ok());
    assert!(is_forbidden(&svc::create_case(&fx.txn, &vip_like, &input(fx.cat, 1)).await));
    let no_print = caller(fx.a.0.id, &[Permission::ViewInfractions]);
    assert!(is_forbidden(&hist::print_case(&fx.txn, &no_print, case).await));
    assert!(is_forbidden(&hist::repeat_page(&fx.txn, &no_print, 30, None).await));
    let h = hist::person_history(&fx.txn, &no_print, fx.workers[0], None).await.unwrap();
    assert!(h.counts.is_empty() && h.alerts.is_empty(), "counts need the repeat grant");
    fx.txn.rollback().await.unwrap();
}

// ---- the permission matrix: every route, every role ----

const V: Permission = Permission::ViewInfractions;
const R: Permission = Permission::RecordInfractions;
const D: Permission = Permission::DecideFindings;
const A: Permission = Permission::ApproveDiscipline;
const M: Permission = Permission::ManageInfractionSettings;
const E: Permission = Permission::ViewInfractionEvidence;
const T: Permission = Permission::TranscribeStatements;
const X: Permission = Permission::VerifyTranscriptions;
const P: Permission = Permission::PrintInfractions;
const N: Permission = Permission::ViewRepeatInfractions;

/// Every route but the catalogs read (View or Manage, tested apart), with the grants it needs: all of them, and no fewer.
const NEEDS: &[(&str, &[Permission])] = &[
    ("audit", &[V]),
    ("people", &[R]),
    ("create_category", &[M]),
    ("edit_category", &[M]),
    ("create_action_type", &[M]),
    ("edit_action_type", &[M]),
    ("create_threshold", &[M]),
    ("edit_threshold", &[M]),
    ("list_cases", &[V]),
    ("create_case", &[R]),
    ("get_case", &[V]),
    ("edit_case", &[R]),
    ("transition", &[R]),
    ("archive", &[R]),
    ("tag", &[R]),
    ("change_role", &[R]),
    ("remove_person", &[R]),
    ("finding", &[D]),
    ("propose", &[R]),
    ("step_approve", &[A]),
    ("step_other", &[R]),
    ("create_statement", &[R, E]),
    ("upload", &[R, E]),
    ("original", &[V, E]),
    ("remove_original", &[R]),
    ("transcription", &[E]),
    ("revision", &[E]),
    ("save_revision", &[T, E]),
    ("verify", &[X, E]),
    ("history", &[V]),
    ("repeat", &[N]),
    ("drill", &[N]),
    ("print_case", &[P, V]),
    ("print_person", &[P, V]),
    ("print_statement", &[P, E]),
];

/// Calls the service behind a route with nil ids: past the permission check it answers 404 or 400, never 403.
async fn call(t: &impl ConnectionTrait, me: &CurrentUser, dir: &std::path::Path, name: &str) -> Result<(), AppError> {
    let n = Uuid::nil();
    let category = CategoryInput { name: format!("Matrix {}", Uuid::new_v4()), description: "".into(), default_severity: Severity::Light, active: true };
    let kind = ActionTypeInput { name: format!("Matrix {}", Uuid::new_v4()), description: "".into(), active: true };
    let threshold = ThresholdInput { label: "Matrix".into(), window_days: 30, min_cases: 1, active: false };
    let step = |to| ActionStep { to, reason: "x".into(), version: 0 };
    match name {
        "audit" => svc::audit_trail(t, me, n).await.map(drop),
        "people" => svc::search_people(t, me, "zz").await.map(drop),
        "create_category" => svc::save_category(t, me, None, &category).await.map(drop),
        "edit_category" => svc::save_category(t, me, Some(n), &category).await.map(drop),
        "create_action_type" => svc::save_action_type(t, me, None, &kind).await.map(drop),
        "edit_action_type" => svc::save_action_type(t, me, Some(n), &kind).await.map(drop),
        "create_threshold" => svc::save_threshold(t, me, None, &threshold).await.map(drop),
        "edit_threshold" => svc::save_threshold(t, me, Some(n), &threshold).await.map(drop),
        "list_cases" => svc::list_cases(t, me, &CaseQuery::default()).await.map(drop),
        "create_case" => svc::create_case(t, me, &input(n, 0)).await.map(drop),
        "get_case" => svc::get_case(t, me, n).await.map(drop),
        "edit_case" => svc::update_case(t, me, n, &CaseUpdate { input: input(n, 0), version: 0 }).await.map(drop),
        "transition" => svc::transition(t, me, n, &TransitionInput { to: CaseStatus::Investigation, reason: "".into(), version: 0 }).await.map(drop),
        "archive" => svc::archive(t, me, n, &ArchiveInput { archived: true, reason: "x".into(), version: 0 }).await.map(drop),
        "tag" => svc::tag_person(t, me, n, &TagInput { worker_id: n, role: PersonRole::Witness }).await.map(drop),
        "change_role" => svc::change_role(t, me, n, &RoleChange { role: PersonRole::Witness, reason: "x".into() }).await.map(drop),
        "remove_person" => svc::remove_person(t, me, n, &why("x")).await.map(drop),
        "finding" => svc::decide_finding(t, me, n, &FindingInput { status: FindingStatus::Confirmed, reason: "".into(), expected: None }).await.map(drop),
        "propose" => svc::propose_action(t, me, n, &ActionInput { action_type_id: n, reason: "x".into(), effective_from: None, effective_to: None }).await.map(drop),
        "step_approve" => svc::step_action(t, me, n, &step(ActionStatus::Approved)).await.map(drop),
        "step_other" => svc::step_action(t, me, n, &step(ActionStatus::Implemented)).await.map(drop),
        "create_statement" => ev::create_statement(t, me, n, &StatementInput { case_person_id: None, title: "t".into(), statement_date: on(0) }).await.map(drop),
        "upload" => ev::upload(t, me, dir, n, "a.pdf", None, b"%PDF-1.7").await.map(drop),
        "original" => ev::open_original(t, me, dir, n).await.map(drop),
        "remove_original" => ev::remove_original(t, me, n, &why("x")).await,
        "transcription" => ev::read_transcription(t, me, n).await.map(drop),
        "revision" => ev::read_revision(t, me, n, 1).await.map(drop),
        "save_revision" => ev::save_revision(t, me, n, &RevisionInput { text: "x".into(), note: "".into(), base_revision: 0 }).await.map(drop),
        "verify" => ev::verify(t, me, n, &VerifyInput { revision: 1 }).await.map(drop),
        "history" => hist::person_history(t, me, n, None).await.map(drop),
        "repeat" => hist::repeat_page(t, me, 30, None).await.map(drop),
        "drill" => hist::repeat_drill(t, me, n, 30).await.map(drop),
        "print_case" => hist::print_case(t, me, n).await.map(drop),
        "print_person" => hist::print_person(t, me, n).await.map(drop),
        "print_statement" => hist::print_statement(t, me, n).await.map(drop),
        other => panic!("no call for {other}"),
    }
}

async fn forbidden(fx: &Fx, dir: &std::path::Path, role: UserRole, granted: &[Permission], name: &str) -> bool {
    let sp = fx.txn.begin().await.unwrap(); // a failed statement can't spoil the next call
    let r = call(&sp, &caller_as(fx.a.0.id, role, granted), dir, name).await;
    sp.rollback().await.unwrap();
    is_forbidden(&r)
}

#[tokio::test]
async fn every_route_needs_exactly_its_grants_for_every_role() {
    let Some(fx) = setup().await else { return };
    let dir = std::env::temp_dir().join(format!("idm-matrix-{}", Uuid::new_v4()));
    for (name, needs) in NEEDS {
        for role in [UserRole::OfficeAdmin, UserRole::OfficeStaff, UserRole::SiteMonitor] {
            assert!(forbidden(&fx, &dir, role, &[], name).await, "{name} as {role:?}: nothing granted must be 403");
            assert!(!forbidden(&fx, &dir, role, needs, name).await, "{name} as {role:?}: exactly {needs:?} must be enough");
            for skip in 0..needs.len() {
                let fewer: Vec<Permission> = needs.iter().enumerate().filter(|(i, _)| *i != skip).map(|(_, p)| *p).collect();
                assert!(forbidden(&fx, &dir, role, &fewer, name).await, "{name} as {role:?}: without {:?} must be 403", needs[skip]);
            }
            assert!(!forbidden(&fx, &dir, role, &INFRACTIONS, name).await, "{name} as {role:?}: every grant must be enough");
        }
        // A VIP holds the reading grants only: a route that needs one more is closed to them, whatever is ticked.
        let reads_only = needs.iter().all(|p| INFRACTION_READ.contains(p));
        assert_eq!(!forbidden(&fx, &dir, UserRole::VipClient, &INFRACTIONS, name).await, reads_only, "{name} for a VIP");
        assert!(forbidden(&fx, &dir, UserRole::Maytungkulin, &INFRACTIONS, name).await, "{name} for a Maytungkulin");
    }
    // The catalogs read takes View or Manage.
    for ok in [[V], [M]] {
        let sp = fx.txn.begin().await.unwrap();
        assert!(svc::catalogs(&sp, &caller_as(fx.a.0.id, UserRole::OfficeStaff, &ok)).await.is_ok());
        sp.rollback().await.unwrap();
    }
    assert!(is_forbidden(&svc::catalogs(&fx.txn, &caller_as(fx.a.0.id, UserRole::OfficeStaff, &[R, E, D])).await));
    let _ = std::fs::remove_dir_all(&dir);
    fx.txn.rollback().await.unwrap();
}

// ---- the package: what a restore does with the IDM tables, step by step, in a transaction that is rolled back ----

fn as_sorted(v: &serde_json::Value) -> Vec<String> {
    let mut rows: Vec<String> = v.as_array().unwrap().iter().map(|r| r.to_string()).collect();
    rows.sort();
    rows
}

#[tokio::test]
async fn the_idm_tables_and_their_files_survive_a_package_round_trip() {
    use super::package;
    let Some(fx) = setup().await else { return };
    let dir = std::env::temp_dir().join(format!("idm-pkg-{}", Uuid::new_v4()));
    let staging = std::env::temp_dir().join(format!("idm-pkg-staging-{}", Uuid::new_v4()));
    svc::save_threshold(&fx.txn, &fx.a, None, &ThresholdInput { label: "One in 365".into(), window_days: 365, min_cases: 1, active: true }).await.unwrap();
    let (case, tag) = fx.confirmed(0, 3).await;
    let proposal = ActionInput { action_type_id: fx.kind, reason: "Warning".into(), effective_from: None, effective_to: None };
    svc::propose_action(&fx.txn, &fx.a, tag, &proposal).await.unwrap();
    let s = ev::create_statement(&fx.txn, &fx.a, case, &StatementInput { case_person_id: None, title: "Statement".into(), statement_date: on(0) }).await.unwrap();
    ev::save_revision(&fx.txn, &fx.a, s.id, &RevisionInput { text: "Typed from the original".into(), note: "".into(), base_revision: 0 }).await.unwrap();
    let pdf = b"%PDF-1.7\nthe original".to_vec();
    let up = ev::upload(&fx.txn, &fx.a, &dir, case, "original.pdf", Some(s.id), &pdf).await.unwrap();
    let audit_before = svc::audit_trail(&fx.txn, &fx.a, case).await.unwrap().len();

    // What `build` reads.
    let tables: Vec<&str> = crate::tables::package().into_iter().filter(|t| t.starts_with("idm_")).collect();
    assert_eq!(tables.len(), 13, "every IDM table is in the package");
    let mut before = vec![];
    for t in &tables {
        before.push(package::rows_of(&fx.txn, t).await.unwrap());
    }
    assert!(before.iter().filter(|rows| rows.as_array().unwrap().is_empty()).count() <= 1, "nearly every table holds a row to carry across");
    let mut files = serde_json::Map::new();
    package::walk(&dir, &dir, &mut files).unwrap();
    assert_eq!(files.keys().collect::<Vec<_>>(), vec![&format!("infractions/{}", up.sha256)]);

    // What `restore_rows` does: one TRUNCATE in reverse order (the append-only triggers are on rows, so it goes through), then the rows back.
    fx.txn.execute_unprepared(&format!("TRUNCATE {}", tables.iter().rev().cloned().collect::<Vec<_>>().join(", "))).await.unwrap();
    assert_eq!(fx.count("SELECT count(*) AS n FROM idm_audit_events", vec![]).await, 0);
    for (t, rows) in tables.iter().zip(&before) {
        let rows = rows.as_array().unwrap();
        if !rows.is_empty() {
            package::put_back(&fx.txn, t, rows).await.unwrap();
        }
    }
    for (t, rows) in tables.iter().zip(&before) {
        assert_eq!(as_sorted(&package::rows_of(&fx.txn, t).await.unwrap()), as_sorted(rows), "{t} is the same after the restore");
    }
    assert_eq!(svc::audit_trail(&fx.txn, &fx.a, case).await.unwrap().len(), audit_before, "the trail reads back (sealed text opens)");
    assert_eq!(ev::read_transcription(&fx.txn, &fx.a, s.id).await.unwrap().current.unwrap().text, "Typed from the original");
    assert_eq!(svc::get_case(&fx.txn, &fx.a, case).await.unwrap().description, "Secret description xyz");

    // New rows sort after the restored ones, and the append-only rules still hold.
    fx.decide(tag, FindingStatus::Overturned, Some(FindingStatus::Confirmed), "Wrong").await.unwrap();
    assert_eq!(fx.text("SELECT status AS n FROM idm_findings ORDER BY seq DESC LIMIT 1", vec![]).await, "Overturned");
    let sp = fx.txn.begin().await.unwrap();
    assert!(sp.execute_unprepared("DELETE FROM idm_audit_events").await.is_err());
    sp.rollback().await.unwrap();

    // The files come back under the same name, and a person's tag outlives their record (no link to the workers table).
    assert_eq!(package::stage_uploads(&staging, &json!({ "uploads": files })).unwrap(), 1);
    let restored = std::fs::read(staging.join("infractions").join(&up.sha256)).unwrap();
    assert!(restored != pdf, "the package carries the file still encrypted");
    assert_eq!(crate::services::vault::open_bytes(restored).unwrap(), pdf);
    fx.txn.execute(st("DELETE FROM workers WHERE id = $1", vec![fx.workers[0].into()])).await.unwrap();
    assert_eq!(svc::get_case(&fx.txn, &fx.a, case).await.unwrap().people[0].name, "Idm Test Worker 0");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&staging);
    fx.txn.rollback().await.unwrap();
}

#[test]
fn the_idm_code_has_no_ai_or_ocr_in_it() {
    let sources = [include_str!("infractions.rs"), include_str!("infractions_evidence.rs"), include_str!("infractions_history.rs"), include_str!("../routes/infractions.rs")];
    let banned = ["ocr", "tesseract", "openai", "anthropic", "llm", "gpt", "claude", "textract", "vision"];
    for s in sources {
        // Comments may say "no OCR"; code may not use any.
        for line in s.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for word in line.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()) {
                assert!(!banned.contains(&word), "found {word:?}");
            }
        }
    }
}

/// Load sample data's Infractions part: every stage, filed against the sample workers, without any IDM grant saved.
#[tokio::test]
async fn the_sample_fills_every_stage() {
    let Some(db) = crate::testdb::connect().await else { return };
    let txn = db.begin().await.unwrap();
    crate::testdb::estate_lock(&txn).await;
    let tables: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("idm_")).collect();
    txn.execute_unprepared(&format!("TRUNCATE {}", tables.join(", "))).await.unwrap();
    for a in ["103", "104", "105", "107", "108", "109", "112", "116"] {
        super::workforce::save_person(&txn, Uuid::new_v4(), &json!({ "name": format!("Idm Sample Worker {a}"), "aNumber": a, "department": "Test Dept" })).await.unwrap();
    }
    let admin = caller(Uuid::new_v4(), &[]);
    let id = admin.0.id;
    txn.execute(st("INSERT INTO users (id, name, role, phone, username, is_active) VALUES ($1, 'Idm Sample Admin', 'OfficeAdmin', '', $2, true)", vec![id.into(), format!("idm-sample-{id}").into()])).await.unwrap();
    super::infractions_sample::load(&txn, &admin.0).await.unwrap();
    let count = |sql: &'static str| {
        let txn = &txn;
        async move { txn.query_one(st(sql, vec![])).await.unwrap().unwrap().try_get::<i64>("", "n").unwrap() }
    };
    assert_eq!(count("SELECT count(*) AS n FROM idm_categories").await, 5);
    assert_eq!(count("SELECT count(*) AS n FROM idm_action_types").await, 4);
    assert_eq!(count("SELECT count(*) AS n FROM idm_thresholds").await, 2);
    assert_eq!(count("SELECT count(*) AS n FROM idm_actions WHERE status = 'Proposed'").await, 1);
    let rows = txn.query_all(st("SELECT status, count(*) AS n FROM idm_cases GROUP BY status ORDER BY status", vec![])).await.unwrap();
    let got: Vec<(String, i64)> = rows.iter().map(|r| (r.try_get("", "status").unwrap(), r.try_get("", "n").unwrap())).collect();
    let want = [("ActionApproval", 1), ("Closed", 2), ("Dismissed", 1), ("Findings", 1), ("Investigation", 1), ("Reported", 1)];
    assert_eq!(got, want.iter().map(|(s, n)| (s.to_string(), *n)).collect::<Vec<_>>());
    // The admin's saved access is untouched.
    let saved = txn.query_one(st("SELECT permission_overrides::text AS p FROM users WHERE id = $1", vec![id.into()])).await.unwrap().unwrap().try_get::<Option<String>>("", "p").unwrap();
    assert!(saved.as_deref().is_none_or(|p| !p.contains("Infraction")), "{saved:?}");
}
