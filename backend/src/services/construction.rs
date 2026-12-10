//! Construction progress (Phase 26 / B1): phase milestones, the one writer of a project's percentage,
//! the Construction audit trail and project-team access.
//!
//! `recalc` is the only code that computes a construction project's `calculated_progress` (and the cached
//! physical / verified / accepted percentages). On `ProgressMode::Phases` it uses the legacy formula, which
//! the phase milestones reproduce exactly (`shared::construction` tests); on `Activities` the roll-up.

use sea_orm::{ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait, QueryFilter, QueryOrder, Statement};
use serde_json::Value;
use shared::construction::*;
use shared::labels::{displayed_progress, weighted_progress};
use shared::money::Qty;
use shared::{Permission, ProjectPhase, WorkStatus, WorkStream};
use uuid::Uuid;

use crate::convert::{self, enc, try_dec};
use crate::entities::{prelude::*, project_phase, work_item};
use crate::error::{AppError, AppResult};
use crate::state::CurrentUser;

pub(crate) fn st(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

/// One milestone activity per phase (inserted when missing; its name and order follow the phase).
/// Its weight, archive state and recorded work are never touched here. `one`: only the project `$1`.
/// The code is stable whatever the phase order; `PH-` codes are reserved for these (`check_code`).
pub fn sync_sql(one: bool) -> String {
    format!(
        "INSERT INTO cp_activities (work_item_id, phase_id, source, code, name, unit, method, planned_qty_e4, weight_e4, order_index)
         SELECT p.work_item_id, p.id, 'Phase', 'PH-' || upper(left(replace(p.id::text, '-', ''), 8)), p.phase_name, '', 'Milestone', {milestone}, {share}, p.order_index * 1000
         FROM project_phases p {filter}
         ON CONFLICT (phase_id) WHERE source = 'Phase'
         DO UPDATE SET name = EXCLUDED.name, order_index = EXCLUDED.order_index
         WHERE cp_activities.name IS DISTINCT FROM EXCLUDED.name OR cp_activities.order_index IS DISTINCT FROM EXCLUDED.order_index",
        milestone = MILESTONE_QTY.0,
        share = E4,
        filter = if one { "WHERE p.work_item_id = $1" } else { "" },
    )
}

/// The cached percentages of every project still counted by phases (what `recalc` stores for them).
/// `calculated_progress` is left alone: after a restore or sample load it stays exactly as it was.
pub const REFRESH_PHASE_CACHE: &str = "
    UPDATE work_items w SET physical_progress_e4 = s.e4, verified_progress_e4 = s.e4,
           accepted_progress_e4 = CASE WHEN w.status = 'CompletedAndArchived' THEN s.e4 ELSE 0 END
    FROM (SELECT work_item_id, LEAST(COALESCE(SUM(weight_percentage) FILTER (WHERE is_completed), 0), 100)::int * 10000 AS e4
          FROM project_phases GROUP BY work_item_id) s
    WHERE s.work_item_id = w.id AND w.progress_mode = 'Phases'
      AND (w.physical_progress_e4, w.verified_progress_e4, w.accepted_progress_e4)
          IS DISTINCT FROM (s.e4, s.e4, CASE WHEN w.status = 'CompletedAndArchived' THEN s.e4 ELSE 0 END)";

/// After a restore or a sample load: every phase has its milestone and every cached percentage is current.
pub async fn sync_all<C: ConnectionTrait>(db: &C) -> AppResult<()> {
    db.execute_unprepared(&sync_sql(false)).await?;
    db.execute_unprepared(REFRESH_PHASE_CACHE).await?;
    Ok(())
}

/// After a project's phases were written: its milestones follow them.
pub async fn sync_project<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<()> {
    db.execute(st(&sync_sql(true), vec![work_item_id.into()])).await?;
    Ok(())
}

pub fn mode_of(item: &work_item::Model) -> ProgressMode {
    try_dec(&item.progress_mode).unwrap_or_default()
}

pub(crate) async fn phases_of<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<Vec<ProjectPhase>> {
    Ok(ProjectPhases::find()
        .filter(project_phase::Column::WorkItemId.eq(work_item_id))
        .order_by_asc(project_phase::Column::OrderIndex)
        .all(db)
        .await?
        .into_iter()
        .map(convert::phase)
        .collect())
}

/// Recomputes and stores a construction project's percentages; returns the percentage now shown.
/// The single writer of `calculated_progress` for construction projects (sign-off then fixes it at 100).
pub async fn recalc<C: ConnectionTrait>(db: &C, work_item_id: Uuid) -> AppResult<u8> {
    let item = WorkItems::find_by_id(work_item_id).one(db).await?.ok_or_else(|| AppError::not_found("project"))?;
    let phases = phases_of(db, work_item_id).await?;
    let signed_off = item.status == enc(&WorkStatus::CompletedAndArchived);
    let r = match mode_of(&item) {
        ProgressMode::Phases => {
            let done = weighted_progress(&phases).min(100) as i64 * E4;
            Rollup { physical_e4: done, verified_e4: done, accepted_e4: if signed_off { done } else { 0 } }
        }
        ProgressMode::Activities => {
            let acts = activities(db, work_item_id, None).await?;
            rollup(&rollup_input(&phases, &acts)).map_err(|e| AppError::bad(e.to_string()))?
        }
    };
    let shown = displayed_progress(r.shown(), signed_off);
    db.execute(st(
        "UPDATE work_items SET calculated_progress = $2, physical_progress_e4 = $3, verified_progress_e4 = $4, accepted_progress_e4 = $5 WHERE id = $1",
        vec![
            work_item_id.into(),
            (shown as i32).into(),
            (r.physical_e4.clamp(0, FULL_E4) as i32).into(),
            (r.verified_e4.clamp(0, FULL_E4) as i32).into(),
            (r.accepted_e4.clamp(0, FULL_E4) as i32).into(),
        ],
    ))
    .await?;
    Ok(shown)
}

/// The roll-up's input: each phase with its live activities (a finished phase's milestone counts as done).
pub(crate) fn rollup_input(phases: &[ProjectPhase], acts: &[Activity]) -> Vec<RollupPhase> {
    phases
        .iter()
        .map(|p| RollupPhase {
            weight_percentage: p.weight_percentage,
            completed: p.is_completed,
            activities: acts
                .iter()
                .filter(|a| a.phase_id == p.id && !a.archived)
                .map(|a| RollupActivity { method: a.method, weight_e4: a.weight_e4, planned: a.planned, physical: a.physical, verified: a.verified, accepted: a.accepted })
                .collect(),
        })
        .collect()
}

// A take-back of verified work waiting for its own verification doesn't lower the recorded work below the
// verified work (GREATEST); it counts once verified.
const ACTIVITY_SELECT: &str = "
    SELECT a.id, a.work_item_id, a.phase_id, a.code, a.name, a.unit, a.method, a.source, a.planned_qty_e4, a.weight_e4, a.order_index,
           a.version, a.archived_at IS NOT NULL AS archived, p.is_completed AS phase_done,
           GREATEST(COALESCE(SUM(c.qty_e4) FILTER (WHERE c.state <> 'Rejected'), 0),
                    COALESCE(SUM(c.qty_e4) FILTER (WHERE c.state IN ('Verified', 'Accepted')), 0))::bigint AS physical,
           COALESCE(SUM(c.qty_e4) FILTER (WHERE c.state IN ('Verified', 'Accepted')), 0)::bigint AS verified,
           COALESCE(SUM(c.qty_e4) FILTER (WHERE c.state = 'Accepted'), 0)::bigint AS accepted
    FROM cp_activities a JOIN project_phases p ON p.id = a.phase_id LEFT JOIN cp_accomplishments c ON c.activity_id = a.id";

/// A project's activities (or one of them) with cumulative quantities. A finished phase's milestone
/// counts as done, physically and verified (the legacy completion is its criterion).
pub async fn activities<C: ConnectionTrait>(db: &C, work_item_id: Uuid, only: Option<Uuid>) -> AppResult<Vec<Activity>> {
    let (filter, values): (&str, Vec<sea_orm::Value>) = match only {
        Some(id) => ("WHERE a.work_item_id = $1 AND a.id = $2", vec![work_item_id.into(), id.into()]),
        None => ("WHERE a.work_item_id = $1", vec![work_item_id.into()]),
    };
    let rows = db
        .query_all(st(&format!("{ACTIVITY_SELECT} {filter} GROUP BY a.id, p.is_completed ORDER BY a.order_index, upper(a.code)"), values))
        .await?;
    rows.iter()
        .map(|r| {
            let text = |c: &str| r.try_get::<String>("", c);
            let method: ActivityMethod = try_dec(&text("method")?).ok_or_else(|| convert::unreadable("activity"))?;
            let source: ActivitySource = try_dec(&text("source")?).ok_or_else(|| convert::unreadable("activity"))?;
            let planned = Qty(r.try_get("", "planned_qty_e4")?);
            let done = source == ActivitySource::Phase && r.try_get::<bool>("", "phase_done")?;
            let q = |c: &str| -> AppResult<Qty> { Ok(if done { planned } else { Qty(r.try_get("", c)?) }) };
            Ok(Activity {
                id: r.try_get("", "id")?,
                work_item_id: r.try_get("", "work_item_id")?,
                phase_id: r.try_get("", "phase_id")?,
                code: text("code")?,
                name: text("name")?,
                unit: text("unit")?,
                method,
                source,
                planned,
                weight_e4: r.try_get("", "weight_e4")?,
                order_index: r.try_get("", "order_index")?,
                version: r.try_get("", "version")?,
                archived: r.try_get("", "archived")?,
                physical: q("physical")?,
                verified: q("verified")?,
                accepted: Qty(r.try_get("", "accepted")?),
            })
        })
        .collect()
}

/// `GET /api/construction/projects/{id}/activities`
pub async fn plan<C: ConnectionTrait>(db: &C, item: &work_item::Model) -> AppResult<ProjectPlan> {
    let phases = phases_of(db, item.id).await?;
    let acts = activities(db, item.id, None).await?;
    Ok(ProjectPlan {
        work_item_id: item.id,
        version: item.version,
        mode: mode_of(item),
        progress: Rollup {
            physical_e4: item.physical_progress_e4 as i64,
            verified_e4: item.verified_progress_e4 as i64,
            accepted_e4: item.accepted_progress_e4 as i64,
        },
        phases: phases
            .into_iter()
            .map(|p| PhaseActivities {
                phase_id: p.id,
                phase_name: p.phase_name,
                weight_percentage: p.weight_percentage,
                completed: p.is_completed,
                activities: acts.iter().filter(|a| a.phase_id == p.id).cloned().collect(),
            })
            .collect(),
    })
}

/// One row of the append-only Construction audit trail, in the caller's transaction.
#[allow(clippy::too_many_arguments)]
pub async fn audit<C: ConnectionTrait>(
    db: &C,
    actor: Uuid,
    work_item_id: Option<Uuid>,
    entity_type: &str,
    entity_id: Option<Uuid>,
    action: &str,
    summary: String,
    reason: &str,
    before: Option<Value>,
    after: Option<Value>,
) -> AppResult<()> {
    db.execute(st(
        "INSERT INTO cp_audit_events (actor, work_item_id, entity_type, entity_id, action, summary, reason, before, after)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        vec![actor.into(), work_item_id.into(), entity_type.into(), entity_id.into(), action.into(), summary.into(), reason.trim().into(), before.into(), after.into()],
    ))
    .await?;
    Ok(())
}

/// Reaching a construction project's progress records: `ViewConstructionProgress`, the project's
/// workspace and zone, then the team (D7). People who manage projects reach every team; on a project
/// with a team, everyone else needs a role of at least `need`; with no team yet, workspace and zone
/// decide reading and only project managers change anything.
pub async fn require_project<C: ConnectionTrait>(db: &C, user: &CurrentUser, work_item_id: Uuid, need: ProjectRole) -> AppResult<work_item::Model> {
    user.require(Permission::ViewConstructionProgress)?;
    user.require_job(db, work_item_id).await?;
    let item = WorkItems::find_by_id(work_item_id).one(db).await?.ok_or_else(|| AppError::not_found("project"))?;
    if item.stream != enc(&WorkStream::CapitalProject) {
        return Err(AppError::not_found("project"));
    }
    if user.0.can(Permission::ManageProjects) {
        return Ok(item);
    }
    let rows = db.query_all(st("SELECT user_id, role FROM cp_project_members WHERE work_item_id = $1", vec![work_item_id.into()])).await?;
    let mine = rows
        .iter()
        .find(|r| r.try_get::<Uuid>("", "user_id").ok() == Some(user.0.id))
        .and_then(|r| r.try_get::<String>("", "role").ok())
        .and_then(|r| try_dec::<ProjectRole>(&r));
    if reaches(!rows.is_empty(), mine, need) {
        Ok(item)
    } else {
        Err(AppError::forbidden(format!("This needs the {} role (or higher) on this project's team. Ask its project manager.", need.label())))
    }
}

/// The team rule (after the grant, workspace and zone): a member needs `need` or higher; a project
/// without a team is open to read only. The Projects list applies the same function in bulk.
pub fn reaches(has_team: bool, mine: Option<ProjectRole>, need: ProjectRole) -> bool {
    match mine {
        Some(role) => role >= need,
        None => !has_team && need == ProjectRole::Viewer,
    }
}

/// Adds the activities of an active template to a new project whose phases (`phases`: id, name,
/// share, in order) were made from it. The phases must still match the template exactly. The phase
/// milestones stay; the project stays on `ProgressMode::Phases` until it is switched (B3).
pub async fn apply_template<C: ConnectionTrait>(db: &C, user_id: Uuid, work_item_id: Uuid, template_id: Uuid, phases: &[(Uuid, String, u8)]) -> AppResult<()> {
    let head = db
        .query_one(st("SELECT name, version, slug FROM cp_templates WHERE id = $1 AND active", vec![template_id.into()]))
        .await?
        .ok_or_else(|| AppError::bad("That template is no longer offered. Pick another one or none."))?;
    let rows = db
        .query_all(st(
            "SELECT phase_name, phase_weight, code, name, unit, method, planned_qty_e4, weight_e4 FROM cp_template_items WHERE template_id = $1 ORDER BY order_index",
            vec![template_id.into()],
        ))
        .await?;
    let mut items = Vec::new();
    for r in &rows {
        items.push(TemplateItem {
            phase_name: r.try_get("", "phase_name")?,
            phase_weight: r.try_get::<i32>("", "phase_weight")?.clamp(0, 100) as u8,
            code: r.try_get("", "code")?,
            name: r.try_get("", "name")?,
            unit: r.try_get("", "unit")?,
            method: try_dec(&r.try_get::<String>("", "method")?).ok_or_else(|| convert::unreadable("template"))?,
            planned: Qty(r.try_get("", "planned_qty_e4")?),
            weight_e4: r.try_get("", "weight_e4")?,
        });
    }
    let wanted = template_phases(&items);
    let given: Vec<(String, u8)> = phases.iter().map(|(_, n, w)| (n.trim().to_string(), *w)).collect();
    if wanted != given {
        return Err(AppError::bad("The phases no longer match the template. Pick the template again, or start without one."));
    }
    for (i, item) in items.iter().enumerate() {
        let phase = phases.iter().find(|(_, n, _)| n.trim() == item.phase_name.trim()).map(|(id, _, _)| *id).ok_or_else(|| convert::unreadable("template"))?;
        db.execute(st(
            "INSERT INTO cp_activities (work_item_id, phase_id, source, code, name, unit, method, planned_qty_e4, weight_e4, order_index)
             VALUES ($1, $2, 'Plan', $3, $4, $5, $6, $7, $8, $9)",
            vec![
                work_item_id.into(),
                phase.into(),
                item.code.trim().into(),
                item.name.trim().into(),
                item.unit.trim().into(),
                enc(&item.method).into(),
                item.planned.0.into(),
                item.weight_e4.into(),
                (i as i32 + 1).into(),
            ],
        ))
        .await?;
    }
    let name: String = head.try_get("", "name")?;
    let version: i32 = head.try_get("", "version")?;
    let slug: String = head.try_get("", "slug")?;
    audit(db, user_id, Some(work_item_id), "template", Some(template_id), "applied", format!("{name} version {version}"), "", None, Some(serde_json::json!({ "slug": slug, "version": version, "items": items.len() }))).await
}

/// `PH-` codes belong to phase milestones.
pub fn check_code(code: &str) -> AppResult<()> {
    if code.trim().to_ascii_uppercase().starts_with("PH-") {
        return Err(AppError::bad("Codes starting with PH- are kept for the phase milestones. Pick another code."));
    }
    Ok(())
}

#[cfg(test)]
#[path = "construction_tests.rs"]
mod tests;
