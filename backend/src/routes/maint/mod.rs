//! Maintenance workspace API (internal; staff only).
//!
//! Every read and write checks the access matrix *and* the person's zones on
//! the server (Site Monitors see only their assigned zones and what is inside
//! them). The owner never holds maintenance permissions (see
//! `AccessOverrides::effective`) and `need` refuses the owner again.

use std::collections::{HashMap, HashSet};

use axum::Router;
use chrono::{Local, NaiveDate};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use shared::access::works_in;
use shared::ws::DataScope;
use shared::{Permission, SpatialArea, UserRole};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::{all_areas, workforce_zones};
use crate::state::{AppState, CurrentUser};

pub mod alerts;
pub mod classification;
pub mod concerns;
pub mod consolidation;
pub mod foundation;
pub mod incidents;
pub mod inspections;
pub mod assets;
pub mod residential;
pub mod residential_access;
pub mod residential_assets;
pub mod residential_orders;
pub mod residential_replace;
pub mod residential_reports;
pub mod residential_watch;
pub mod residential_work;
pub mod work;

pub fn routes() -> Router<AppState> {
    foundation::routes().merge(concerns::routes()).merge(inspections::routes()).merge(work::routes()).merge(assets::routes()).merge(incidents::routes()).merge(alerts::routes()).merge(consolidation::routes()).merge(classification::routes()).merge(residential::routes()).merge(residential_work::routes()).merge(residential_watch::routes()).merge(residential_reports::routes()).merge(residential_orders::routes()).merge(residential_assets::routes()).merge(residential_access::routes()).merge(residential_replace::routes())
}

// ------------------------------------------------------------------ SQL helpers

pub(crate) fn st(sql: &str, v: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, v)
}

pub(crate) fn internal(e: impl std::fmt::Display) -> AppError {
    AppError::Internal(anyhow::anyhow!("{e}"))
}

/// Rows of `SELECT to_jsonb(x) AS j …` as typed records.
pub(crate) async fn rows<T: DeserializeOwned>(db: &impl ConnectionTrait, sql: &str, v: Vec<sea_orm::Value>) -> AppResult<Vec<T>> {
    let mut out = vec![];
    for r in db.query_all(st(sql, v)).await? {
        let j: Value = r.try_get("", "j")?;
        out.push(serde_json::from_value(j).map_err(internal)?);
    }
    Ok(out)
}

pub(crate) async fn row<T: DeserializeOwned>(db: &impl ConnectionTrait, sql: &str, v: Vec<sea_orm::Value>) -> AppResult<Option<T>> {
    Ok(rows(db, sql, v).await?.into_iter().next())
}

/// A status filter as the text the database stores (the enum's serde name), or NULL.
pub(crate) fn text_of<T: Serialize>(v: Option<T>) -> sea_orm::Value {
    v.and_then(|v| serde_json::to_value(v).ok()).and_then(|v| v.as_str().map(str::to_owned)).into()
}

pub(crate) async fn count(db: &impl ConnectionTrait, sql: &str, v: Vec<sea_orm::Value>) -> AppResult<i64> {
    Ok(match db.query_one(st(sql, v)).await? {
        Some(r) => r.try_get::<i64>("", "n")?,
        None => 0,
    })
}

/// Inserts a record whose fields are exactly the table's columns.
pub(crate) async fn insert<T: Serialize>(db: &impl ConnectionTrait, table: &str, v: &T) -> AppResult<()> {
    let j = serde_json::to_value(v).map_err(internal)?;
    db.execute(st(&format!("INSERT INTO {table} SELECT * FROM jsonb_populate_record(NULL::{table}, $1)"), vec![j.clone().into()])).await?;
    classification::register(db, table, &j).await?;
    Ok(())
}

/// Updates a record by id from its full value (column names come from our own
/// struct fields, never from the request); with `expect_version`, only if the
/// stored `version` still matches, otherwise a 409 conflict.
pub(crate) async fn update<T: Serialize>(db: &impl ConnectionTrait, table: &str, v: &T, expect_version: Option<i32>) -> AppResult<()> {
    let j = serde_json::to_value(v).map_err(internal)?;
    let cols: Vec<String> = j.as_object().map(|o| o.keys().filter(|k| k.as_str() != "id").cloned().collect()).unwrap_or_default();
    let set = cols.iter().map(|c| format!("{c} = r.{c}")).collect::<Vec<_>>().join(", ");
    let mut sql = format!("UPDATE {table} t SET {set} FROM jsonb_populate_record(NULL::{table}, $1) r WHERE t.id = r.id");
    let mut vals: Vec<sea_orm::Value> = vec![j.into()];
    if let Some(ver) = expect_version {
        sql.push_str(" AND t.version = $2");
        vals.push(ver.into());
    }
    if db.execute(st(&sql, vals)).await?.rows_affected() == 0 {
        return Err(AppError::Conflict("Someone else changed this record. Reload it and try again.".into()));
    }
    Ok(())
}

/// `update` for tables keyed by another column (e.g. a 1:1 extension keyed by
/// `issue_id`), always with an optimistic version check.
pub(crate) async fn update_where<T: Serialize>(db: &impl ConnectionTrait, table: &str, key: &str, id: Uuid, v: &T, expect_version: i32) -> AppResult<()> {
    let j = serde_json::to_value(v).map_err(internal)?;
    let cols: Vec<String> = j.as_object().map(|o| o.keys().filter(|k| k.as_str() != key).cloned().collect()).unwrap_or_default();
    let set = cols.iter().map(|c| format!("{c} = r.{c}")).collect::<Vec<_>>().join(", ");
    let sql = format!("UPDATE {table} t SET {set} FROM jsonb_populate_record(NULL::{table}, $1) r WHERE t.{key} = $2 AND t.version = $3");
    if db.execute(st(&sql, vec![j.into(), id.into(), expect_version.into()])).await?.rows_affected() == 0 {
        return Err(AppError::Conflict("Someone else changed this record. Reload it and try again.".into()));
    }
    Ok(())
}

pub(crate) async fn exists(db: &impl ConnectionTrait, table: &str, id: Uuid) -> AppResult<bool> {
    // Table names come only from this module tree.
    Ok(count(db, &format!("SELECT count(*) AS n FROM {table} WHERE id = $1"), vec![id.into()]).await? > 0)
}

/// Bumps a named counter atomically inside the caller's transaction.
pub(crate) async fn next_seq(db: &impl ConnectionTrait, table: &str, scope: &str) -> AppResult<i64> {
    let r = db
        .query_one(st(
            &format!("INSERT INTO {table} (scope, last) VALUES ($1, 1) ON CONFLICT (scope) DO UPDATE SET last = {table}.last + 1 RETURNING last"),
            vec![scope.into()],
        ))
        .await?
        .ok_or_else(|| internal("no counter row"))?;
    Ok(r.try_get("", "last")?)
}

// ------------------------------------------------------------------ access

/// One maintenance permission; the owner is refused even if a grant slipped through.
pub(crate) fn need(u: &CurrentUser, p: Permission) -> AppResult<()> {
    if u.0.role == UserRole::VipClient {
        return Err(AppError::forbidden("Maintenance records are internal to the office."));
    }
    u.require(p)
}

/// Any one of several permissions (e.g. reading the register needs View or Issue).
pub(crate) fn need_any(u: &CurrentUser, ps: &[Permission]) -> AppResult<()> {
    if u.0.role != UserRole::VipClient && ps.iter().any(|p| u.0.can(*p)) {
        return Ok(());
    }
    need(u, ps[0])
}

/// In front of every maintenance endpoint: the Workspaces module must be on
/// (Access > Modules) and the person must be allowed into the Maintenance
/// workspace. Each handler then checks its own permission and the zones.
pub(crate) async fn gate(axum::extract::State(state): axum::extract::State<AppState>, req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    #[derive(serde::Deserialize)]
    struct CategoryQuery { category: Option<shared::maintenance::MaintenanceCategory> }
    let category = match axum::extract::Query::<CategoryQuery>::try_from_uri(req.uri()) {
        Ok(q) => q.category.unwrap_or_default(),
        Err(_) => return AppError::bad("Choose General or Residential Maintenance.").into_response(),
    };
    if category != shared::maintenance::MaintenanceCategory::General {
        return AppError::forbidden("Residential Maintenance is not available yet.").into_response();
    }
    let on = crate::services::load_settings(&state.db).await.map(|s| s.workspaces_enabled).unwrap_or(false);
    if !on {
        return AppError::forbidden("The Maintenance workspace is switched off (Access > Modules).").into_response();
    }
    if req.extensions().get::<shared::User>().is_some_and(|u| !u.can(Permission::AccessMaintenance)) {
        return AppError::forbidden("The Maintenance workspace isn't open to you.").into_response();
    }
    next.run(req).await
}

pub(crate) fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub(crate) async fn notify(state: &AppState) {
    state.hub.changed_staff(&[DataScope::Maintenance]).await;
}

/// The zones this person may see: all for the office, their assigned zones (and
/// everything inside them) for Site Monitors and Office Staff.
pub(crate) struct Scope {
    pub areas: Vec<SpatialArea>,
    pub allowed: Option<HashSet<Uuid>>,
}

impl Scope {
    pub async fn load(db: &impl ConnectionTrait, user: &CurrentUser) -> AppResult<Scope> {
        let areas = all_areas(db).await?;
        let allowed = user.0.role.zone_scoped().then(|| {
            let parents: HashMap<Uuid, Option<Uuid>> = areas.iter().map(|a| (a.id, a.parent_id)).collect();
            areas.iter().filter(|a| works_in(&user.0, a.id, |z| parents.get(&z).copied().flatten())).map(|a| a.id).collect()
        });
        Ok(Scope { areas, allowed })
    }
    pub fn sees(&self, area: Uuid) -> bool {
        self.allowed.as_ref().map_or(true, |s| s.contains(&area))
    }
    /// The same zones for SQL, NULL for everything:
    /// `($n::jsonb IS NULL OR area_id IN (SELECT jsonb_array_elements_text($n::jsonb)::uuid))`.
    pub fn sql(&self) -> sea_orm::Value {
        self.allowed.as_ref().map(|s| serde_json::json!(s)).into()
    }
    /// For writes: the zone must exist, be live (not archived) and be within reach.
    pub fn writable(&self, area: Uuid) -> AppResult<&SpatialArea> {
        let a = self.areas.iter().find(|a| a.id == area).ok_or_else(|| AppError::bad("That zone doesn't exist on the map."))?;
        if !workforce_zones::active(&self.areas, area) {
            return Err(AppError::bad("That zone is archived. Archived zones stay readable but take no new records."));
        }
        if !self.sees(area) {
            return Err(AppError::forbidden("That's outside your zones."));
        }
        Ok(a)
    }
    pub fn label(&self, area: Uuid) -> String {
        let p = workforce_zones::path(&self.areas, area);
        if p.is_empty() {
            "(zone removed)".into()
        } else {
            p
        }
    }
    pub fn parent(&self, area: Uuid) -> Option<Uuid> {
        self.areas.iter().find(|a| a.id == area).and_then(|a| a.parent_id)
    }
    pub fn depth(&self, area: Uuid) -> usize {
        let mut d = 0;
        let mut cur = self.parent(area);
        while let Some(p) = cur {
            d += 1;
            if d > 64 {
                break;
            }
            cur = self.parent(p);
        }
        d
    }
    /// `root` and every zone inside it.
    #[allow(dead_code)] // used by the maintenance reports (Phase 6)
    pub fn subtree(&self, root: Uuid) -> HashSet<Uuid> {
        let mut out: HashSet<Uuid> = [root].into();
        loop {
            let before = out.len();
            for a in &self.areas {
                if a.parent_id.is_some_and(|p| out.contains(&p)) {
                    out.insert(a.id);
                }
            }
            if out.len() == before {
                return out;
            }
        }
    }
}
