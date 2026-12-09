//! Phase 2: encoding returned SM-F01 checklists exactly as written.
//!
//! One encoding per form; a draft can be saved and saved again (idempotent);
//! submitting records each defect on a concern (a new one, or an existing one
//! a person confirmed as the same problem) in the same transaction. A reviewer
//! accepts it or returns it for correction; a correction is a new revision
//! and the original stays with its reason. A blank item is never taken as OK.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, Local, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::{Deserialize, Serialize};
use serde_json::json;
use shared::maintenance::*;
use shared::Permission;
use uuid::Uuid;

use super::concerns::{concern_for, create_concern, event};
use super::foundation::READERS;
use super::{exists, insert, need, need_any, notify, row, rows, st, text_of, update, Scope};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/inspections", get(list))
        .route("/maintenance/inspections/encode", post(encode))
        .route("/maintenance/inspections/form/{form_id}", get(for_form))
        .route("/maintenance/inspections/{id}", get(sheet))
        .route("/maintenance/inspections/{id}/submit", post(submit))
        .route("/maintenance/inspections/{id}/review", post(review))
}

async fn template(db: &impl ConnectionTrait, id: Uuid) -> AppResult<ChecklistTemplate> {
    row(db, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE id = $1", vec![id.into()]).await?.ok_or_else(|| AppError::not_found("checklist"))
}

async fn form(db: &impl ConnectionTrait, scope: &Scope, id: Uuid, lock: bool) -> AppResult<PaperForm> {
    let sql = if lock { "SELECT to_jsonb(x) AS j FROM maint_forms x WHERE id = $1 FOR UPDATE" } else { "SELECT to_jsonb(x) AS j FROM maint_forms x WHERE id = $1" };
    row::<PaperForm>(db, sql, vec![id.into()]).await?.filter(|f| scope.sees(f.area_id)).ok_or_else(|| AppError::not_found("form"))
}

async fn inspection(db: &impl ConnectionTrait, scope: &Scope, id: Uuid, lock: bool) -> AppResult<Inspection> {
    let sql = if lock { "SELECT to_jsonb(x) AS j FROM maint_inspections x WHERE id = $1 FOR UPDATE" } else { "SELECT to_jsonb(x) AS j FROM maint_inspections x WHERE id = $1" };
    row::<Inspection>(db, sql, vec![id.into()]).await?.filter(|i| scope.sees(i.area_id)).ok_or_else(|| AppError::not_found("inspection"))
}

async fn answers(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Vec<InspectionAnswer>> {
    rows(db, "SELECT to_jsonb(x) AS j FROM maint_inspection_answers x WHERE inspection_id = $1", vec![id.into()]).await
}

async fn build_sheet(db: &impl ConnectionTrait, scope: &Scope, i: Inspection) -> AppResult<InspectionSheet> {
    let t = template(db, i.template_id).await?;
    let f = form(db, scope, i.form_id, false).await?;
    let saved = answers(db, i.id).await?;
    let by_key: HashMap<&str, &InspectionAnswer> = saved.iter().map(|a| (a.item_key.as_str(), a)).collect();
    let mut list = vec![];
    let mut blanks = vec![];
    for item in &t.items {
        match by_key.get(item.key.as_str()) {
            Some(a) => list.push(AnswerInput {
                item_key: a.item_key.clone(),
                result: Some(a.result),
                reason: a.reason.clone(),
                observation: a.observation.clone(),
                location_detail: a.location_detail.clone(),
                asset_id: a.asset_id,
                f02_ref: a.f02_ref.clone(),
                link_issue: a.issue_id,
                priority: a.new_priority,
            }),
            None => blanks.push(item.label.clone()),
        }
    }
    Ok(InspectionSheet { area_label: scope.label(i.area_id), serial: f.serial, inspection: i, answers: list, template: t, blanks })
}

#[derive(Deserialize, Default)]
struct ListQuery {
    status: Option<InspectionStatus>,
    /// Only each form's latest revision that still needs encoding (a draft,
    /// or a return for correction not yet corrected): the page's "To encode".
    #[serde(default)]
    pending: bool,
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<InspectionRow>>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(list_rows(&state.db, &scope, &q, 1000).await?))
}

async fn list_rows(db: &impl ConnectionTrait, scope: &Scope, q: &ListQuery, cap: i64) -> AppResult<Vec<InspectionRow>> {
    #[derive(Deserialize)]
    struct Counted {
        inspection: Inspection,
        serial: String,
        items: i64,
        answers: i64,
        defects: i64,
    }
    // One query: the status, "pending" and the person's zones before the cap,
    // then each encoding's serial and answer counts (blanks: template items not answered).
    let found: Vec<Counted> = rows(
        db,
        "SELECT jsonb_build_object('inspection', to_jsonb(x), 'serial', COALESCE(f.serial, ''), 'items', COALESCE(jsonb_array_length(t.items), 0), \
           'answers', COALESCE(n.answers, 0), 'defects', COALESCE(n.defects, 0)) AS j \
         FROM maint_inspections x LEFT JOIN maint_forms f ON f.id = x.form_id LEFT JOIN maint_templates t ON t.id = x.template_id \
         LEFT JOIN LATERAL (SELECT count(*) AS answers, count(*) FILTER (WHERE a.result = 'Defect') AS defects \
                            FROM maint_inspection_answers a WHERE a.inspection_id = x.id) n ON TRUE \
         WHERE ($1::text IS NULL OR x.status = $1) AND ($2::jsonb IS NULL OR x.area_id IN (SELECT jsonb_array_elements_text($2::jsonb)::uuid)) \
         AND (NOT $3 OR (x.status IN ('Draft', 'ReturnedForCorrection') AND NOT EXISTS (SELECT 1 FROM maint_inspections s WHERE s.supersedes = x.id))) \
         ORDER BY x.encoded_at DESC, x.id DESC LIMIT $4",
        vec![text_of(q.status), scope.sql(), q.pending.into(), cap.into()],
    )
    .await?;
    Ok(found
        .into_iter()
        .map(|c| InspectionRow { serial: c.serial, area_label: scope.label(c.inspection.area_id), defects: c.defects, blanks: c.items - c.answers, inspection: c.inspection })
        .collect())
}

async fn sheet(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<InspectionSheet>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let i = inspection(&state.db, &scope, id, false).await?;
    Ok(Json(build_sheet(&state.db, &scope, i).await?))
}

#[derive(Serialize)]
struct ForForm {
    form: PaperForm,
    template: ChecklistTemplate,
    area_label: String,
    /// The latest encoding of this form, if any.
    sheet: Option<InspectionSheet>,
}

/// What the encoder needs to open a returned form.
async fn for_form(State(state): State<AppState>, user: CurrentUser, Path(form_id): Path<Uuid>) -> AppResult<Json<ForForm>> {
    need_any(&user, READERS)?;
    let scope = Scope::load(&state.db, &user).await?;
    let f = form(&state.db, &scope, form_id, false).await?;
    let t = template(&state.db, f.template_id).await?;
    let latest: Option<Inspection> =
        row(&state.db, "SELECT to_jsonb(x) AS j FROM maint_inspections x WHERE form_id = $1 ORDER BY revision DESC LIMIT 1", vec![form_id.into()]).await?;
    let sheet = match latest {
        Some(i) => Some(build_sheet(&state.db, &scope, i).await?),
        None => None,
    };
    Ok(Json(ForForm { area_label: scope.label(f.area_id), form: f, template: t, sheet }))
}

/// Saves the encoding of a returned form as a draft. Saving the same form
/// again updates its draft; after a return for correction it starts a new
/// revision that supersedes the old one (which is kept).
async fn encode(State(state): State<AppState>, user: CurrentUser, Json(req): Json<SaveInspection>) -> AppResult<Json<InspectionSheet>> {
    need(&user, Permission::EncodeInspections)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let f = form(&txn, &scope, req.form_id, true).await?;
    if !matches!(f.status, FormStatus::Returned | FormStatus::Encoded) {
        return Err(AppError::bad("Record the form as returned to the office before encoding it."));
    }
    let t = template(&txn, f.template_id).await?;
    let keys: HashMap<&str, &TemplateItem> = t.items.iter().map(|i| (i.key.as_str(), i)).collect();
    let mut seen = HashSet::new();
    for a in &req.answers {
        let Some(item) = keys.get(a.item_key.as_str()) else {
            return Err(AppError::bad(format!("\u{201c}{}\u{201d} isn't on this form's checklist (version {}).", a.item_key, t.version)));
        };
        if !seen.insert(a.item_key.as_str()) {
            return Err(AppError::bad("The same checklist line appears twice."));
        }
        check_answer(a).map_err(|e| AppError::bad(format!("{}: {e}", item.label)))?;
    }
    if let Some(w) = req.inspector_worker_id {
        if !exists(&txn, "workers", w).await? {
            return Err(AppError::bad("Pick the inspector from Personnel, or type the name as written."));
        }
    }
    let now = Utc::now();
    if [req.started_at, req.ended_at].iter().flatten().any(|t| *t > now + Duration::minutes(5)) {
        return Err(AppError::bad("Inspection times can't be in the future."));
    }
    if let (Some(s), Some(e)) = (req.started_at, req.ended_at) {
        if e < s {
            return Err(AppError::bad("The inspection can't end before it starts."));
        }
    }
    let latest: Option<Inspection> =
        row(&txn, "SELECT to_jsonb(x) AS j FROM maint_inspections x WHERE form_id = $1 ORDER BY revision DESC LIMIT 1 FOR UPDATE", vec![f.id.into()]).await?;
    let late = matches!((f.returned_at, f.due_on), (Some(at), Some(due)) if at.with_timezone(&Local).date_naive() > due);
    let mut i = match latest {
        Some(i) if i.status == InspectionStatus::Draft => {
            if i.version != req.version {
                return Err(AppError::Conflict("This draft was changed by someone else. Reload it and try again.".into()));
            }
            i
        }
        Some(i) if i.status == InspectionStatus::ReturnedForCorrection => Inspection {
            id: Uuid::new_v4(),
            revision: i.revision + 1,
            supersedes: Some(i.id),
            status: InspectionStatus::Draft,
            version: -1,
            submitted_at: None,
            reviewed_by: None,
            reviewed_at: None,
            correction_reason: String::new(),
            ..i
        },
        Some(_) => return Err(AppError::Conflict("This form is already submitted. A reviewer can return it for correction.".into())),
        None => Inspection {
            id: Uuid::new_v4(),
            form_id: f.id,
            occurrence_id: f.occurrence_id,
            area_id: f.area_id,
            template_id: f.template_id,
            revision: 1,
            supersedes: None,
            status: InspectionStatus::Draft,
            inspector_worker_id: None,
            inspector_name: String::new(),
            reviewer_name: String::new(),
            started_at: None,
            ended_at: None,
            received_at: f.returned_at,
            late,
            encoded_by: Some(user.0.id),
            encoded_at: now,
            submitted_at: None,
            reviewed_by: None,
            reviewed_at: None,
            correction_reason: String::new(),
            encoders: vec![],
            version: -1,
        },
    };
    i.inspector_worker_id = req.inspector_worker_id;
    i.inspector_name = req.inspector_name.trim().into();
    i.reviewer_name = req.reviewer_name.trim().into();
    i.started_at = req.started_at;
    i.ended_at = req.ended_at;
    i.encoded_by = Some(user.0.id);
    i.encoded_at = now;
    if !i.encoders.contains(&user.0.id) {
        i.encoders.push(user.0.id);
    }
    if i.version < 0 {
        // Starts at 1: a second encoder who never saw this draft sends 0 and gets a conflict.
        i.version = 1;
        insert(&txn, "maint_inspections", &i).await?;
    } else {
        let expect = i.version;
        i.version += 1;
        update(&txn, "maint_inspections", &i, Some(expect)).await?;
        txn.execute(st("DELETE FROM maint_inspection_answers WHERE inspection_id = $1", vec![i.id.into()])).await?;
    }
    for a in req.answers.iter().filter(|a| a.result.is_some()) {
        let row = InspectionAnswer {
            inspection_id: i.id,
            item_key: a.item_key.clone(),
            result: a.result.unwrap_or(Answer::Ok),
            reason: a.reason.trim().into(),
            observation: a.observation.trim().into(),
            location_detail: a.location_detail.trim().into(),
            asset_id: a.asset_id,
            f02_ref: a.f02_ref.trim().to_uppercase(),
            issue_id: if a.result == Some(Answer::Defect) { a.link_issue } else { None },
            new_priority: if a.result == Some(Answer::Defect) { a.priority } else { None },
        };
        insert(&txn, "maint_inspection_answers", &row).await?;
    }
    let out = build_sheet(&txn, &scope, i).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
struct Versioned {
    #[serde(default)]
    version: i32,
}

/// Submits the encoding: the inspector and the actual start time are required,
/// and every defect is recorded on a concern in the same transaction (a
/// linked existing one, the concern of the same SM-F02 slip, or a new one).
async fn submit(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<Versioned>) -> AppResult<Json<InspectionSheet>> {
    need(&user, Permission::EncodeInspections)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut i = inspection(&txn, &scope, id, true).await?;
    if i.status != InspectionStatus::Draft {
        return Err(AppError::Conflict("Only a draft can be submitted.".into()));
    }
    if i.version != req.version {
        return Err(AppError::Conflict("This draft was changed by someone else. Reload it and try again.".into()));
    }
    if i.inspector_worker_id.is_none() && i.inspector_name.trim().is_empty() {
        return Err(AppError::bad("Record who inspected (as written on the form)."));
    }
    if i.started_at.is_none() {
        return Err(AppError::bad("Record the actual start time written on the form."));
    }
    let t = template(&txn, i.template_id).await?;
    let labels: HashMap<&str, &str> = t.items.iter().map(|x| (x.key.as_str(), x.label.as_str())).collect();
    let saved = answers(&txn, i.id).await?;
    if saved.is_empty() {
        return Err(AppError::bad("Nothing is encoded yet. A form with every line blank can be marked missing instead."));
    }
    for a in saved.iter().filter(|a| a.result == Answer::Defect) {
        // A serial on the line must name a live concern the encoder can see, whether or not one was picked.
        let slip: Option<Uuid> = if a.f02_ref.is_empty() {
            None
        } else {
            txn.query_one(st("SELECT issue_id FROM maint_concern_details WHERE f02_serial = $1", vec![a.f02_ref.clone().into()]))
                .await?
                .and_then(|r| r.try_get::<Uuid>("", "issue_id").ok())
        };
        if let Some(id) = slip {
            let c = concern_for(&txn, &scope, id)
                .await
                .map_err(|_| AppError::bad(format!("Concern slip {} belongs to a zone outside yours. Check the serial written on the form.", a.f02_ref)))?;
            if !c.detail.status.is_active() {
                return Err(AppError::bad(format!("Concern slip {} is already closed. Write a new slip for a new problem.", a.f02_ref)));
            }
            if a.issue_id.is_some_and(|picked| picked != id) {
                return Err(AppError::bad(format!("Concern slip {} is a different concern from the one picked. Pick that one, or check the serial written on the form.", a.f02_ref)));
            }
        }
        let issue = match a.issue_id {
            Some(existing) => {
                let c = concern_for(&txn, &scope, existing).await.map_err(|_| AppError::bad("A linked concern no longer exists. Pick it again."))?;
                if !c.detail.status.is_active() {
                    return Err(AppError::bad(format!("Concern \u{201c}{}\u{201d} is closed. Create a new one for a new problem.", c.title)));
                }
                existing
            }
            None => {
                match slip {
                    Some(id) => id,
                    None => {
                        let label = labels.get(a.item_key.as_str()).copied().unwrap_or(&a.item_key);
                        let title: String = format!("{label}: {}", a.observation).chars().take(200).collect();
                        let req = NewConcern {
                            area_id: Some(i.area_id),
                            title,
                            description: a.observation.clone(),
                            priority: Some(a.new_priority.unwrap_or(Priority::P3)),
                            category: label.to_string(),
                            location_detail: a.location_detail.clone(),
                            asset_id: a.asset_id,
                            reporter_worker_id: i.inspector_worker_id,
                            reporter_name: i.inspector_name.clone(),
                            discovered_at: i.started_at,
                            f02_serial: a.f02_ref.clone(),
                            received_at: i.received_at,
                            ..Default::default()
                        };
                        create_concern(&txn, &scope, &req, Some(i.id), user.0.id).await?
                    }
                }
            }
        };
        txn.execute(st("UPDATE maint_inspection_answers SET issue_id = $3 WHERE inspection_id = $1 AND item_key = $2", vec![i.id.into(), a.item_key.clone().into(), issue.into()]))
            .await?;
        event(&txn, issue, "observation", json!({ "inspection_id": i.id, "item_key": a.item_key, "observation": a.observation }), "", user.0.id).await?;
    }
    let expect = i.version;
    if !i.encoders.contains(&user.0.id) {
        i.encoders.push(user.0.id);
    }
    i.status = InspectionStatus::Submitted;
    i.submitted_at = Some(Utc::now());
    i.version += 1;
    update(&txn, "maint_inspections", &i, Some(expect)).await?;
    txn.execute(st("UPDATE maint_forms SET status = 'Encoded' WHERE id = $1", vec![i.form_id.into()])).await?;
    txn.execute(st("INSERT INTO maint_form_events (id, form_id, kind, reason, actor, at) VALUES ($1, $2, 'encoded', '', $3, now())", vec![Uuid::new_v4().into(), i.form_id.into(), user.0.id.into()]))
        .await?;
    if let Some(o) = i.occurrence_id {
        txn.execute(st("UPDATE maint_occurrences SET status = 'Encoded' WHERE id = $1", vec![o.into()])).await?;
    }
    let out = build_sheet(&txn, &scope, i).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct ReviewRequest {
    accept: bool,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    version: i32,
}

/// A reviewer accepts the encoding or returns it for correction (with the
/// reason). Nobody reviews their own encoding.
async fn review(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReviewRequest>) -> AppResult<Json<InspectionSheet>> {
    need(&user, Permission::ReviewInspections)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let mut i = inspection(&txn, &scope, id, true).await?;
    if i.status != InspectionStatus::Submitted {
        return Err(AppError::Conflict("Only a submitted inspection can be reviewed.".into()));
    }
    if i.version != req.version {
        return Err(AppError::Conflict("This inspection was changed by someone else. Reload it and try again.".into()));
    }
    if i.encoded_by == Some(user.0.id) || i.encoders.contains(&user.0.id) {
        return Err(AppError::forbidden("You encoded this one. Another reviewer has to check it."));
    }
    if !req.accept && req.reason.trim().is_empty() {
        return Err(AppError::bad("Say what needs correcting."));
    }
    let expect = i.version;
    i.status = if req.accept { InspectionStatus::Accepted } else { InspectionStatus::ReturnedForCorrection };
    i.correction_reason = if req.accept { String::new() } else { req.reason.trim().into() };
    i.reviewed_by = Some(user.0.id);
    i.reviewed_at = Some(Utc::now());
    i.version += 1;
    update(&txn, "maint_inspections", &i, Some(expect)).await?;
    let out = build_sheet(&txn, &scope, i).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "To encode" and "Review" apply in SQL before the cap: an old draft or an
    /// uncorrected return is still found, a corrected return is not.
    #[tokio::test]
    async fn pending_and_submitted_apply_before_the_cap() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (area, template) = (Uuid::new_v4(), Uuid::new_v4());
        let forms: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
        let (corrected, resubmitted, returned, draft, accepted) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let form_rows: Vec<String> = forms.iter().map(|f| format!("('{f}', 'TEST-{f}', 'SM-F01', '{template}', '{area}', 'Encoded', now())")).collect();
        txn.execute_unprepared(&format!(
            "INSERT INTO maint_templates (id, slug, form_code, name, version, status) VALUES ('{template}', 'test-{template}', 'SM-F01', 'Test', 1, 'Published');
             INSERT INTO maint_forms (id, serial, form_code, template_id, area_id, status, issued_at) VALUES {};
             INSERT INTO maint_inspections (id, form_id, area_id, template_id, revision, supersedes, status, encoded_at) VALUES
                 ('{corrected}', '{f0}', '{area}', '{template}', 1, NULL, 'ReturnedForCorrection', now() - interval '90 days'),
                 ('{resubmitted}', '{f0}', '{area}', '{template}', 2, '{corrected}', 'Submitted', now() - interval '80 days'),
                 ('{returned}', '{f1}', '{area}', '{template}', 1, NULL, 'ReturnedForCorrection', now() - interval '70 days'),
                 ('{draft}', '{f2}', '{area}', '{template}', 1, NULL, 'Draft', now() - interval '60 days'),
                 ('{accepted}', '{f3}', '{area}', '{template}', 1, NULL, 'Accepted', now());",
            form_rows.join(", "),
            f0 = forms[0],
            f1 = forms[1],
            f2 = forms[2],
            f3 = forms[3],
        ))
        .await
        .unwrap();
        let scope = Scope { areas: vec![], allowed: Some([area].into()) };
        let ids = |list: Vec<InspectionRow>| list.into_iter().map(|r| r.inspection.id).collect::<Vec<_>>();
        let pending = ListQuery { pending: true, ..Default::default() };
        assert_eq!(ids(list_rows(&txn, &scope, &ListQuery::default(), 1).await.unwrap()), vec![accepted], "the cap keeps the newest");
        assert_eq!(ids(list_rows(&txn, &scope, &pending, 1000).await.unwrap()), vec![draft, returned], "a corrected return isn't pending");
        assert_eq!(ids(list_rows(&txn, &scope, &pending, 1).await.unwrap()), vec![draft], "pending applies before the cap");
        let submitted = ListQuery { status: Some(InspectionStatus::Submitted), ..Default::default() };
        assert_eq!(ids(list_rows(&txn, &scope, &submitted, 1).await.unwrap()), vec![resubmitted], "a status applies before the cap");
        txn.rollback().await.unwrap();
    }
}
