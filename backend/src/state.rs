//! Shared application state and the "who is acting" extractor.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait};
use shared::{Permission, User};
use uuid::Uuid;

use crate::auth::{self, LoginThrottle};
use crate::convert;
use crate::entities::{spatial_area, work_item};
use crate::error::AppError;
use crate::ws::Hub;

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    pub hub: Hub,
    /// Where uploaded photos and base maps are written.
    pub upload_dir: PathBuf,
    pub throttle: LoginThrottle,
    /// The one-time code that authorizes first-time setup.
    pub setup: crate::setup::SetupGate,
}

/// The signed-in person making the request.
pub struct CurrentUser(pub User);

impl CurrentUser {
    /// Checks the access matrix for one permission.
    pub fn require(&self, p: Permission) -> Result<(), AppError> {
        if self.0.can(p) {
            Ok(())
        } else {
            Err(AppError::forbidden(format!(
                "You don't have access to \u{201c}{}\u{201d}. Ask the Office Admin if you need it.",
                p.label()
            )))
        }
    }

    /// Site Monitors and Office Staff work only in their assigned zones (and the zones inside them).
    pub async fn require_zone(&self, db: &impl ConnectionTrait, area: Uuid) -> Result<(), AppError> {
        if !self.0.role.zone_scoped() {
            return Ok(());
        }
        let parents: HashMap<Uuid, Option<Uuid>> =
            spatial_area::Entity::find().all(db).await?.into_iter().map(|a| (a.id, a.parent_id)).collect();
        if shared::access::works_in(&self.0, area, |z| parents.get(&z).copied().flatten()) {
            Ok(())
        } else if self.0.assigned_area_ids.is_empty() {
            Err(AppError::forbidden("You don't have any zones yet. Ask the Office Admin to assign your zones in People."))
        } else {
            Err(AppError::forbidden("That's outside your zones. Ask the Office Admin if you need to work there."))
        }
    }

    /// Entry to a workspace: `Some(d)` needs that one; `None` (the map,
    /// equipment and unclassified work) needs an operational workspace.
    pub fn require_workspace(&self, domain: Option<shared::Domain>) -> Result<(), AppError> {
        match domain {
            Some(d) => self.require(d.permission()),
            None if !self.0.sees_domain(None) => {
                Err(AppError::forbidden("You don't have a workspace yet. Ask the Office Admin for the Construction or Maintenance workspace."))
            }
            None => Ok(()),
        }
    }

    /// Records of a workspace this person can't enter look exactly like missing ones.
    pub fn require_domain(&self, domain: Option<shared::Domain>) -> Result<(), AppError> {
        if self.0.sees_domain(domain) {
            Ok(())
        } else {
            Err(AppError::not_found("record"))
        }
    }

    /// The project's workspace for everyone, then `require_zone` for Site Monitors.
    pub async fn require_job(&self, db: &impl ConnectionTrait, work_item: Uuid) -> Result<(), AppError> {
        let job = work_item::Entity::find_by_id(work_item).one(db).await?.ok_or_else(|| AppError::not_found("project"))?;
        self.require_domain(job.domain.as_deref().and_then(shared::Domain::parse))?;
        if !self.0.role.zone_scoped() {
            return Ok(());
        }
        self.require_zone(db, job.area_id).await
    }

    /// Bulk work (grid entries, day saves, imports, cross-project reports): at most `max` a minute per
    /// person and kind, so one client can't flood the server. Past that, 429 with the seconds to wait.
    pub fn limit(&self, kind: &'static str, max: usize) -> Result<(), AppError> {
        let mut map = BULK.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, hits| hits.last().is_some_and(|t| t.elapsed() < BULK_WINDOW));
        }
        match admit(map.entry((self.0.id, kind)).or_default(), Instant::now(), max, BULK_WINDOW) {
            None => Ok(()),
            Some(secs) => Err(AppError::TooMany(format!("That's a lot of requests in a minute. Try again in {secs} seconds."))),
        }
    }
}

// ------------------------------------------------------------------ bulk limits

/// Recent bulk requests per person and kind (in memory: reset when the server restarts).
static BULK: LazyLock<Mutex<HashMap<(Uuid, &'static str), Vec<Instant>>>> = LazyLock::new(Default::default);
const BULK_WINDOW: Duration = Duration::from_secs(60);

/// A sliding window: records `now` and returns None, or (counting nothing) the seconds until a slot frees.
fn admit(hits: &mut Vec<Instant>, now: Instant, max: usize, window: Duration) -> Option<u64> {
    hits.retain(|t| now.duration_since(*t) < window);
    if hits.len() >= max {
        return Some(window.saturating_sub(now.duration_since(hits[0])).as_secs() + 1);
    }
    hits.push(now);
    None
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    /// Uses the user the `auth::guard` middleware already loaded, or (for the
    /// WebSocket and public routes) looks the session up itself.
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        if let Some(u) = parts.extensions.get::<User>() {
            return Ok(CurrentUser(u.clone()));
        }
        let token = auth::token_from(&parts.headers).ok_or_else(|| AppError::Unauthorized("Please sign in to continue.".into()))?;
        let user = auth::user_for_token(&state.db, &token)
            .await?
            .ok_or_else(|| AppError::Unauthorized("Your session has ended. Please sign in again.".into()))?;
        Ok(CurrentUser(convert::user(user).ok_or_else(|| convert::unreadable("account"))?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::Domain;

    fn staff(permissions: Vec<Permission>) -> CurrentUser {
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "name": "", "role": "OfficeStaff", "phone": "", "username": "", "assigned_area_ids": []
        }))
        .unwrap();
        u.permissions = permissions;
        CurrentUser(u)
    }

    #[test]
    fn staff_need_a_workspace_and_new_records_need_theirs() {
        let none = staff(vec![]);
        assert!(matches!(none.require_workspace(None), Err(AppError::Forbidden(_))), "no workspace: denied by default");
        assert!(none.require_workspace(Some(Domain::Construction)).is_err());
        let builder = staff(vec![Permission::AccessConstruction]);
        assert!(builder.require_workspace(None).is_ok(), "shared records need any workspace");
        assert!(builder.require_workspace(Some(Domain::Construction)).is_ok());
        assert!(matches!(builder.require_workspace(Some(Domain::Maintenance)), Err(AppError::Forbidden(_))));
        let finance = staff(vec![Permission::AccessFinancial]);
        assert!(finance.require_workspace(Some(Domain::Financial)).is_ok());
        assert!(matches!(finance.require_workspace(None), Err(AppError::Forbidden(_))), "Financial never grants estate map or equipment access");
        assert!(matches!(finance.require_domain(None), Err(AppError::NotFound(_))), "unclassified operational work is hidden too");
    }

    #[test]
    fn the_bulk_window_slides() {
        let start = Instant::now();
        let mut hits = vec![];
        let w = Duration::from_secs(60);
        assert_eq!(admit(&mut hits, start, 2, w), None);
        assert_eq!(admit(&mut hits, start + Duration::from_secs(10), 2, w), None);
        assert_eq!(admit(&mut hits, start + Duration::from_secs(20), 2, w), Some(41), "full: the first slot frees at 60 s");
        assert_eq!(hits.len(), 2, "a refused request isn't counted");
        assert_eq!(admit(&mut hits, start + Duration::from_secs(61), 2, w), None, "the first has left the window");
    }
}
