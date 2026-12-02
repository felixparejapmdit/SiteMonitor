//! Phase 7: fixes from the readiness audit. Additive only: new columns with
//! defaults, the SM-F03 zone consolidation record, and report snapshot
//! revisions (a later snapshot of a period is a new revision; earlier ones stay).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261209_000018_maintenance_fixes"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
-- SM-F02 paper fields, and closing a concern by an authorized disposition.
ALTER TABLE maint_concern_details ADD COLUMN IF NOT EXISTS related_f01_serial TEXT NOT NULL DEFAULT '';
ALTER TABLE maint_concern_details ADD COLUMN IF NOT EXISTS reviewer_name TEXT NOT NULL DEFAULT '';
ALTER TABLE maint_concern_details ADD COLUMN IF NOT EXISTS disposition TEXT NOT NULL DEFAULT '';
ALTER TABLE maint_concern_details ADD COLUMN IF NOT EXISTS disposition_reason TEXT NOT NULL DEFAULT '';

-- Everyone who saved or submitted an encoding (none of them may review it).
ALTER TABLE maint_inspections ADD COLUMN IF NOT EXISTS encoders JSONB NOT NULL DEFAULT '[]'::jsonb;

-- SM-F05 deviations and results.
ALTER TABLE maint_work_orders ADD COLUMN IF NOT EXISTS completion_results TEXT NOT NULL DEFAULT '';

-- SM-F11 tasks, exceptions and verification.
ALTER TABLE maint_pm_occurrences ADD COLUMN IF NOT EXISTS tasks TEXT NOT NULL DEFAULT '';
ALTER TABLE maint_pm_occurrences ADD COLUMN IF NOT EXISTS exceptions TEXT NOT NULL DEFAULT '';
ALTER TABLE maint_pm_occurrences ADD COLUMN IF NOT EXISTS verified_by_name TEXT NOT NULL DEFAULT '';

-- Who snoozed an alert.
ALTER TABLE maint_alerts ADD COLUMN IF NOT EXISTS snoozed_by UUID;

-- Report snapshots: revisions, period end, approval and confidentiality.
ALTER TABLE maint_report_snapshots ADD COLUMN IF NOT EXISTS revision INTEGER NOT NULL DEFAULT 1;
ALTER TABLE maint_report_snapshots ADD COLUMN IF NOT EXISTS revision_reason TEXT NOT NULL DEFAULT '';
ALTER TABLE maint_report_snapshots ADD COLUMN IF NOT EXISTS period_end DATE;
ALTER TABLE maint_report_snapshots ADD COLUMN IF NOT EXISTS confidentiality TEXT NOT NULL DEFAULT 'Internal: maintenance office only';
ALTER TABLE maint_report_snapshots ADD COLUMN IF NOT EXISTS approved_by UUID;
ALTER TABLE maint_report_snapshots ADD COLUMN IF NOT EXISTS approved_at TIMESTAMPTZ;
ALTER TABLE maint_report_snapshots DROP CONSTRAINT IF EXISTS maint_report_snapshots_kind_period_key_key;
ALTER TABLE maint_report_snapshots DROP CONSTRAINT IF EXISTS maint_report_snapshots_period_revision;
ALTER TABLE maint_report_snapshots ADD CONSTRAINT maint_report_snapshots_period_revision UNIQUE (kind, period_key, revision);

-- SM-F03 zone consolidation: what the zone monitor endorsed for a period.
CREATE TABLE IF NOT EXISTS maint_consolidations (
    id                     UUID PRIMARY KEY,
    area_id                UUID NOT NULL,
    period_from            DATE NOT NULL,
    period_to              DATE NOT NULL,
    zone_monitor_name      TEXT NOT NULL,
    zone_monitor_worker_id UUID,
    expected               INTEGER NOT NULL DEFAULT 0,
    received               INTEGER NOT NULL DEFAULT 0,
    missing                INTEGER NOT NULL DEFAULT 0,
    forms                  JSONB NOT NULL DEFAULT '[]'::jsonb,
    defect_refs            JSONB NOT NULL DEFAULT '[]'::jsonb,
    unresolved_risks       TEXT NOT NULL DEFAULT '',
    endorsement            TEXT NOT NULL DEFAULT '',
    submitted_at           TIMESTAMPTZ NOT NULL,
    recorded_by            UUID,
    recorded_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (period_to >= period_from)
);
CREATE INDEX IF NOT EXISTS maint_consolidations_area_idx ON maint_consolidations (area_id, period_from);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
DROP TABLE IF EXISTS maint_consolidations;
DELETE FROM maint_report_snapshots WHERE revision > 1;
ALTER TABLE maint_report_snapshots DROP CONSTRAINT IF EXISTS maint_report_snapshots_period_revision;
ALTER TABLE maint_report_snapshots ADD CONSTRAINT maint_report_snapshots_kind_period_key_key UNIQUE (kind, period_key);
ALTER TABLE maint_report_snapshots DROP COLUMN IF EXISTS approved_at, DROP COLUMN IF EXISTS approved_by, DROP COLUMN IF EXISTS confidentiality,
    DROP COLUMN IF EXISTS period_end, DROP COLUMN IF EXISTS revision_reason, DROP COLUMN IF EXISTS revision;
ALTER TABLE maint_alerts DROP COLUMN IF EXISTS snoozed_by;
ALTER TABLE maint_pm_occurrences DROP COLUMN IF EXISTS verified_by_name, DROP COLUMN IF EXISTS exceptions, DROP COLUMN IF EXISTS tasks;
ALTER TABLE maint_work_orders DROP COLUMN IF EXISTS completion_results;
ALTER TABLE maint_inspections DROP COLUMN IF EXISTS encoders;
ALTER TABLE maint_concern_details DROP COLUMN IF EXISTS disposition_reason, DROP COLUMN IF EXISTS disposition,
    DROP COLUMN IF EXISTS reviewer_name, DROP COLUMN IF EXISTS related_f01_serial;
"#,
            )
            .await?;
        Ok(())
    }
}
