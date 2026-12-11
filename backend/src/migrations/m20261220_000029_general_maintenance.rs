//! Additive General Maintenance classification and named, scoped turnovers.

use sea_orm_migration::prelude::*;

/// The classified tables exactly as Phase 08 shipped them. Frozen: a table
/// added to `classification::NATIVE` later widens the CHECK in its own migration.
const TABLES: &[&str] = &[
    "maint_monitor_assignments",
    "maint_templates",
    "maint_schedules",
    "maint_occurrences",
    "maint_forms",
    "maint_concern_details",
    "maint_inspections",
    "maint_work_orders",
    "maint_asset_profiles",
    "maint_pm_plans",
    "maint_pm_occurrences",
    "maint_incidents",
    "maint_turnovers",
    "maint_alerts",
    "maint_report_snapshots",
    "maint_consolidations",
    "work_items",
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261220_000029_general_maintenance" }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let names = TABLES.iter().map(|t| format!("'{t}'")).collect::<Vec<_>>().join(",");
        manager.get_connection().execute_unprepared(&format!(r#"
CREATE TABLE IF NOT EXISTS maintenance_classifications (
    table_name TEXT NOT NULL CHECK (table_name IN ({names})),
    record_id UUID NOT NULL,
    category TEXT CHECK (category = 'General'),
    reason TEXT NOT NULL,
    classified_by UUID,
    classified_at TIMESTAMPTZ,
    PRIMARY KEY (table_name, record_id),
    CHECK (table_name = 'work_items' OR category IS NOT DISTINCT FROM 'General'),
    CHECK ((category IS NULL) = (classified_at IS NULL))
);
CREATE INDEX IF NOT EXISTS maintenance_category_pending_idx ON maintenance_classifications (record_id) WHERE category IS NULL;
ALTER TABLE maint_turnovers ADD COLUMN IF NOT EXISTS area_id UUID REFERENCES spatial_areas(id);
ALTER TABLE maint_turnovers ADD COLUMN IF NOT EXISTS incoming_user_id UUID;
CREATE INDEX IF NOT EXISTS maint_turnovers_area_date_idx ON maint_turnovers (area_id, duty_date DESC, created_at DESC);
"#)).await?;
        crate::routes::maint::classification::reconcile(manager.get_connection()).await.map_err(|e| DbErr::Custom(e.to_string()))?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(
            "DROP TABLE IF EXISTS maintenance_classifications; \
             ALTER TABLE maint_turnovers DROP COLUMN IF EXISTS incoming_user_id; \
             ALTER TABLE maint_turnovers DROP COLUMN IF EXISTS area_id;"
        ).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A classified table added later fails here until its own migration widens the CHECK.
    #[test]
    fn the_frozen_tables_match_the_classification_registry() {
        let live: Vec<&str> = crate::routes::maint::classification::NATIVE.iter().map(|(t, _)| *t).chain(["work_items"]).collect();
        assert_eq!(TABLES, live.as_slice());
    }
}
