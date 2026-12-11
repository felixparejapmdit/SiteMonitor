//! Who may open a stored file under `/uploads` (05:1). The guard has signed
//! the person in; this checks the record each file belongs to.
//!
//! What is stored there:
//! - `photos/<file>`: site and proof photos (`site_photos.image_url`; work
//!   items, phases and handover reports keep copies of those URLs) and
//!   field-report photos (`decision_alerts.photo_url`, maintenance concerns too) and
//!   daily-update photos (`cp_report_photos.url`, the project's team);
//! - `maps/<file>`: base map pictures (`base_map_versions.orthographic_image_url`);
//! - `maps/tiles/<id>/preview.jpg` and `maps/tiles/<id>/<level>/<x>_<y>.jpg`:
//!   their tiles (`base_map_versions.tiles` `base_url`).
//!
//! Worker photos are not files here (`/api/workers/{id}/photo` serves them).
//! Anything else, or a file no record points to, is "not found".

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sea_orm::{ConnectionTrait, DatabaseBackend, EntityTrait, Statement};
use shared::Permission;
use uuid::Uuid;

use crate::convert;
use crate::entities::prelude::*;
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

/// Inside `auth::guard` on the `/uploads` service.
pub async fn authorize(State(state): State<AppState>, user: CurrentUser, req: Request, next: Next) -> Response {
    match allowed(&state.db, &user, req.uri().path()).await {
        Ok(()) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

async fn allowed(db: &impl ConnectionTrait, user: &CurrentUser, path: &str) -> AppResult<()> {
    // Staff with no workspace open no files at all.
    user.require_workspace(None)?;
    match stored(path).ok_or_else(|| AppError::not_found("file"))? {
        Stored::Photo(url) => photo(db, user, url).await,
        // The estate map is drawn for everyone with a workspace.
        Stored::Map(url) => base_map(db, "orthographic_image_url = $1", url).await,
        Stored::Tiles(url) => base_map(db, "tiles->>'base_url' = $1", url).await,
    }
}

#[derive(Debug, PartialEq)]
enum Stored {
    Photo(String),
    Map(String),
    /// The tile folder's URL.
    Tiles(String),
}

/// The kind of file a path (as the nested service sees it, without `/uploads`)
/// points to, with the URL its record keeps; `None` for anything never written here.
fn stored(path: &str) -> Option<Stored> {
    let name = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let url = format!("/uploads{path}");
    match path.strip_prefix('/')?.split('/').collect::<Vec<_>>().as_slice() {
        ["photos", f] if name(f) => Some(Stored::Photo(url)),
        ["maps", f] if name(f) => Some(Stored::Map(url)),
        ["maps", "tiles", id, rest @ ..] if Uuid::parse_str(id).is_ok() => {
            let tile = match rest {
                ["preview.jpg"] => true,
                [level, xy] => number(level) && xy.strip_suffix(".jpg").and_then(|t| t.split_once('_')).is_some_and(|(x, y)| number(x) && number(y)),
                _ => false,
            };
            tile.then(|| Stored::Tiles(format!("/uploads/maps/tiles/{id}")))
        }
        _ => None,
    }
}

async fn base_map(db: &impl ConnectionTrait, matches: &str, url: String) -> AppResult<()> {
    let sql = format!("SELECT 1 AS found FROM base_map_versions WHERE {matches} LIMIT 1");
    match db.query_one(Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, [url.into()])).await? {
        Some(_) => Ok(()),
        None => Err(AppError::not_found("file")),
    }
}

/// A photo opens for whoever may see a record that shows it.
async fn photo(db: &impl ConnectionTrait, user: &CurrentUser, url: String) -> AppResult<()> {
    let rows = db
        .query_all(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT work_item_id, NULL::uuid AS report_id, false AS daily FROM site_photos WHERE image_url = $1 \
             UNION ALL SELECT work_item_id, id, false FROM decision_alerts WHERE photo_url = $1 \
             UNION ALL SELECT work_item_id, NULL, true FROM cp_report_photos WHERE url = $1",
            [url.into()],
        ))
        .await?;
    let mut refused = AppError::not_found("file");
    for row in rows {
        let job: Option<Uuid> = row.try_get("", "work_item_id")?;
        let verdict = match row.try_get::<Option<Uuid>>("", "report_id")? {
            Some(report) => report_photo(db, user, report).await,
            None if row.try_get::<bool>("", "daily")? => {
                crate::services::construction::require_project(db, user, job.unwrap_or_default(), shared::construction::ProjectRole::Viewer).await.map(|_| ())
            }
            None => project_workspace(db, user, job.unwrap_or_default()).await,
        };
        match verdict {
            Ok(()) => return Ok(()),
            Err(e) => refused = e,
        }
    }
    Err(refused)
}

/// Reading follows the project and photo lists: the project's workspace, in
/// every zone (zones limit changes, not reading; D-07).
async fn project_workspace(db: &impl ConnectionTrait, user: &CurrentUser, job: Uuid) -> AppResult<()> {
    let job = WorkItems::find_by_id(job).one(db).await?.ok_or_else(|| AppError::not_found("file"))?;
    user.require_domain(job.domain.as_deref().and_then(shared::Domain::parse))
}

/// A field report's readers (the office, the owner once it's sent, its author)
/// in the project's workspace; a maintenance concern back in the registry (no
/// project): its maintenance readers in its zone, as the concern lists show them.
async fn report_photo(db: &impl ConnectionTrait, user: &CurrentUser, id: Uuid) -> AppResult<()> {
    let row = DecisionAlerts::find_by_id(id).one(db).await?.ok_or_else(|| AppError::not_found("file"))?;
    match row.work_item_id {
        Some(job) => {
            if !shared::access::can_see_report(&user.0, &convert::decision(row).ok_or_else(|| convert::unreadable("report"))?) {
                return Err(AppError::not_found("file"));
            }
            project_workspace(db, user, job).await
        }
        None => {
            user.require(Permission::AccessMaintenance)?;
            crate::routes::maint::need_any(user, crate::routes::maint::foundation::READERS)?;
            user.require_zone(db, row.area_id).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn financial_receipts_are_never_served_from_uploads() {
        let sha = "a".repeat(64);
        assert_eq!(stored(&format!("/financial/{sha}")), None, "only GET /api/financial/attachments/{{id}} serves them");
        assert_eq!(stored("/financial"), None);
    }

    #[test]
    fn infraction_originals_are_never_served_from_uploads() {
        let sha = "a".repeat(64);
        assert_eq!(stored(&format!("/infractions/{sha}")), None, "only GET /api/infractions/attachments/{{id}} serves them");
        assert_eq!(stored("/infractions"), None);
    }

    #[tokio::test]
    async fn an_infraction_path_is_not_found_even_for_someone_who_holds_every_grant() {
        let Some(db) = crate::testdb::connect().await else { return };
        let mut u: shared::User = serde_json::from_value(serde_json::json!({ "id": Uuid::nil(), "name": "", "role": shared::UserRole::OfficeAdmin, "phone": "", "username": "", "assigned_area_ids": [] })).unwrap();
        u.permissions = shared::access::role_defaults(shared::UserRole::OfficeAdmin).iter().copied().chain(shared::access::INFRACTIONS).collect();
        let r = allowed(&db, &CurrentUser(u), &format!("/infractions/{}", "a".repeat(64))).await;
        assert!(matches!(r, Err(AppError::NotFound(_))), "{:?}", r.err().map(|e| e.to_string()));
    }

    #[test]
    fn each_path_maps_to_the_record_that_owns_the_file() {
        let id = "0b0f8b8e-3f39-4b7e-9a51-2c4b3c1f5d10";
        assert_eq!(stored("/photos/a1-b2.jpg"), Some(Stored::Photo("/uploads/photos/a1-b2.jpg".into())));
        assert_eq!(stored("/maps/a1-b2.png"), Some(Stored::Map("/uploads/maps/a1-b2.png".into())));
        let folder = format!("/uploads/maps/tiles/{id}");
        assert_eq!(stored(&format!("/maps/tiles/{id}/preview.jpg")), Some(Stored::Tiles(folder.clone())));
        assert_eq!(stored(&format!("/maps/tiles/{id}/3/12_7.jpg")), Some(Stored::Tiles(folder)));
        let never = [
            "/".to_string(),
            "photos/a.jpg".into(),
            "/photos/".into(),
            "/photos/../a.jpg".into(),
            "/photos/.a.jpg".into(),
            "/photos/a/b.jpg".into(),
            "/photos/a%2fb.jpg".into(),
            "/setup-code.txt".into(),
            "/other/a.jpg".into(),
            "/maps/tiles/x/preview.jpg".into(),
            format!("/maps/tiles/{id}/3/12.jpg"),
            format!("/maps/tiles/{id}/a/1_2.jpg"),
            format!("/maps/tiles/{id}/3/1_2.png"),
            format!("/maps/tiles/{id}/3/4/1_2.jpg"),
        ];
        for path in never {
            assert_eq!(stored(&path), None, "{path}");
        }
    }
}
