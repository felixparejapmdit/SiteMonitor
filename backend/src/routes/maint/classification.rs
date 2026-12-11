//! General Maintenance classification without changing the paper records.
//!
//! Existing native tables have known General semantics. A legacy routine is
//! also known General; a reactive repair needs a human decision. Residential
//! remains unavailable until its own schema/importer is delivered.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::maintenance::{MaintenanceCategory, MaintenanceCategoryReview};
use shared::{Permission, UserRole};
use uuid::Uuid;

use super::{need, notify, rows, st};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

/// Tables with a UUID identity. Join tables and counters inherit the category
/// of their owning record and retain their existing keys and serials.
pub(crate) const NATIVE: &[(&str, &str)] = &[
    ("maint_monitor_assignments", "id"),
    ("maint_templates", "id"),
    ("maint_schedules", "id"),
    ("maint_occurrences", "id"),
    ("maint_forms", "id"),
    ("maint_concern_details", "issue_id"),
    ("maint_inspections", "id"),
    ("maint_work_orders", "id"),
    ("maint_asset_profiles", "asset_id"),
    ("maint_pm_plans", "id"),
    ("maint_pm_occurrences", "id"),
    ("maint_incidents", "id"),
    ("maint_turnovers", "id"),
    ("maint_alerts", "id"),
    ("maint_report_snapshots", "id"),
    ("maint_consolidations", "id"),
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/category-reviews", get(list))
        .route("/maintenance/category-reviews/{table}/{id}", post(decide))
}

pub(crate) async fn register(db: &impl ConnectionTrait, table: &str, record: &Value) -> AppResult<()> {
    let Some((_, key)) = NATIVE.iter().find(|(t, _)| *t == table) else { return Ok(()) };
    let id: Uuid = serde_json::from_value(record[*key].clone()).map_err(super::internal)?;
    db.execute(st(
        "INSERT INTO maintenance_classifications (table_name, record_id, category, reason, classified_at) \
         VALUES ($1, $2, 'General', 'Existing General Maintenance paper workflow', now()) ON CONFLICT DO NOTHING",
        vec![table.into(), id.into()],
    ))
    .await?;
    Ok(())
}

/// Start-up, Load sample data, restore and migration 29: every native table,
/// then the projects. Idempotent; explicit review decisions are preserved.
pub(crate) async fn reconcile(db: &impl ConnectionTrait) -> AppResult<()> {
    for (table, key) in NATIVE {
        db.execute_unprepared(&format!(
            "INSERT INTO maintenance_classifications (table_name, record_id, category, reason, classified_at) \
             SELECT '{table}', {key}, 'General', 'Existing General Maintenance paper workflow', now() FROM {table} ON CONFLICT DO NOTHING; \
             DELETE FROM maintenance_classifications c WHERE c.table_name = '{table}' AND NOT EXISTS (SELECT 1 FROM {table} r WHERE r.{key} = c.record_id);"
        ))
        .await?;
    }
    reconcile_projects(db).await
}

/// Project writes (`services::domains::reconcile`) map only the projects: native
/// records register themselves when written (`register`), so scanning every
/// maintenance table on each save would find nothing new (D-58).
pub(crate) async fn reconcile_projects(db: &impl ConnectionTrait) -> AppResult<()> {
    db.execute_unprepared(
        "INSERT INTO maintenance_classifications (table_name, record_id, category, reason, classified_at) \
         SELECT 'work_items', id, CASE WHEN stream = 'RoutineMaintenance' THEN 'General' END, \
           CASE WHEN stream = 'RoutineMaintenance' THEN 'Existing recurring General Maintenance' ELSE 'Legacy repair: confirm General Maintenance or retain for Residential review' END, \
           CASE WHEN stream = 'RoutineMaintenance' THEN now() END FROM work_items WHERE domain = 'Maintenance' ON CONFLICT DO NOTHING; \
         DELETE FROM maintenance_classifications c WHERE c.table_name = 'work_items' \
           AND NOT EXISTS (SELECT 1 FROM work_items w WHERE w.id = c.record_id AND w.domain = 'Maintenance');"
    )
    .await?;
    Ok(())
}

fn office(user: &CurrentUser) -> AppResult<()> {
    need(user, Permission::ManageSettings)?;
    if user.0.role != UserRole::OfficeAdmin {
        return Err(AppError::forbidden("The Office Admin reviews legacy maintenance categories."));
    }
    Ok(())
}

async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<MaintenanceCategoryReview>>> {
    office(&user)?;
    Ok(Json(rows(&state.db,
        "SELECT jsonb_build_object('table_name', c.table_name, 'record_id', c.record_id, 'title', w.title, 'reason', c.reason) AS j \
         FROM maintenance_classifications c JOIN work_items w ON c.table_name = 'work_items' AND w.id = c.record_id \
         WHERE c.category IS NULL AND w.domain = 'Maintenance' ORDER BY w.title, w.id", vec![]).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    category: MaintenanceCategory,
    reason: String,
}

async fn decide(State(state): State<AppState>, user: CurrentUser, Path((table, id)): Path<(String, Uuid)>, Json(req): Json<Decision>) -> AppResult<Json<Value>> {
    office(&user)?;
    if table != "work_items" {
        return Err(AppError::bad("Only legacy maintenance projects need category review."));
    }
    if req.category != MaintenanceCategory::General {
        return Err(AppError::bad("Keep this record in review until Residential Maintenance is available."));
    }
    if req.reason.trim().is_empty() || req.reason.chars().count() > 2000 {
        return Err(AppError::bad("Give the classification reason (up to 2,000 characters)."));
    }
    let txn = state.db.begin().await?;
    let changed = txn.execute(st(
        "UPDATE maintenance_classifications c SET category = 'General', reason = $2, classified_by = $3, classified_at = now() \
         WHERE c.table_name = 'work_items' AND c.record_id = $1 AND c.category IS NULL \
         AND EXISTS (SELECT 1 FROM work_items w WHERE w.id = c.record_id AND w.domain = 'Maintenance')",
        vec![id.into(), req.reason.trim().into(), user.0.id.into()],
    )).await?.rows_affected();
    if changed == 0 {
        return Err(AppError::Conflict("This record no longer needs category review. Reload the list.".into()));
    }
    crate::auth::audit(&txn, user.0.id, user.0.id, &format!("Classified legacy maintenance project {id} as General: {}", req.reason.trim())).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(json!({ "category": MaintenanceCategory::General })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn classification_is_additive_idempotent_and_does_not_guess_repairs() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let (map, area, routine, repair, turnover) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        txn.execute_unprepared(&format!(
            "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Classification test', '');
             INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Test zone', 'Recreational');
             INSERT INTO work_items (id, area_id, stream, title, description, status, original_deadline, current_target_deadline, group_leader_name, group_leader_phone, site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
               VALUES ('{routine}', '{area}', 'RoutineMaintenance', 'Routine test', '', 'InProgress', now(), now(), '', '', '', '', '', '', 'Maintenance'),
                      ('{repair}', '{area}', 'ReactiveRepair', 'Repair test', '', 'InProgress', now(), now(), '', '', '', '', '', '', 'Maintenance');
             INSERT INTO maint_turnovers (id, duty_date, outgoing_name, incoming_name) VALUES ('{turnover}', CURRENT_DATE, 'Historical outgoing', 'Historical incoming');"
        )).await.unwrap();
        reconcile_projects(&txn).await.unwrap();
        let mapped = |id: Uuid| st("SELECT count(*) AS n FROM maintenance_classifications WHERE record_id = $1", vec![id.into()]);
        assert_eq!(txn.query_one(mapped(routine)).await.unwrap().unwrap().try_get::<i64>("", "n").unwrap(), 1, "a project write maps the projects");
        assert_eq!(txn.query_one(mapped(turnover)).await.unwrap().unwrap().try_get::<i64>("", "n").unwrap(), 0, "and leaves the native tables to the full reconcile");
        reconcile(&txn).await.unwrap();
        let category = |id| st("SELECT category FROM maintenance_classifications WHERE record_id = $1", vec![id]);
        assert_eq!(txn.query_one(category(routine.into())).await.unwrap().unwrap().try_get::<String>("", "category").unwrap(), "General");
        assert_eq!(txn.query_one(category(repair.into())).await.unwrap().unwrap().try_get::<Option<String>>("", "category").unwrap(), None);
        assert_eq!(txn.query_one(category(turnover.into())).await.unwrap().unwrap().try_get::<String>("", "category").unwrap(), "General");
        txn.execute(st("UPDATE maintenance_classifications SET category = 'General', reason = 'Confirmed by office', classified_at = now() WHERE record_id = $1", vec![repair.into()])).await.unwrap();
        reconcile(&txn).await.unwrap();
        let reason = txn.query_one(st("SELECT reason FROM maintenance_classifications WHERE record_id = $1", vec![repair.into()])).await.unwrap().unwrap().try_get::<String>("", "reason").unwrap();
        assert_eq!(reason, "Confirmed by office", "reconciliation preserves explicit decisions");
        let invalid = txn.begin().await.unwrap();
        assert!(invalid.execute(st("UPDATE maintenance_classifications SET category = 'Residential' WHERE record_id = $1", vec![turnover.into()])).await.is_err(), "a crafted package cannot reclassify native General records as Residential");
        invalid.rollback().await.unwrap();
        txn.rollback().await.unwrap();
    }
}
