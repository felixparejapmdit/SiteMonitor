//! `/api/construction/portfolio`: the Projects page (Phase 27 / B2) in one request: every capital
//! project this person reaches, with the figures a row shows, and their own favourites and saved views.
//! Reach is decided exactly as `services::construction::require_project` decides it for one project
//! (same grant, workspace, zone and team rules), only batched: one query for the rows, one for the teams.

use std::collections::HashMap;

use axum::extract::State;
use axum::routing::{get, put};
use axum::{Json, Router};
use sea_orm::{ConnectionTrait, EntityTrait};
use shared::construction::*;
use shared::{Domain, Permission, WorkStatus, WorkStream};
use uuid::Uuid;

use crate::convert::{enc, try_dec, unreadable};
use crate::entities::spatial_area;
use crate::error::{AppError, AppResult};
use crate::services::construction::{reaches, st};
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new().route("/construction/portfolio", get(portfolio)).route("/construction/portfolio/prefs", put(save_prefs))
}

/// The rows `user` reaches, newest change first.
pub async fn rows<C: ConnectionTrait>(db: &C, user: &CurrentUser) -> AppResult<Vec<PortfolioRow>> {
    let found = db
        .query_all(st(
            "SELECT w.id, w.area_id, w.title, w.category, w.status, w.domain, w.calculated_progress, w.progress_mode,
                    w.physical_progress_e4, w.verified_progress_e4, w.accepted_progress_e4, w.current_target_deadline, w.updated_at,
                    COUNT(p.id)::int AS phases_total, (COUNT(p.id) FILTER (WHERE p.is_completed))::int AS phases_done,
                    (SELECT n.phase_name FROM project_phases n WHERE n.work_item_id = w.id AND NOT n.is_completed
                      ORDER BY n.order_index LIMIT 1) AS current_phase
             FROM work_items w LEFT JOIN project_phases p ON p.work_item_id = w.id
             WHERE w.stream = $1
             GROUP BY w.id
             ORDER BY w.updated_at DESC, w.title",
            vec![enc(&WorkStream::CapitalProject).into()],
        ))
        .await?;
    let zoned = user.0.role.zone_scoped();
    let parents: HashMap<Uuid, Option<Uuid>> =
        if zoned { spatial_area::Entity::find().all(db).await?.into_iter().map(|a| (a.id, a.parent_id)).collect() } else { HashMap::new() };
    let bypass = user.0.can(Permission::ManageProjects);
    // Every team at once: project → my role on it (None: on the team list, but not me).
    let mut teams: HashMap<Uuid, Option<ProjectRole>> = HashMap::new();
    if !bypass {
        for r in db.query_all(st("SELECT work_item_id, user_id, role FROM cp_project_members", vec![])).await? {
            let mine = teams.entry(r.try_get("", "work_item_id")?).or_insert(None);
            if r.try_get::<Uuid>("", "user_id")? == user.0.id {
                *mine = try_dec::<ProjectRole>(&r.try_get::<String>("", "role")?);
            }
        }
    }
    let mut out = Vec::new();
    for r in found {
        let id: Uuid = r.try_get("", "id")?;
        let area_id: Uuid = r.try_get("", "area_id")?;
        let domain = r.try_get::<Option<String>>("", "domain")?.as_deref().and_then(Domain::parse);
        if !user.0.sees_domain(domain) || (zoned && !shared::access::works_in(&user.0, area_id, |z| parents.get(&z).copied().flatten())) {
            continue;
        }
        let role = if bypass { None } else { teams.get(&id).copied().flatten() };
        if !bypass && !reaches(teams.contains_key(&id), role, ProjectRole::Viewer) {
            continue;
        }
        let text = |c: &str| r.try_get::<String>("", c);
        out.push(PortfolioRow {
            id,
            area_id,
            title: text("title")?,
            category: r.try_get::<Option<String>>("", "category")?.as_deref().and_then(try_dec).unwrap_or_default(),
            status: try_dec::<WorkStatus>(&text("status")?).ok_or_else(|| unreadable("project"))?,
            progress: r.try_get::<i32>("", "calculated_progress")?.clamp(0, 100) as u8,
            mode: try_dec(&text("progress_mode")?).unwrap_or_default(),
            physical_e4: r.try_get("", "physical_progress_e4")?,
            verified_e4: r.try_get("", "verified_progress_e4")?,
            accepted_e4: r.try_get("", "accepted_progress_e4")?,
            phases_total: r.try_get::<i32>("", "phases_total")? as u32,
            phases_done: r.try_get::<i32>("", "phases_done")? as u32,
            current_phase: r.try_get("", "current_phase")?,
            deadline: r.try_get("", "current_target_deadline")?,
            updated_at: r.try_get("", "updated_at")?,
            role,
        });
    }
    Ok(out)
}

async fn prefs<C: ConnectionTrait>(db: &C, user_id: Uuid) -> AppResult<PortfolioPrefs> {
    let row = db
        .query_one(st("SELECT to_jsonb(favorites) AS favorites, views, version FROM cp_portfolio_prefs WHERE user_id = $1", vec![user_id.into()]))
        .await?;
    let Some(r) = row else { return Ok(PortfolioPrefs::default()) };
    Ok(PortfolioPrefs {
        favorites: serde_json::from_value(r.try_get("", "favorites")?).map_err(|_| unreadable("favourites"))?,
        // A saved view this version can't read is dropped, not fatal.
        views: serde_json::from_value::<Vec<serde_json::Value>>(r.try_get("", "views")?)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        version: r.try_get("", "version")?,
    })
}

fn require_page(user: &CurrentUser) -> AppResult<()> {
    user.require(Permission::ViewConstructionProgress)?;
    user.require_workspace(Some(Domain::Construction))
}

/// `GET /api/construction/portfolio`.
async fn portfolio(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Portfolio>> {
    require_page(&user)?;
    Ok(Json(Portfolio { rows: rows(&state.db, &user).await?, prefs: prefs(&state.db, user.0.id).await? }))
}

/// `PUT /api/construction/portfolio/prefs`: this account's favourites and saved views, replaced whole.
/// `version` is the one last read (0 before the first save); another device's newer save wins with a 409.
async fn save_prefs(State(state): State<AppState>, user: CurrentUser, Json(req): Json<PortfolioPrefs>) -> AppResult<Json<PortfolioPrefs>> {
    require_page(&user)?;
    let req = check_prefs(req).map_err(AppError::bad)?;
    let favorites = serde_json::to_value(&req.favorites).map_err(|_| AppError::bad("Those favourites can't be saved."))?;
    let views = serde_json::to_value(&req.views).map_err(|_| AppError::bad("Those views can't be saved."))?;
    let saved = state
        .db
        .query_one(st(
            "INSERT INTO cp_portfolio_prefs (user_id, favorites, views)
             VALUES ($1, ARRAY(SELECT jsonb_array_elements_text($2::jsonb)::uuid), $3::jsonb)
             ON CONFLICT (user_id) DO UPDATE SET favorites = EXCLUDED.favorites, views = EXCLUDED.views,
                 version = cp_portfolio_prefs.version + 1, updated_at = now()
             WHERE cp_portfolio_prefs.version = $4
             RETURNING version",
            vec![user.0.id.into(), favorites.into(), views.into(), req.version.into()],
        ))
        .await?;
    if saved.is_none() {
        return Err(AppError::Conflict("Your favourites were changed on another device. Reload and try again.".into()));
    }
    Ok(Json(prefs(&state.db, user.0.id).await?))
}
