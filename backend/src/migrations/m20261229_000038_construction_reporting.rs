//! Construction daily reporting (Phase 28 / B3). Additive; `down` drops what it added.
//!
//! - `cp_daily_reports`: one report per project and work date, with what the day was (work, no work,
//!   curing, blocked, non-working) — a missing report is never read as zero.
//! - `cp_obligations`: the reports owed, one per project and date, only for projects in progress whose
//!   progress is counted by activities (an explicit switch), never for legacy projects. Lateness is
//!   marked by a catch-up sweep, independent of the report workflow; `late_at` is never cleared.
//! - `cp_accomplishments` gains the report it belongs to, crew and hours, a note, and now also refuses
//!   self-acceptance at the database (self-verification was already refused).
//! - `cp_report_photos`: photos attached to a daily report, served only to people who reach the project.
//! - `cp_publications`: published snapshots, append-only, each new revision naming the one it supersedes.
//! - `work_items.timezone` is limited to Asia/Manila: the estate day is the fixed +8 offset (D8), and no
//!   time zone database is shipped.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261229_000038_construction_reporting" }
}

const UP: &str = r#"
DO $$ BEGIN
    ALTER TABLE work_items ADD CONSTRAINT work_items_timezone_manila CHECK (timezone = 'Asia/Manila');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

CREATE TABLE IF NOT EXISTS cp_daily_reports (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    work_date DATE NOT NULL,
    state TEXT NOT NULL DEFAULT 'Draft' CHECK (state IN ('Draft','Submitted','Verified','Returned')),
    day_kind TEXT NOT NULL DEFAULT 'Work' CHECK (day_kind IN ('Work','NoWork','Curing','Blocked','NonWorking')),
    workers INT NOT NULL DEFAULT 0 CHECK (workers BETWEEN 0 AND 10000),
    hours_e4 BIGINT NOT NULL DEFAULT 0 CHECK (hours_e4 BETWEEN 0 AND 2400000000),
    blockers TEXT NOT NULL DEFAULT '',
    inspection_concern TEXT NOT NULL DEFAULT '',
    materials_concern TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    return_reason TEXT NOT NULL DEFAULT '',
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    submitted_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    submitted_at TIMESTAMPTZ,
    verified_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    verified_at TIMESTAMPTZ,
    version INT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (work_item_id, work_date),
    CHECK (state NOT IN ('Submitted','Verified') OR submitted_by IS NOT NULL),
    CHECK (state <> 'Verified' OR verified_by IS NOT NULL),
    CHECK (verified_by IS NULL OR verified_by <> submitted_by),
    CHECK (day_kind <> 'Blocked' OR blockers <> '' OR state = 'Draft')
);
CREATE UNIQUE INDEX IF NOT EXISTS cp_daily_reports_id_item ON cp_daily_reports (id, work_item_id);
CREATE INDEX IF NOT EXISTS cp_daily_reports_state ON cp_daily_reports (state, work_date);

CREATE TABLE IF NOT EXISTS cp_obligations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    work_date DATE NOT NULL,
    due_at TIMESTAMPTZ NOT NULL,
    met_at TIMESTAMPTZ,
    late_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (work_item_id, work_date)
);
CREATE INDEX IF NOT EXISTS cp_obligations_open ON cp_obligations (due_at) WHERE met_at IS NULL;

ALTER TABLE cp_accomplishments
    ADD COLUMN IF NOT EXISTS report_id UUID,
    ADD COLUMN IF NOT EXISTS workers INT NOT NULL DEFAULT 0 CHECK (workers BETWEEN 0 AND 10000),
    ADD COLUMN IF NOT EXISTS hours_e4 BIGINT NOT NULL DEFAULT 0 CHECK (hours_e4 BETWEEN 0 AND 2400000000),
    ADD COLUMN IF NOT EXISTS note TEXT NOT NULL DEFAULT '';
DO $$ BEGIN
    ALTER TABLE cp_accomplishments ADD CONSTRAINT cp_accomplishments_report
        FOREIGN KEY (report_id, work_item_id) REFERENCES cp_daily_reports(id, work_item_id) ON DELETE RESTRICT;
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
    ALTER TABLE cp_accomplishments ADD CONSTRAINT cp_accomplishments_no_self_accept CHECK (accepted_by IS NULL OR accepted_by <> recorded_by);
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
CREATE INDEX IF NOT EXISTS cp_accomplishments_report ON cp_accomplishments (report_id);

CREATE TABLE IF NOT EXISTS cp_report_photos (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    report_id UUID NOT NULL,
    work_item_id UUID NOT NULL,
    url TEXT NOT NULL UNIQUE,
    caption TEXT NOT NULL DEFAULT '',
    uploaded_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    uploaded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (report_id, work_item_id) REFERENCES cp_daily_reports(id, work_item_id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS cp_publications (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    period TEXT NOT NULL CHECK (period IN ('Daily','Weekly','Monthly')),
    period_start DATE NOT NULL,
    period_end DATE NOT NULL,
    revision INT NOT NULL CHECK (revision >= 1),
    supersedes UUID REFERENCES cp_publications(id) ON DELETE RESTRICT,
    calc_version INT NOT NULL,
    baseline_version INT,
    snapshot JSONB NOT NULL,
    automatic BOOLEAN NOT NULL DEFAULT false,
    published_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    published_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (work_item_id, period, period_start, revision),
    CHECK (period_end >= period_start),
    CHECK ((revision = 1) = (supersedes IS NULL)),
    CHECK (automatic OR published_by IS NOT NULL)
);
DROP TRIGGER IF EXISTS cp_publications_append_only ON cp_publications;
CREATE TRIGGER cp_publications_append_only BEFORE UPDATE OR DELETE ON cp_publications
    FOR EACH ROW EXECUTE FUNCTION cp_append_only();
DROP TRIGGER IF EXISTS cp_daily_reports_touch ON cp_daily_reports;
CREATE TRIGGER cp_daily_reports_touch BEFORE UPDATE ON cp_daily_reports
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch_version();
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS cp_publications;
                 DROP TABLE IF EXISTS cp_report_photos;
                 DROP TABLE IF EXISTS cp_obligations;
                 ALTER TABLE cp_accomplishments DROP CONSTRAINT IF EXISTS cp_accomplishments_report,
                     DROP CONSTRAINT IF EXISTS cp_accomplishments_no_self_accept,
                     DROP COLUMN IF EXISTS report_id, DROP COLUMN IF EXISTS workers, DROP COLUMN IF EXISTS hours_e4, DROP COLUMN IF EXISTS note;
                 DROP TABLE IF EXISTS cp_daily_reports;
                 ALTER TABLE work_items DROP CONSTRAINT IF EXISTS work_items_timezone_manila;",
            )
            .await?;
        Ok(())
    }
}
