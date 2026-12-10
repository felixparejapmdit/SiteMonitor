//! Construction schedule and controls (Phase 30 / B5). Additive; `down` drops what it added.
//!
//! - `cp_activities` gains `duration_days`, `planned_start` and `wait_days` (curing or waiting after it
//!   finishes). The phase sync (`services::construction::sync_sql`) only updates name and order, so these stay.
//! - `cp_calendars` (one per project; none = Monday to Saturday and materials order-by stays conditional)
//!   and `cp_holidays` (estate-wide or per project).
//! - `cp_dependencies`: finish-to-start links with a lag; both ends belong to the same project (composite
//!   keys). Loops are refused in the service under the project lock.
//! - `cp_baselines` (append-only): one Original per project, then Revised ones, each from an approved
//!   `cp_variations` row decided by someone other than its requester.
//! - `cp_inspections` and `cp_deficiencies`: decided / verified by someone other than the requester / fixer.
//! - `cp_assignments`: a worker on an activity for a day. `worker_id` has no foreign key: workers travel in
//!   the package's workforce section and Clear data empties them on their own; a key from here would block
//!   that. A missing worker reads as "no longer listed".
//! - `cp_equipment_bookings`: an asset for a date range. Overlaps are refused in the service under the
//!   asset's row lock (no exclusion constraint: it would need an extension).
//! - `cp_alerts`: raised, escalated and resolved by the scheduler sweep; one live alert per dedupe key.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &[
    "cp_alerts",
    "cp_equipment_bookings",
    "cp_assignments",
    "cp_deficiencies",
    "cp_inspections",
    "cp_baselines",
    "cp_variations",
    "cp_dependencies",
    "cp_holidays",
    "cp_calendars",
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261231_000040_construction_schedule" }
}

const UP: &str = r#"
ALTER TABLE cp_activities
    ADD COLUMN IF NOT EXISTS duration_days INT CHECK (duration_days BETWEEN 1 AND 1000),
    ADD COLUMN IF NOT EXISTS planned_start DATE,
    ADD COLUMN IF NOT EXISTS wait_days INT NOT NULL DEFAULT 0 CHECK (wait_days BETWEEN 0 AND 365);
DO $$ BEGIN
    ALTER TABLE cp_activities ADD CONSTRAINT cp_activities_start_needs_duration CHECK (planned_start IS NULL OR duration_days IS NOT NULL);
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

CREATE TABLE IF NOT EXISTS cp_calendars (
    work_item_id UUID PRIMARY KEY REFERENCES work_items(id) ON DELETE CASCADE,
    weekdays SMALLINT NOT NULL CHECK (weekdays BETWEEN 1 AND 127),
    version INT NOT NULL DEFAULT 1,
    updated_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS cp_holidays (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID REFERENCES work_items(id) ON DELETE CASCADE,
    day DATE NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    created_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS cp_holidays_estate_day ON cp_holidays (day) WHERE work_item_id IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS cp_holidays_project_day ON cp_holidays (work_item_id, day) WHERE work_item_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS cp_dependencies (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL,
    pred_id UUID NOT NULL,
    succ_id UUID NOT NULL,
    lag_days INT NOT NULL DEFAULT 0 CHECK (lag_days BETWEEN -365 AND 365),
    created_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (pred_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE CASCADE,
    FOREIGN KEY (succ_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE CASCADE,
    CHECK (pred_id <> succ_id),
    UNIQUE (pred_id, succ_id)
);
CREATE INDEX IF NOT EXISTS cp_dependencies_item ON cp_dependencies (work_item_id);

CREATE TABLE IF NOT EXISTS cp_variations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 2000),
    changes JSONB NOT NULL DEFAULT '[]'::jsonb,
    state TEXT NOT NULL DEFAULT 'Requested' CHECK (state IN ('Requested','Approved','Rejected')),
    requested_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    decided_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    decided_at TIMESTAMPTZ,
    decision_note TEXT NOT NULL DEFAULT '',
    CHECK (decided_by IS NULL OR decided_by <> requested_by),
    CHECK ((state = 'Requested') = (decided_by IS NULL))
);
CREATE INDEX IF NOT EXISTS cp_variations_item ON cp_variations (work_item_id, requested_at DESC);

CREATE TABLE IF NOT EXISTS cp_baselines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('Original','Revised')),
    variation_id UUID REFERENCES cp_variations(id) ON DELETE RESTRICT,
    finish DATE NOT NULL,
    entries JSONB NOT NULL,
    captured_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    captured_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK ((kind = 'Original') = (variation_id IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS cp_baselines_one_original ON cp_baselines (work_item_id) WHERE kind = 'Original';
CREATE UNIQUE INDEX IF NOT EXISTS cp_baselines_variation ON cp_baselines (variation_id) WHERE variation_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS cp_baselines_item ON cp_baselines (work_item_id, captured_at DESC);

CREATE TABLE IF NOT EXISTS cp_inspections (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    activity_id UUID,
    title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    state TEXT NOT NULL DEFAULT 'Requested' CHECK (state IN ('Requested','Passed','Failed')),
    requested_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    decided_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    decided_at TIMESTAMPTZ,
    note TEXT NOT NULL DEFAULT '',
    FOREIGN KEY (activity_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE RESTRICT,
    CHECK (decided_by IS NULL OR decided_by <> requested_by),
    CHECK ((state = 'Requested') = (decided_by IS NULL)),
    CHECK (state <> 'Failed' OR note <> '')
);
CREATE INDEX IF NOT EXISTS cp_inspections_item ON cp_inspections (work_item_id, requested_at DESC);

CREATE TABLE IF NOT EXISTS cp_deficiencies (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    inspection_id UUID REFERENCES cp_inspections(id) ON DELETE RESTRICT,
    activity_id UUID,
    description TEXT NOT NULL CHECK (length(description) BETWEEN 1 AND 2000),
    state TEXT NOT NULL DEFAULT 'Open' CHECK (state IN ('Open','Fixed','Verified')),
    raised_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    raised_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    fixed_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    fixed_at TIMESTAMPTZ,
    verified_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    verified_at TIMESTAMPTZ,
    note TEXT NOT NULL DEFAULT '',
    version INT NOT NULL DEFAULT 1,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (activity_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE RESTRICT,
    CHECK (state = 'Open' OR fixed_by IS NOT NULL),
    CHECK ((state = 'Verified') = (verified_by IS NOT NULL)),
    CHECK (verified_by IS NULL OR verified_by <> fixed_by)
);
CREATE INDEX IF NOT EXISTS cp_deficiencies_item ON cp_deficiencies (work_item_id, state);

CREATE TABLE IF NOT EXISTS cp_assignments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL,
    activity_id UUID NOT NULL,
    worker_id UUID NOT NULL,
    day DATE NOT NULL,
    created_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (activity_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE CASCADE,
    UNIQUE (activity_id, worker_id, day)
);
CREATE INDEX IF NOT EXISTS cp_assignments_item ON cp_assignments (work_item_id, day);
CREATE INDEX IF NOT EXISTS cp_assignments_worker ON cp_assignments (worker_id, day);

CREATE TABLE IF NOT EXISTS cp_equipment_bookings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    activity_id UUID,
    asset_id UUID NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    starts_on DATE NOT NULL,
    ends_on DATE NOT NULL,
    created_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (activity_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE CASCADE,
    CHECK (ends_on >= starts_on AND ends_on - starts_on <= 3660)
);
CREATE INDEX IF NOT EXISTS cp_equipment_bookings_asset ON cp_equipment_bookings (asset_id, starts_on);
CREATE INDEX IF NOT EXISTS cp_equipment_bookings_item ON cp_equipment_bookings (work_item_id);

CREATE TABLE IF NOT EXISTS cp_alerts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    rule TEXT NOT NULL CHECK (rule IN ('LateStart','BehindBaseline','FailedInspection','OpenDeficiency')),
    dedupe_key TEXT NOT NULL,
    severity TEXT NOT NULL CHECK (severity IN ('Info','Warning','Critical')),
    state TEXT NOT NULL DEFAULT 'Open' CHECK (state IN ('Open','Acknowledged','Resolved')),
    message TEXT NOT NULL,
    due_on DATE NOT NULL,
    raised_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    escalated_at TIMESTAMPTZ,
    acknowledged_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    acknowledged_at TIMESTAMPTZ,
    resolved_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    resolved_at TIMESTAMPTZ,
    note TEXT NOT NULL DEFAULT '',
    CHECK ((state = 'Resolved') = (resolved_at IS NOT NULL)),
    CHECK (state <> 'Acknowledged' OR acknowledged_by IS NOT NULL),
    CHECK (resolved_by IS NULL OR note <> '')
);
CREATE UNIQUE INDEX IF NOT EXISTS cp_alerts_live ON cp_alerts (dedupe_key) WHERE state <> 'Resolved';
CREATE INDEX IF NOT EXISTS cp_alerts_item ON cp_alerts (work_item_id, state);

DROP TRIGGER IF EXISTS cp_baselines_append_only ON cp_baselines;
CREATE TRIGGER cp_baselines_append_only BEFORE UPDATE OR DELETE ON cp_baselines
    FOR EACH ROW EXECUTE FUNCTION cp_append_only();
DROP TRIGGER IF EXISTS cp_calendars_touch ON cp_calendars;
CREATE TRIGGER cp_calendars_touch BEFORE UPDATE ON cp_calendars FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS cp_deficiencies_touch ON cp_deficiencies;
CREATE TRIGGER cp_deficiencies_touch BEFORE UPDATE ON cp_deficiencies FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let drops: String = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t};")).collect();
        manager
            .get_connection()
            .execute_unprepared(&format!(
                "{drops}
                 ALTER TABLE cp_activities DROP CONSTRAINT IF EXISTS cp_activities_start_needs_duration,
                     DROP COLUMN IF EXISTS duration_days, DROP COLUMN IF EXISTS planned_start, DROP COLUMN IF EXISTS wait_days;"
            ))
            .await?;
        Ok(())
    }
}
