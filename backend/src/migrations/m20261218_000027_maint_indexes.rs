//! Indexes for the maintenance lists, the alert sweep and the dashboard at
//! Service 5 scale (R-12, HOST-444-13): the retest and supersede links, the
//! tasks of a plan and the open ones, the encodings of a round, the
//! materials and verifications of a work order, and the newest-first order of
//! the work order and inspection lists; also the photo lookups `/uploads` makes
//! for every stored photo it serves (05:1). Additive only.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261218_000027_maint_indexes"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE INDEX IF NOT EXISTS maint_readings_retest_idx ON maint_readings (retest_of) WHERE retest_of IS NOT NULL;
CREATE INDEX IF NOT EXISTS maint_pm_occ_plan_idx ON maint_pm_occurrences (plan_id);
-- Open and missed tasks: the list keeps them however old, the sweep reads them.
CREATE INDEX IF NOT EXISTS maint_pm_occ_open_idx ON maint_pm_occurrences (due_on) WHERE status IN ('Due', 'Deferred', 'Missed');
CREATE INDEX IF NOT EXISTS maint_inspections_occurrence_idx ON maint_inspections (occurrence_id, revision DESC);
CREATE INDEX IF NOT EXISTS maint_inspections_supersedes_idx ON maint_inspections (supersedes) WHERE supersedes IS NOT NULL;
CREATE INDEX IF NOT EXISTS maint_work_materials_order_idx ON maint_work_materials (work_order_id);
CREATE INDEX IF NOT EXISTS maint_verifications_order_idx ON maint_verifications (work_order_id);
-- The newest-first lists and their caps.
CREATE INDEX IF NOT EXISTS maint_work_orders_created_idx ON maint_work_orders (created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS maint_inspections_encoded_idx ON maint_inspections (encoded_at DESC, id DESC);
-- /uploads finds the record that shows each photo file.
CREATE INDEX IF NOT EXISTS site_photos_image_url_idx ON site_photos (image_url);
CREATE INDEX IF NOT EXISTS decision_alerts_photo_url_idx ON decision_alerts (photo_url) WHERE photo_url IS NOT NULL;
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP INDEX IF EXISTS decision_alerts_photo_url_idx, site_photos_image_url_idx, maint_inspections_encoded_idx,maint_work_orders_created_idx, maint_verifications_order_idx, \
                 maint_work_materials_order_idx, maint_inspections_supersedes_idx, maint_inspections_occurrence_idx, maint_pm_occ_open_idx, \
                 maint_pm_occ_plan_idx, maint_readings_retest_idx;",
            )
            .await?;
        Ok(())
    }
}
