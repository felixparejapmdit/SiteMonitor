//! `/api/construction/*`: construction progress plans, project teams, the audit trail and templates
//! (Phase 26 / B1). Every write checks its permission, the project's workspace, zone and team
//! (`services::construction::require_project`), runs in one transaction with its audit row, and only after
//! the commit are other devices told (a refresh signal, never content). Responses carry no prices (D3).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde_json::json;
use shared::construction::*;
use shared::money::Qty;
use shared::ws::DataScope;
use shared::{Domain, Permission, UserRole};
use uuid::Uuid;

use crate::convert::{enc, try_dec};
use crate::error::{AppError, AppResult};
use crate::services::construction::{self as svc, st};
use crate::state::{AppState, CurrentUser};

/// Plans change the project's percentage (on Activities mode), so the project lists refresh too.
const PLAN: &[DataScope] = &[DataScope::Construction, DataScope::WorkItems];
const TEAM: &[DataScope] = &[DataScope::Construction];
const STALE: &str = "This was changed by someone else. Reload it and try again.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/construction/projects/{id}/activities", get(plan).post(add_activity))
        .route("/construction/projects/{id}/import", post(import_plan))
        .route("/construction/activities/{id}", put(edit_activity))
        .route("/construction/activities/{id}/archive", post(archive_activity))
        .route("/construction/projects/{id}/members", get(members).post(add_member))
        .route("/construction/projects/{id}/members/{user_id}", put(change_member).delete(remove_member))
        .route("/construction/projects/{id}/audit", get(audit_trail))
        .route("/construction/templates", get(templates).post(save_template))
}

fn count(row: Option<sea_orm::QueryResult>) -> AppResult<i64> {
    Ok(row.map(|r| r.try_get::<i64>("", "n")).transpose()?.unwrap_or(0))
}

// ------------------------------------------------------------------ plan

async fn plan(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ProjectPlan>> {
    let item = svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    Ok(Json(svc::plan(&state.db, &item).await?))
}

async fn phase_belongs<C: ConnectionTrait>(db: &C, phase_id: Uuid, work_item_id: Uuid) -> AppResult<()> {
    let found = db.query_one(st("SELECT 1 AS x FROM project_phases WHERE id = $1 AND work_item_id = $2", vec![phase_id.into(), work_item_id.into()])).await?;
    found.map(|_| ()).ok_or_else(|| AppError::bad("That phase isn't part of this project. Reload and try again."))
}

async fn code_taken<C: ConnectionTrait>(db: &C, work_item_id: Uuid, code: &str, except: Option<Uuid>) -> AppResult<bool> {
    let row = db
        .query_one(st(
            "SELECT count(*) AS n FROM cp_activities WHERE work_item_id = $1 AND upper(code) = upper($2) AND id IS DISTINCT FROM $3",
            vec![work_item_id.into(), code.trim().into(), except.into()],
        ))
        .await?;
    Ok(count(row)? > 0)
}

fn snapshot(a: &Activity) -> serde_json::Value {
    json!({ "code": a.code, "name": a.name, "unit": a.unit, "method": a.method, "planned": a.planned, "weight_e4": a.weight_e4, "phase_id": a.phase_id, "archived": a.archived })
}

async fn one_activity<C: ConnectionTrait>(db: &C, work_item_id: Uuid, id: Uuid) -> AppResult<Activity> {
    svc::activities(db, work_item_id, Some(id)).await?.pop().ok_or_else(|| AppError::not_found("activity"))
}

/// The activity, locked, with its project checked (permission first, then workspace, zone and team).
async fn locked_activity<C: ConnectionTrait>(db: &C, user: &CurrentUser, id: Uuid) -> AppResult<Activity> {
    user.require(Permission::ManageConstructionSchedule)?;
    let row = db
        .query_one(st("SELECT work_item_id FROM cp_activities WHERE id = $1 FOR UPDATE", vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("activity"))?;
    let work_item_id: Uuid = row.try_get("", "work_item_id")?;
    svc::require_project(db, user, work_item_id, ProjectRole::Manager).await?;
    one_activity(db, work_item_id, id).await
}

/// `POST /api/construction/projects/{id}/activities`: a new activity under one of the project's phases.
async fn add_activity(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<SaveActivityRequest>) -> AppResult<Json<Activity>> {
    user.require(Permission::ManageConstructionSchedule)?;
    let planned = check_activity_form(&req).map_err(AppError::bad)?;
    svc::check_code(&req.code)?;
    let txn = state.db.begin().await?;
    svc::require_project(&txn, &user, id, ProjectRole::Manager).await?;
    // One plan change per project at a time (codes and order stay consistent).
    txn.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let saved = insert_activity(&txn, user.0.id, id, &req, planned).await?;
    svc::recalc(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(saved))
}

/// Saves one new planned activity (the caller holds the project lock and checked the form): its phase
/// must be the project's and its code unused, as in the form and in an import.
async fn insert_activity<C: ConnectionTrait>(txn: &C, user_id: Uuid, id: Uuid, req: &SaveActivityRequest, planned: Qty) -> AppResult<Activity> {
    phase_belongs(txn, req.phase_id, id).await?;
    if code_taken(txn, id, &req.code, None).await? {
        return Err(AppError::bad(format!("The code {} is already used in this project.", req.code.trim())));
    }
    let row = txn
        .query_one(st(
            "INSERT INTO cp_activities (work_item_id, phase_id, source, code, name, unit, method, planned_qty_e4, weight_e4, order_index)
             VALUES ($1, $2, 'Plan', $3, $4, $5, $6, $7, $8, (SELECT COALESCE(MAX(order_index), 0) + 1 FROM cp_activities WHERE phase_id = $2))
             RETURNING id",
            vec![id.into(), req.phase_id.into(), req.code.trim().into(), req.name.trim().into(), req.unit.trim().into(), enc(&req.method).into(), planned.0.into(), req.weight_e4.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("activity"))?;
    let aid: Uuid = row.try_get("", "id")?;
    let saved = one_activity(txn, id, aid).await?;
    svc::audit(txn, user_id, Some(id), "activity", Some(aid), "created", format!("Added {} {}", saved.code, saved.name), "", None, Some(snapshot(&saved))).await?;
    Ok(saved)
}

/// `POST /api/construction/projects/{id}/import`: a CSV plan, mapped column by column. Every row goes
/// through the same checks and insert as the form, in one transaction under the project lock. A preview
/// (`commit: false`) and an import with any problem roll it all back; otherwise every row is saved.
/// A repeated import is answered once when the client sends `x-idempotency-key`.
async fn import_plan(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ImportPlanRequest>) -> AppResult<Json<ImportPlanReply>> {
    user.require(Permission::ManageConstructionSchedule)?;
    user.limit("plan-import", 20)?;
    let table = shared::csv::parse(&req.csv).map_err(AppError::bad)?;
    if table.len() < 2 {
        return Err(AppError::bad("The file has no rows under its header."));
    }
    let m = &req.mapping;
    let used = [Some(m.phase), Some(m.code), Some(m.name), Some(m.unit), Some(m.planned), Some(m.weight), m.method, m.duration];
    let width = table[0].len();
    if used.iter().flatten().any(|c| *c >= width) {
        return Err(AppError::bad("Map every field to one of the file's columns."));
    }
    let txn = state.db.begin().await?;
    svc::require_project(&txn, &user, id, ProjectRole::Manager).await?;
    txn.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let phases: Vec<(String, Uuid)> = txn
        .query_all(st("SELECT id, phase_name FROM project_phases WHERE work_item_id = $1", vec![id.into()]))
        .await?
        .iter()
        .map(|r| Ok((r.try_get::<String>("", "phase_name")?.trim().to_lowercase(), r.try_get::<Uuid>("", "id")?)))
        .collect::<AppResult<_>>()?;
    let mut rows = Vec::with_capacity(table.len() - 1);
    for (i, cells) in table.iter().enumerate().skip(1) {
        let get = |c: usize| shared::csv::unguard(cells.get(c).map(|s| s.trim()).unwrap_or("")).trim().to_string();
        let (code, name, phase) = (get(m.code), get(m.name), get(m.phase));
        let problem = match import_row(&txn, user.0.id, id, &phases, &get, m).await {
            Ok(()) => None,
            Err(AppError::BadRequest(why) | AppError::Forbidden(why) | AppError::NotFound(why) | AppError::Conflict(why)) => Some(why),
            Err(e) => return Err(e),
        };
        rows.push(ImportRow { row: i + 1, code, name, phase, problem });
    }
    let clean = rows.iter().all(|r| r.problem.is_none());
    if !(req.commit && clean) {
        txn.rollback().await?;
        return Ok(Json(ImportPlanReply { rows, added: 0, committed: false }));
    }
    svc::recalc(&txn, id).await?;
    svc::audit(&txn, user.0.id, Some(id), "plan", None, "imported", format!("Imported {} activities from a CSV file", rows.len()), "", None, None).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    let added = rows.len();
    Ok(Json(ImportPlanReply { rows, added, committed: true }))
}

/// One import row: read with the mapping, checked as the form checks it, then inserted (inside the
/// caller's transaction, so a duplicate code later in the same file is caught too).
async fn import_row<C: ConnectionTrait>(txn: &C, user_id: Uuid, id: Uuid, phases: &[(String, Uuid)], get: &impl Fn(usize) -> String, m: &PlanMapping) -> AppResult<()> {
    let phase = get(m.phase);
    let phase_id = phases.iter().find(|(n, _)| *n == phase.to_lowercase()).map(|p| p.1).ok_or_else(|| AppError::bad(format!("This project has no phase named \u{201c}{phase}\u{201d}.")))?;
    let method = match m.method.map(get).unwrap_or_default().to_lowercase().as_str() {
        "" | "quantity" | "measured" => ActivityMethod::Quantity,
        "milestone" => ActivityMethod::Milestone,
        "manual" => ActivityMethod::Manual,
        other => return Err(AppError::bad(format!("The method \u{201c}{other}\u{201d} isn't Quantity, Milestone or Manual."))),
    };
    let number = |text: String, what: &str| -> AppResult<Qty> {
        if text.is_empty() {
            return Ok(Qty(0));
        }
        Qty::parse_rounded(&text.replace(',', "")).map(|(q, _)| q).map_err(|_| AppError::bad(format!("The {what} \u{201c}{text}\u{201d} isn't a number.")))
    };
    let planned = number(get(m.planned), "planned quantity")?;
    let weight = number(get(m.weight), "weight")?;
    let req = SaveActivityRequest { phase_id, code: get(m.code), name: get(m.name), unit: get(m.unit), method, planned, weight_e4: weight.0, version: None };
    let planned = check_activity_form(&req).map_err(AppError::bad)?;
    svc::check_code(&req.code)?;
    let duration = match m.duration.map(get).filter(|d| !d.is_empty()) {
        None => None,
        Some(d) => match d.parse::<i32>() {
            Ok(n) if (1..=shared::schedule::MAX_DURATION).contains(&n) => Some(n),
            _ => return Err(AppError::bad(format!("A duration is 1 to {} working days.", shared::schedule::MAX_DURATION))),
        },
    };
    let saved = insert_activity(txn, user_id, id, &req, planned).await?;
    if let Some(n) = duration {
        txn.execute(st("UPDATE cp_activities SET duration_days = $2 WHERE id = $1", vec![saved.id.into(), n.into()])).await?;
    }
    Ok(())
}

/// `PUT /api/construction/activities/{id}`: needs the version it was loaded at. A phase milestone keeps
/// its name, code and method (they follow the phase) and only takes a new weight.
async fn edit_activity(State(state): State<AppState>, user: CurrentUser, Path(aid): Path<Uuid>, Json(req): Json<SaveActivityRequest>) -> AppResult<Json<Activity>> {
    let version = req.version.ok_or_else(|| AppError::bad("Reload the plan and try again (the change had no version)."))?;
    let planned = check_activity_form(&req).map_err(AppError::bad)?;
    let txn = state.db.begin().await?;
    let before = locked_activity(&txn, &user, aid).await?;
    if before.version != version {
        return Err(AppError::Conflict(STALE.into()));
    }
    let id = before.work_item_id;
    if before.source == ActivitySource::Phase {
        txn.execute(st("UPDATE cp_activities SET weight_e4 = $2 WHERE id = $1", vec![aid.into(), req.weight_e4.into()])).await?;
    } else {
        svc::check_code(&req.code)?;
        phase_belongs(&txn, req.phase_id, id).await?;
        if code_taken(&txn, id, &req.code, Some(aid)).await? {
            return Err(AppError::bad(format!("The code {} is already used in this project.", req.code.trim())));
        }
        let recorded = count(txn.query_one(st("SELECT count(*) AS n FROM cp_accomplishments WHERE activity_id = $1", vec![aid.into()])).await?)? > 0;
        if recorded && (req.method != before.method || req.phase_id != before.phase_id) {
            return Err(AppError::bad("Work is already recorded on this activity, so its method and phase can't change."));
        }
        if planned.0 < before.physical.0 {
            return Err(AppError::bad("The planned quantity can't be less than what is already recorded."));
        }
        txn.execute(st(
            "UPDATE cp_activities SET phase_id = $2, code = $3, name = $4, unit = $5, method = $6, planned_qty_e4 = $7, weight_e4 = $8 WHERE id = $1",
            vec![aid.into(), req.phase_id.into(), req.code.trim().into(), req.name.trim().into(), req.unit.trim().into(), enc(&req.method).into(), planned.0.into(), req.weight_e4.into()],
        ))
        .await?;
    }
    let saved = one_activity(&txn, id, aid).await?;
    if saved != before {
        svc::audit(&txn, user.0.id, Some(id), "activity", Some(aid), "changed", format!("Changed {} {}", saved.code, saved.name), "", Some(snapshot(&before)), Some(snapshot(&saved))).await?;
        svc::recalc(&txn, id).await?;
    }
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(saved))
}

/// `POST /api/construction/activities/{id}/archive`: takes an activity out of the plan, with a reason.
/// One with recorded work stays (archiving would silently drop verified progress).
async fn archive_activity(State(state): State<AppState>, user: CurrentUser, Path(aid): Path<Uuid>, Json(req): Json<ArchiveActivityRequest>) -> AppResult<Json<Activity>> {
    if req.reason.trim().is_empty() || req.reason.trim().chars().count() > 2_000 {
        return Err(AppError::bad("Say why this activity leaves the plan (up to 2,000 characters)."));
    }
    let txn = state.db.begin().await?;
    let before = locked_activity(&txn, &user, aid).await?;
    if before.version != req.version {
        return Err(AppError::Conflict(STALE.into()));
    }
    if before.archived {
        return Err(AppError::bad("This activity is already out of the plan."));
    }
    if count(txn.query_one(st("SELECT count(*) AS n FROM cp_accomplishments WHERE activity_id = $1 AND state <> 'Rejected'", vec![aid.into()])).await?)? > 0 {
        return Err(AppError::bad("Work is recorded on this activity, so it stays in the plan."));
    }
    txn.execute(st("UPDATE cp_activities SET archived_at = now() WHERE id = $1", vec![aid.into()])).await?;
    let saved = one_activity(&txn, before.work_item_id, aid).await?;
    svc::audit(&txn, user.0.id, Some(before.work_item_id), "activity", Some(aid), "archived", format!("Took {} {} out of the plan", saved.code, saved.name), &req.reason, Some(snapshot(&before)), Some(snapshot(&saved))).await?;
    svc::recalc(&txn, before.work_item_id).await?;
    txn.commit().await?;
    state.hub.changed(PLAN).await;
    Ok(Json(saved))
}

// ------------------------------------------------------------------ team (D7)

async fn team<C: ConnectionTrait>(db: &C, id: Uuid) -> AppResult<Vec<ProjectMember>> {
    let rows = db
        .query_all(st(
            "SELECT m.user_id, u.name, m.role, m.added_at FROM cp_project_members m JOIN users u ON u.id = m.user_id WHERE m.work_item_id = $1 ORDER BY u.name",
            vec![id.into()],
        ))
        .await?;
    rows.iter()
        .map(|r| {
            Ok(ProjectMember {
                user_id: r.try_get("", "user_id")?,
                name: r.try_get("", "name")?,
                role: try_dec(&r.try_get::<String>("", "role")?).ok_or_else(|| crate::convert::unreadable("team member"))?,
                added_at: r.try_get("", "added_at")?,
            })
        })
        .collect()
}

async fn members(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<ProjectMember>>> {
    svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    Ok(Json(team(&state.db, id).await?))
}

/// Who can join a team: an active staff account (never the owner or a Maytungkulin).
async fn joinable<C: ConnectionTrait>(db: &C, user_id: Uuid) -> AppResult<String> {
    let row = db
        .query_one(st("SELECT name, role, is_active FROM users WHERE id = $1", vec![user_id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("account"))?;
    let role: Option<UserRole> = try_dec(&row.try_get::<String>("", "role")?);
    if !row.try_get::<bool>("", "is_active")? || !matches!(role, Some(UserRole::OfficeAdmin | UserRole::OfficeStaff | UserRole::SiteMonitor)) {
        return Err(AppError::bad("Only active staff accounts can join a project team."));
    }
    Ok(row.try_get("", "name")?)
}

async fn team_write<C: ConnectionTrait>(db: &C, user: &CurrentUser, id: Uuid) -> AppResult<()> {
    user.require(Permission::ManageConstructionSchedule)?;
    svc::require_project(db, user, id, ProjectRole::Manager).await?;
    db.execute(st("SELECT 1 FROM work_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    Ok(())
}

/// `POST /api/construction/projects/{id}/members`
async fn add_member(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<AddMemberRequest>) -> AppResult<Json<Vec<ProjectMember>>> {
    let txn = state.db.begin().await?;
    team_write(&txn, &user, id).await?;
    let name = joinable(&txn, req.user_id).await?;
    let added = txn
        .execute(st(
            "INSERT INTO cp_project_members (work_item_id, user_id, role, added_by) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
            vec![id.into(), req.user_id.into(), enc(&req.role).into(), user.0.id.into()],
        ))
        .await?;
    if added.rows_affected() == 0 {
        return Err(AppError::Conflict(format!("{name} is already on this project's team.")));
    }
    svc::audit(&txn, user.0.id, Some(id), "member", Some(req.user_id), "added", format!("Added {name} as {}", req.role.label()), "", None, Some(json!({ "role": req.role }))).await?;
    let list = team(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(TEAM).await;
    Ok(Json(list))
}

/// `PUT /api/construction/projects/{id}/members/{user_id}`: only if the role is still `previous`.
async fn change_member(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, member)): Path<(Uuid, Uuid)>,
    Json(req): Json<ChangeMemberRequest>,
) -> AppResult<Json<Vec<ProjectMember>>> {
    let txn = state.db.begin().await?;
    team_write(&txn, &user, id).await?;
    let changed = txn
        .execute(st(
            "UPDATE cp_project_members SET role = $3 WHERE work_item_id = $1 AND user_id = $2 AND role = $4",
            vec![id.into(), member.into(), enc(&req.role).into(), enc(&req.previous).into()],
        ))
        .await?;
    if changed.rows_affected() == 0 {
        return Err(AppError::Conflict(STALE.into()));
    }
    svc::audit(
        &txn,
        user.0.id,
        Some(id),
        "member",
        Some(member),
        "role changed",
        format!("{} to {}", req.previous.label(), req.role.label()),
        "",
        Some(json!({ "role": req.previous })),
        Some(json!({ "role": req.role })),
    )
    .await?;
    let list = team(&txn, id).await?;
    txn.commit().await?;
    state.hub.changed(TEAM).await;
    Ok(Json(list))
}

/// `DELETE /api/construction/projects/{id}/members/{user_id}`
async fn remove_member(State(state): State<AppState>, user: CurrentUser, Path((id, member)): Path<(Uuid, Uuid)>) -> AppResult<StatusCode> {
    let txn = state.db.begin().await?;
    team_write(&txn, &user, id).await?;
    let gone = txn
        .query_one(st("DELETE FROM cp_project_members WHERE work_item_id = $1 AND user_id = $2 RETURNING role", vec![id.into(), member.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("team member"))?;
    let role: String = gone.try_get("", "role")?;
    svc::audit(&txn, user.0.id, Some(id), "member", Some(member), "removed", "Removed from the team".into(), "", Some(json!({ "role": role })), None).await?;
    txn.commit().await?;
    state.hub.changed(TEAM).await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ audit

async fn audit_trail(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<AuditEvent>>> {
    user.require(Permission::ViewProgressAudit)?;
    svc::require_project(&state.db, &user, id, ProjectRole::Viewer).await?;
    let rows = state
        .db
        .query_all(st(
            "SELECT e.seq, e.at, u.name AS actor_name, e.entity_type, e.entity_id, e.action, e.summary, e.reason
             FROM cp_audit_events e LEFT JOIN users u ON u.id = e.actor WHERE e.work_item_id = $1 ORDER BY e.seq DESC LIMIT 500",
            vec![id.into()],
        ))
        .await?;
    let list = rows
        .iter()
        .map(|r| {
            Ok(AuditEvent {
                seq: r.try_get("", "seq")?,
                at: r.try_get("", "at")?,
                actor_name: r.try_get("", "actor_name")?,
                entity_type: r.try_get("", "entity_type")?,
                entity_id: r.try_get("", "entity_id")?,
                action: r.try_get("", "action")?,
                summary: r.try_get("", "summary")?,
                reason: r.try_get("", "reason")?,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(Json(list))
}

// ------------------------------------------------------------------ templates

async fn template_list<C: ConnectionTrait>(db: &C, only: Option<Uuid>) -> AppResult<Vec<Template>> {
    let heads = db
        .query_all(st(
            "SELECT id, slug, version, name, category, active FROM cp_templates WHERE ($1::uuid IS NULL AND active) OR id = $1 ORDER BY name, version DESC",
            vec![only.into()],
        ))
        .await?;
    let mut out = Vec::new();
    for h in &heads {
        let id: Uuid = h.try_get("", "id")?;
        let items = db
            .query_all(st(
                "SELECT phase_name, phase_weight, code, name, unit, method, planned_qty_e4, weight_e4 FROM cp_template_items WHERE template_id = $1 ORDER BY order_index",
                vec![id.into()],
            ))
            .await?
            .iter()
            .map(|r| {
                Ok(TemplateItem {
                    phase_name: r.try_get("", "phase_name")?,
                    phase_weight: r.try_get::<i32>("", "phase_weight")?.clamp(0, 100) as u8,
                    code: r.try_get("", "code")?,
                    name: r.try_get("", "name")?,
                    unit: r.try_get("", "unit")?,
                    method: try_dec(&r.try_get::<String>("", "method")?).ok_or_else(|| crate::convert::unreadable("template"))?,
                    planned: shared::money::Qty(r.try_get("", "planned_qty_e4")?),
                    weight_e4: r.try_get("", "weight_e4")?,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        out.push(Template {
            id,
            slug: h.try_get("", "slug")?,
            version: h.try_get("", "version")?,
            name: h.try_get("", "name")?,
            category: try_dec(&h.try_get::<String>("", "category")?).ok_or_else(|| crate::convert::unreadable("template"))?,
            active: h.try_get("", "active")?,
            items,
        });
    }
    Ok(out)
}

/// `GET /api/construction/templates`: the current version of each template.
async fn templates(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Template>>> {
    user.require(Permission::ViewConstructionProgress)?;
    user.require_workspace(Some(Domain::Construction))?;
    Ok(Json(template_list(&state.db, None).await?))
}

/// `POST /api/construction/templates`: a new template, or the next version of one (the older version
/// stops being offered; projects made from it keep their own copy).
async fn save_template(State(state): State<AppState>, user: CurrentUser, Json(req): Json<SaveTemplateRequest>) -> AppResult<Json<Template>> {
    user.require(Permission::ManageConstructionSchedule)?;
    user.require_workspace(Some(Domain::Construction))?;
    check_template(&req).map_err(AppError::bad)?;
    if req.items.iter().any(|i| svc::check_code(&i.code).is_err()) {
        return Err(AppError::bad("Codes starting with PH- are kept for the phase milestones. Pick other codes."));
    }
    let slug = req.slug.trim();
    let txn = state.db.begin().await?;
    // One save per key at a time, so two saves can't both become the same version.
    txn.execute(st("SELECT pg_advisory_xact_lock(hashtext('cp_templates:' || $1))", vec![slug.into()])).await?;
    let next = txn
        .query_one(st("SELECT COALESCE(MAX(version), 0) + 1 AS v FROM cp_templates WHERE slug = $1", vec![slug.into()]))
        .await?
        .map(|r| r.try_get::<i32>("", "v"))
        .transpose()?
        .unwrap_or(1);
    txn.execute(st("UPDATE cp_templates SET active = false WHERE slug = $1 AND active", vec![slug.into()])).await?;
    let id: Uuid = txn
        .query_one(st(
            "INSERT INTO cp_templates (slug, version, name, category, created_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            vec![slug.into(), next.into(), req.name.trim().into(), enc(&req.category).into(), user.0.id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("template"))?
        .try_get("", "id")?;
    for (i, item) in req.items.iter().enumerate() {
        let planned = match item.method {
            ActivityMethod::Quantity => item.planned,
            ActivityMethod::Milestone => MILESTONE_QTY,
            ActivityMethod::Manual => MANUAL_QTY,
        };
        txn.execute(st(
            "INSERT INTO cp_template_items (template_id, order_index, phase_name, phase_weight, code, name, unit, method, planned_qty_e4, weight_e4)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            vec![
                id.into(),
                (i as i32 + 1).into(),
                item.phase_name.trim().into(),
                (item.phase_weight as i32).into(),
                item.code.trim().into(),
                item.name.trim().into(),
                item.unit.trim().into(),
                enc(&item.method).into(),
                planned.0.into(),
                item.weight_e4.into(),
            ],
        ))
        .await?;
    }
    svc::audit(&txn, user.0.id, None, "template", Some(id), "saved", format!("{} version {next}", req.name.trim()), "", None, Some(json!({ "slug": slug, "version": next, "items": req.items.len() }))).await?;
    let saved = template_list(&txn, Some(id)).await?.pop().ok_or_else(|| AppError::not_found("template"))?;
    txn.commit().await?;
    state.hub.changed(TEAM).await;
    Ok(Json(saved))
}
