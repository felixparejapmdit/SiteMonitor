//! IDM history, repeat monitoring and print payloads (Phase 22).
//!
//! A repeat count is the number of distinct cases in which a person is a respondent with a Confirmed finding, in a case that
//! isn't dismissed, with the incident inside the window (`shared::infractions::counts_toward`). Here it is one aggregate query
//! (`COUNTED`), never a loop per person; a test holds the two against each other. A count never triggers anything but an alert.

use std::collections::{HashMap, HashSet};

use chrono::{NaiveDate, Utc};
use sea_orm::{ConnectionTrait, QueryResult};
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use super::infractions::{audit, counts_for, id_list, load_detail, parsed, snapshot, st, today, who_is, Entry, Who, COUNTED, IN_LIST};
use super::infractions_evidence::transcription_of;
use crate::error::{AppError, AppResult};
use crate::state::CurrentUser;

const ROW: &str = "SELECT c.id AS case_id, c.reference, c.incident_date, g.name AS category, c.severity, c.status, p.id AS person_id, p.role, p.finding_status \
                   FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id JOIN idm_categories g ON g.id = c.category_id";

fn unreadable() -> AppError {
    crate::convert::unreadable("infraction record")
}

/// The person's current details, or the copy kept on their latest tag when they have left the workforce. `None`: nothing known.
async fn identity(db: &impl ConnectionTrait, worker: Uuid) -> AppResult<Option<Who>> {
    if let Some(w) = who_is(db, &HashSet::from([worker])).await?.remove(&worker) {
        return Ok(Some(w));
    }
    let r = db.query_one(st("SELECT person_sealed FROM idm_case_people WHERE worker_id = $1 ORDER BY created_at DESC LIMIT 1", vec![worker.into()])).await?;
    Ok(r.map(|r| snapshot(r.try_get("", "person_sealed").ok())))
}

struct Th {
    id: Uuid,
    label: String,
    window: i64,
    min: i64,
}

async fn active_thresholds(db: &impl ConnectionTrait) -> AppResult<Vec<Th>> {
    db.query_all(st("SELECT id, label, window_days, min_cases FROM idm_thresholds WHERE active ORDER BY window_days, min_cases", vec![]))
        .await?
        .iter()
        .map(|r| Ok(Th { id: r.try_get("", "id")?, label: r.try_get("", "label")?, window: i64::from(r.try_get::<i32>("", "window_days")?), min: i64::from(r.try_get::<i32>("", "min_cases")?) }))
        .collect()
}

fn window_counts(counts: [i64; 4]) -> Vec<WindowCount> {
    WINDOWS.iter().zip(counts).map(|(days, n)| WindowCount { days: *days, confirmed_cases: n }).collect()
}

fn alerts(thresholds: &[Th], counts: [i64; 4]) -> Vec<ThresholdAlert> {
    thresholds
        .iter()
        .filter_map(|t| {
            let n = WINDOWS.iter().position(|w| *w == t.window).map_or(0, |i| counts[i]);
            (n >= t.min).then(|| ThresholdAlert { threshold_id: t.id, label: t.label.clone(), window_days: t.window, min_cases: t.min, count: n })
        })
        .collect()
}

/// One history row per tag, with each person's actions (one query for the page).
async fn history_rows(db: &impl ConnectionTrait, rows: &[QueryResult], today: NaiveDate) -> AppResult<Vec<HistoryRow>> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.try_get("", "person_id")).collect::<Result<_, _>>()?;
    let mut actions: HashMap<Uuid, Vec<ActionBrief>> = HashMap::new();
    for r in db
        .query_all(st(
            &format!("SELECT a.case_person_id, t.name, a.status FROM idm_actions a JOIN idm_action_types t ON t.id = a.action_type_id WHERE a.case_person_id IN ({IN_LIST}) ORDER BY a.proposed_at, a.id"),
            vec![id_list(ids)],
        ))
        .await?
    {
        actions.entry(r.try_get("", "case_person_id")?).or_default().push(ActionBrief { action_type: r.try_get("", "name")?, status: parsed(&r, "status", ActionStatus::parse)? });
    }
    rows.iter()
        .map(|r| {
            let case_id: Uuid = r.try_get("", "case_id")?;
            let finding = r.try_get::<Option<String>>("", "finding_status")?.map(|s| FindingStatus::parse(&s).ok_or_else(unreadable)).transpose()?;
            let (role, case_status, incident_date) = (parsed(r, "role", PersonRole::parse)?, parsed(r, "status", CaseStatus::parse)?, r.try_get("", "incident_date")?);
            Ok(HistoryRow {
                case_id,
                reference: r.try_get("", "reference")?,
                incident_date,
                category: r.try_get("", "category")?,
                severity: parsed(r, "severity", Severity::parse)?,
                case_status,
                role,
                finding,
                actions: actions.remove(&r.try_get::<Uuid>("", "person_id")?).unwrap_or_default(),
                counted: counts_toward(&CountedFinding { case_id, incident_date, role, finding, case_status }, today, 365),
            })
        })
        .collect()
}

/// A person's history, every role, newest incident first. `page: None` is every row (the print). Counts and alerts need ViewRepeatInfractions.
async fn history(db: &impl ConnectionTrait, me: &CurrentUser, worker: Uuid, page: Option<u64>) -> AppResult<PersonHistory> {
    let who = identity(db, worker).await?.ok_or_else(|| AppError::not_found("person"))?;
    let total: i64 = db.query_one(st("SELECT count(*) AS n FROM idm_case_people WHERE worker_id = $1 AND removed_at IS NULL", vec![worker.into()])).await?.ok_or_else(unreadable)?.try_get("", "n")?;
    let page_no = page.map_or(1, |p| p.max(1));
    let limit = if page.is_some() { format!(" LIMIT {PAGE_SIZE} OFFSET {}", (page_no - 1) * PAGE_SIZE) } else { String::new() };
    let rows = db
        .query_all(st(&format!("{ROW} WHERE p.worker_id = $1 AND p.removed_at IS NULL ORDER BY c.incident_date DESC, c.created_at DESC, p.id{limit}"), vec![worker.into()]))
        .await?;
    let now = today();
    let rows = history_rows(db, &rows, now).await?;
    let (counts, alerts) = if me.0.can(Permission::ViewRepeatInfractions) {
        let c = counts_for(db, worker, now).await?;
        (window_counts(c), alerts(&active_thresholds(db).await?, c))
    } else {
        (vec![], vec![])
    };
    Ok(PersonHistory { worker_id: worker, a_number: who.a_number, name: who.name, counts, alerts, rows, total: total as u64, page: page_no, page_size: PAGE_SIZE })
}

/// `GET /infractions/workers/{id}/history?page=` (View).
pub async fn person_history(db: &impl ConnectionTrait, me: &CurrentUser, worker: Uuid, page: Option<u64>) -> AppResult<PersonHistory> {
    me.require(Permission::ViewInfractions)?;
    history(db, me, worker, Some(page.unwrap_or(1))).await
}

fn check_window(days: i64) -> AppResult<i64> {
    if !WINDOWS.contains(&days) {
        return Err(AppError::bad("The window must be 30, 90, 180 or 365 days."));
    }
    Ok(days)
}

/// `GET /infractions/repeat?window=&page=` (ViewRepeatInfractions): people with a confirmed case in the window, most first.
pub async fn repeat_page(db: &impl ConnectionTrait, me: &CurrentUser, window: i64, page: Option<u64>) -> AppResult<RepeatPage> {
    me.require(Permission::ViewRepeatInfractions)?;
    check_window(window)?;
    let (now, page_no) = (today(), page.unwrap_or(1).max(1));
    let bounds: Vec<sea_orm::Value> = vec![window_start(now, window).into(), now.into()];
    let total: i64 = db
        .query_one(st(
            &format!("SELECT count(DISTINCT p.worker_id) AS n FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id WHERE {COUNTED} AND c.incident_date >= $1 AND c.incident_date <= $2"),
            bounds.clone(),
        ))
        .await?
        .ok_or_else(unreadable)?
        .try_get("", "n")?;
    let people = db
        .query_all(st(
            &format!(
                "SELECT p.worker_id, count(DISTINCT p.case_id) AS n, (array_agg(p.person_sealed ORDER BY p.created_at DESC))[1] AS person FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id \
                 WHERE {COUNTED} AND c.incident_date >= $1 AND c.incident_date <= $2 GROUP BY p.worker_id ORDER BY n DESC, p.worker_id LIMIT {PAGE_SIZE} OFFSET {}",
                (page_no - 1) * PAGE_SIZE
            ),
            bounds,
        ))
        .await?;
    let ids: Vec<Uuid> = people.iter().map(|r| r.try_get("", "worker_id")).collect::<Result<_, _>>()?;
    // Every window for the people on the page, in one more query.
    let mut values: Vec<sea_orm::Value> = WINDOWS.iter().map(|d| window_start(now, *d).into()).collect();
    values.push(now.into());
    values.push(id_list(ids.iter().copied()));
    let per_window = db
        .query_all(st(
            &format!(
                "SELECT p.worker_id, count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $1) AS w0, count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $2) AS w1, \
                 count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $3) AS w2, count(DISTINCT p.case_id) FILTER (WHERE c.incident_date >= $4) AS w3 \
                 FROM idm_case_people p JOIN idm_cases c ON c.id = p.case_id WHERE {COUNTED} AND c.incident_date >= $4 AND c.incident_date <= $5 \
                 AND p.worker_id IN (SELECT jsonb_array_elements_text($6::jsonb)::uuid) GROUP BY p.worker_id"
            ),
            values,
        ))
        .await?;
    let mut counts: HashMap<Uuid, [i64; 4]> = HashMap::new();
    for r in &per_window {
        counts.insert(r.try_get("", "worker_id")?, [r.try_get("", "w0")?, r.try_get("", "w1")?, r.try_get("", "w2")?, r.try_get("", "w3")?]);
    }
    let live = who_is(db, &ids.iter().copied().collect()).await?;
    let thresholds = active_thresholds(db).await?;
    let rows = people
        .iter()
        .map(|r| {
            let worker: Uuid = r.try_get("", "worker_id")?;
            let who = live.get(&worker).cloned().unwrap_or_else(|| snapshot(r.try_get("", "person").ok()));
            let c = counts.get(&worker).copied().unwrap_or_default();
            Ok(RepeatRow { worker_id: worker, a_number: who.a_number, name: who.name, counts: window_counts(c), alerts: alerts(&thresholds, c) })
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(RepeatPage { window_days: window, today: now, rows, total: total as u64, page: page_no, page_size: PAGE_SIZE })
}

/// `GET /infractions/repeat/{worker_id}?window=` (ViewRepeatInfractions): exactly the cases the count is made of.
pub async fn repeat_drill(db: &impl ConnectionTrait, me: &CurrentUser, worker: Uuid, window: i64) -> AppResult<RepeatDrill> {
    me.require(Permission::ViewRepeatInfractions)?;
    check_window(window)?;
    let now = today();
    let from = window_start(now, window);
    let rows = db
        .query_all(st(
            &format!("{ROW} WHERE p.worker_id = $1 AND {COUNTED} AND c.incident_date >= $2 AND c.incident_date <= $3 ORDER BY c.incident_date DESC, c.created_at DESC, p.id"),
            vec![worker.into(), from.into(), now.into()],
        ))
        .await?;
    let cases = history_rows(db, &rows, now).await?;
    let who = identity(db, worker).await?.ok_or_else(|| AppError::not_found("person"))?;
    Ok(RepeatDrill { worker_id: worker, name: who.name, window_days: window, from, to: now, count: cases.len() as i64, cases })
}

// ---- print payloads (each is logged) ----

fn printer(me: &CurrentUser) -> (String, chrono::DateTime<Utc>) {
    (me.0.name.clone(), Utc::now())
}

/// `GET /infractions/print/cases/{id}` (Print + View): the case, with statements only for those who may read evidence.
pub async fn print_case(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<CasePrint> {
    me.require(Permission::PrintInfractions)?;
    me.require(Permission::ViewInfractions)?;
    let case = load_detail(db, id, me.0.can(Permission::ViewInfractionEvidence)).await?;
    audit(db, me, Entry { case: Some(id), entity: "case", id: Some(id), action: "printed", summary: format!("Printed the summary of {}", case.reference), reason: "" }).await?;
    let (printed_by, printed_at) = printer(me);
    Ok(CasePrint { case, printed_by, printed_at })
}

/// `GET /infractions/print/workers/{id}` (Print + View): every row of the person's history.
pub async fn print_person(db: &impl ConnectionTrait, me: &CurrentUser, worker: Uuid) -> AppResult<PersonPrint> {
    me.require(Permission::PrintInfractions)?;
    me.require(Permission::ViewInfractions)?;
    let history = history(db, me, worker, None).await?;
    audit(db, me, Entry { case: None, entity: "person", id: Some(worker), action: "printed", summary: "Printed a person's infraction history".into(), reason: "" }).await?;
    let (printed_by, printed_at) = printer(me);
    Ok(PersonPrint { history, printed_by, printed_at })
}

/// `GET /infractions/print/statements/{id}` (Print + evidence): the current transcription; `verified` only when that very revision is.
pub async fn print_statement(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<StatementPrint> {
    me.require(Permission::PrintInfractions)?;
    me.require(Permission::ViewInfractionEvidence)?;
    let transcription = transcription_of(db, id).await?;
    let verified = transcription.status == Some(TranscriptionStatus::Verified) && transcription.verified_revision == Some(transcription.statement.current_revision);
    audit(db, me, Entry { case: Some(transcription.statement.case_id), entity: "statement", id: Some(id), action: "printed", summary: format!("Printed the transcription of \u{201c}{}\u{201d}", transcription.statement.title), reason: "" }).await?;
    let (printed_by, printed_at) = printer(me);
    Ok(StatementPrint { transcription, verified, printed_by, printed_at })
}
