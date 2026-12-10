//! Construction progress foundation (Phase 26 / B1). Additive; `down` drops what it added.
//!
//! - `work_items` and `project_phases` gain a `version` (bumped by a trigger on every real change, so no
//!   writer can forget it), `updated_at`, and on projects the category (D1), progress mode, time zone and
//!   report deadlines (D8), archive time and the cached physical, verified and accepted progress.
//! - Phases stay the work packages. Each gets one milestone activity (`source = 'Phase'`), kept in step by
//!   `services::construction::sync`, so every project shows exactly the percentage it showed before.
//! - `cp_accomplishments` never cascades onto recorded work (`ON DELETE RESTRICT`); `cp_audit_events` is
//!   append-only and has no foreign keys, like `idm_audit_events`.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &["cp_audit_events", "cp_project_members", "cp_accomplishments", "cp_activities", "cp_template_items", "cp_templates"];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261227_000036_construction_foundation" }
}

pub const UP: &str = r#"
ALTER TABLE work_items
    ADD COLUMN IF NOT EXISTS category TEXT CHECK (category IN ('Construction','Renovation','Remediation')),
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD COLUMN IF NOT EXISTS archived_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS timezone TEXT NOT NULL DEFAULT 'Asia/Manila',
    ADD COLUMN IF NOT EXISTS report_submit_by TIME NOT NULL DEFAULT '16:30',
    ADD COLUMN IF NOT EXISTS report_publish_at TIME NOT NULL DEFAULT '17:00',
    ADD COLUMN IF NOT EXISTS progress_mode TEXT NOT NULL DEFAULT 'Phases' CHECK (progress_mode IN ('Phases','Activities')),
    ADD COLUMN IF NOT EXISTS physical_progress_e4 INT NOT NULL DEFAULT 0 CHECK (physical_progress_e4 BETWEEN 0 AND 1000000),
    ADD COLUMN IF NOT EXISTS verified_progress_e4 INT NOT NULL DEFAULT 0 CHECK (verified_progress_e4 BETWEEN 0 AND 1000000),
    ADD COLUMN IF NOT EXISTS accepted_progress_e4 INT NOT NULL DEFAULT 0 CHECK (accepted_progress_e4 BETWEEN 0 AND 1000000);
DO $$ BEGIN
    ALTER TABLE work_items ADD CONSTRAINT work_items_category_projects CHECK (category IS NULL OR stream = 'CapitalProject');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
    ALTER TABLE work_items ADD CONSTRAINT work_items_report_times CHECK (report_publish_at >= report_submit_by);
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
ALTER TABLE project_phases
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();
CREATE UNIQUE INDEX IF NOT EXISTS project_phases_id_item ON project_phases (id, work_item_id);

CREATE TABLE IF NOT EXISTS cp_templates (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    slug TEXT NOT NULL CHECK (slug ~ '^[a-z0-9-]{1,40}$'),
    version INT NOT NULL CHECK (version >= 1),
    name TEXT NOT NULL CHECK (name <> ''),
    category TEXT NOT NULL CHECK (category IN ('Construction','Renovation','Remediation')),
    active BOOLEAN NOT NULL DEFAULT true,
    created_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (slug, version)
);
CREATE TABLE IF NOT EXISTS cp_template_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    template_id UUID NOT NULL REFERENCES cp_templates(id) ON DELETE RESTRICT,
    order_index INT NOT NULL,
    phase_name TEXT NOT NULL CHECK (phase_name <> ''),
    phase_weight INT NOT NULL CHECK (phase_weight BETWEEN 1 AND 100),
    code TEXT NOT NULL CHECK (code <> ''),
    name TEXT NOT NULL CHECK (name <> ''),
    unit TEXT NOT NULL DEFAULT '',
    method TEXT NOT NULL CHECK (method IN ('Quantity','Milestone','Manual')),
    planned_qty_e4 BIGINT NOT NULL CHECK (planned_qty_e4 > 0),
    weight_e4 BIGINT NOT NULL CHECK (weight_e4 > 0 AND weight_e4 <= 1000000)
);
CREATE UNIQUE INDEX IF NOT EXISTS cp_template_items_code ON cp_template_items (template_id, upper(code));

CREATE TABLE IF NOT EXISTS cp_activities (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    phase_id UUID NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('Phase','Plan')),
    code TEXT NOT NULL CHECK (code <> ''),
    name TEXT NOT NULL,
    unit TEXT NOT NULL DEFAULT '',
    method TEXT NOT NULL CHECK (method IN ('Quantity','Milestone','Manual')),
    planned_qty_e4 BIGINT NOT NULL CHECK (planned_qty_e4 > 0),
    weight_e4 BIGINT NOT NULL CHECK (weight_e4 > 0 AND weight_e4 <= 1000000),
    order_index INT NOT NULL DEFAULT 0,
    version INT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    archived_at TIMESTAMPTZ,
    FOREIGN KEY (phase_id, work_item_id) REFERENCES project_phases(id, work_item_id) ON DELETE CASCADE,
    CHECK (method <> 'Milestone' OR planned_qty_e4 = 10000),
    CHECK (method <> 'Manual' OR planned_qty_e4 = 1000000),
    CHECK (source <> 'Phase' OR method = 'Milestone')
);
CREATE UNIQUE INDEX IF NOT EXISTS cp_activities_code ON cp_activities (work_item_id, upper(code));
CREATE UNIQUE INDEX IF NOT EXISTS cp_activities_phase_milestone ON cp_activities (phase_id) WHERE source = 'Phase';
CREATE UNIQUE INDEX IF NOT EXISTS cp_activities_id_item ON cp_activities (id, work_item_id);
CREATE INDEX IF NOT EXISTS cp_activities_phase ON cp_activities (phase_id, order_index);

CREATE TABLE IF NOT EXISTS cp_accomplishments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    activity_id UUID NOT NULL,
    work_item_id UUID NOT NULL,
    work_date DATE NOT NULL,
    qty_e4 BIGINT NOT NULL CHECK (qty_e4 <> 0),
    state TEXT NOT NULL CHECK (state IN ('Recorded','Verified','Accepted','Rejected')),
    reverses_id UUID REFERENCES cp_accomplishments(id) ON DELETE RESTRICT,
    reason TEXT NOT NULL DEFAULT '',
    client_event_id UUID NOT NULL,
    recorded_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    verified_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    verified_at TIMESTAMPTZ,
    accepted_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    accepted_at TIMESTAMPTZ,
    version INT NOT NULL DEFAULT 1,
    FOREIGN KEY (activity_id, work_item_id) REFERENCES cp_activities(id, work_item_id) ON DELETE RESTRICT,
    UNIQUE (activity_id, client_event_id),
    CHECK ((qty_e4 < 0) = (reverses_id IS NOT NULL)),
    CHECK (reverses_id IS NULL OR reason <> ''),
    CHECK (verified_by IS NULL OR verified_by <> recorded_by),
    CHECK (state NOT IN ('Verified','Accepted') OR verified_by IS NOT NULL),
    CHECK (state <> 'Accepted' OR accepted_by IS NOT NULL)
);
CREATE INDEX IF NOT EXISTS cp_accomplishments_activity ON cp_accomplishments (activity_id, state);
CREATE INDEX IF NOT EXISTS cp_accomplishments_item_date ON cp_accomplishments (work_item_id, work_date);

CREATE TABLE IF NOT EXISTS cp_project_members (
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    role TEXT NOT NULL CHECK (role IN ('Viewer','Encoder','Supervisor','Manager')),
    added_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (work_item_id, user_id)
);
CREATE INDEX IF NOT EXISTS cp_project_members_user ON cp_project_members (user_id);

CREATE TABLE IF NOT EXISTS cp_audit_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    seq BIGINT GENERATED BY DEFAULT AS IDENTITY,
    at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    actor UUID,
    work_item_id UUID,
    entity_type TEXT NOT NULL,
    entity_id UUID,
    action TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    before JSONB,
    after JSONB
);
CREATE INDEX IF NOT EXISTS cp_audit_item ON cp_audit_events (work_item_id, seq DESC);
CREATE OR REPLACE FUNCTION cp_append_only() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION '% is append-only', TG_TABLE_NAME;
END;
$$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS cp_audit_events_append_only ON cp_audit_events;
CREATE TRIGGER cp_audit_events_append_only BEFORE UPDATE OR DELETE ON cp_audit_events
    FOR EACH ROW EXECUTE FUNCTION cp_append_only();
"#;

/// Version bumps: every real change of a row raises its version, whichever code path wrote it.
/// Created after the backfill, so the backfill itself changes no version.
pub const TRIGGERS: &str = r#"
CREATE OR REPLACE FUNCTION cp_touch() RETURNS trigger AS $$
BEGIN
    NEW.version := OLD.version + 1;
    NEW.updated_at := now();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE OR REPLACE FUNCTION cp_touch_version() RETURNS trigger AS $$
BEGIN
    NEW.version := OLD.version + 1;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS work_items_touch ON work_items;
CREATE TRIGGER work_items_touch BEFORE UPDATE ON work_items
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS project_phases_touch ON project_phases;
CREATE TRIGGER project_phases_touch BEFORE UPDATE ON project_phases
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS cp_activities_touch ON cp_activities;
CREATE TRIGGER cp_activities_touch BEFORE UPDATE ON cp_activities
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS cp_accomplishments_touch ON cp_accomplishments;
CREATE TRIGGER cp_accomplishments_touch BEFORE UPDATE ON cp_accomplishments
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch_version();
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(UP).await?;
        // The backfill: one milestone per existing phase and the cached percentages. It reads phases
        // only; `calculated_progress` (what every page shows) is not touched.
        db.execute_unprepared(&crate::services::construction::sync_sql(false)).await?;
        db.execute_unprepared(crate::services::construction::REFRESH_PHASE_CACHE).await?;
        db.execute_unprepared(TRIGGERS).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let drops: String = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t};")).collect();
        manager
            .get_connection()
            .execute_unprepared(&format!(
                "{drops}
                 DROP TRIGGER IF EXISTS work_items_touch ON work_items;
                 DROP TRIGGER IF EXISTS project_phases_touch ON project_phases;
                 DROP FUNCTION IF EXISTS cp_touch();
                 DROP FUNCTION IF EXISTS cp_touch_version();
                 DROP FUNCTION IF EXISTS cp_append_only();
                 DROP INDEX IF EXISTS project_phases_id_item;
                 ALTER TABLE project_phases DROP COLUMN IF EXISTS version, DROP COLUMN IF EXISTS updated_at;
                 ALTER TABLE work_items DROP CONSTRAINT IF EXISTS work_items_category_projects, DROP CONSTRAINT IF EXISTS work_items_report_times,
                     DROP COLUMN IF EXISTS category, DROP COLUMN IF EXISTS version, DROP COLUMN IF EXISTS updated_at, DROP COLUMN IF EXISTS archived_at,
                     DROP COLUMN IF EXISTS timezone, DROP COLUMN IF EXISTS report_submit_by, DROP COLUMN IF EXISTS report_publish_at,
                     DROP COLUMN IF EXISTS progress_mode, DROP COLUMN IF EXISTS physical_progress_e4, DROP COLUMN IF EXISTS verified_progress_e4,
                     DROP COLUMN IF EXISTS accepted_progress_e4;"
            ))
            .await?;
        Ok(())
    }
}
