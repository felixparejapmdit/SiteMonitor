//! Phase 2: inspection encoding and maintenance concerns in the one shared
//! issue registry. `decision_alerts` stays the canonical issue table: its
//! project becomes optional (a maintenance concern belongs to a zone, not a
//! project) and it gains a domain and an origin (photo report or paper form).
//! The maintenance details live in a 1:1 extension table. Existing rows are
//! untouched: NULL origin means a photo report, NULL domain means "follows its
//! project".
//!
//! Rollback note: `down()` deletes project-less concerns before restoring
//! NOT NULL on `work_item_id`; export them first (package or pg_dump).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261204_000013_inspections_concerns"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
ALTER TABLE decision_alerts ALTER COLUMN work_item_id DROP NOT NULL;
ALTER TABLE decision_alerts ADD COLUMN IF NOT EXISTS domain TEXT CHECK (domain IN ('Construction', 'Maintenance'));
ALTER TABLE decision_alerts ADD COLUMN IF NOT EXISTS origin TEXT CHECK (origin IN ('Photo', 'Paper'));
CREATE INDEX IF NOT EXISTS decision_alerts_domain_idx ON decision_alerts (domain);

CREATE TABLE IF NOT EXISTS maint_concern_details (
    issue_id             UUID PRIMARY KEY REFERENCES decision_alerts(id),
    priority             TEXT NOT NULL CHECK (priority IN ('P1', 'P2', 'P3', 'P4')),
    category             TEXT NOT NULL DEFAULT '',
    location_detail      TEXT NOT NULL DEFAULT '',
    asset_id             UUID,
    reporter_worker_id   UUID,
    reporter_name        TEXT NOT NULL DEFAULT '',
    discovered_at        TIMESTAMPTZ,
    immediate_action     TEXT NOT NULL DEFAULT '',
    notified             TEXT NOT NULL DEFAULT '',
    notified_at          TIMESTAMPTZ,
    f02_serial           TEXT NOT NULL DEFAULT '',
    source_inspection_id UUID,
    received_at          TIMESTAMPTZ,
    encoded_by           UUID,
    encoded_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    status               TEXT NOT NULL CHECK (status IN ('Open', 'Assigned', 'InProgress', 'AwaitingMaterials', 'Mitigated', 'AwaitingVerification', 'Closed', 'Cancelled')),
    owner_worker_id      UUID,
    owner_department     TEXT NOT NULL DEFAULT '',
    target_date          DATE,
    closed_at            TIMESTAMPTZ,
    version              INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS maint_concern_f02_idx ON maint_concern_details (f02_serial) WHERE f02_serial <> '';
CREATE INDEX IF NOT EXISTS maint_concern_status_idx ON maint_concern_details (status, priority);

CREATE TABLE IF NOT EXISTS maint_concern_events (
    id       UUID PRIMARY KEY,
    issue_id UUID NOT NULL REFERENCES decision_alerts(id),
    kind     TEXT NOT NULL,
    detail   JSONB NOT NULL DEFAULT '{}'::jsonb,
    reason   TEXT NOT NULL DEFAULT '',
    actor    UUID,
    at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_concern_events_issue_idx ON maint_concern_events (issue_id, at);

CREATE TABLE IF NOT EXISTS maint_inspections (
    id                  UUID PRIMARY KEY,
    form_id             UUID NOT NULL REFERENCES maint_forms(id),
    occurrence_id       UUID REFERENCES maint_occurrences(id),
    area_id             UUID NOT NULL,
    template_id         UUID NOT NULL REFERENCES maint_templates(id),
    revision            INTEGER NOT NULL CHECK (revision > 0),
    supersedes          UUID REFERENCES maint_inspections(id),
    status              TEXT NOT NULL CHECK (status IN ('Draft', 'Submitted', 'ReturnedForCorrection', 'Accepted')),
    inspector_worker_id UUID,
    inspector_name      TEXT NOT NULL DEFAULT '',
    reviewer_name       TEXT NOT NULL DEFAULT '',
    started_at          TIMESTAMPTZ,
    ended_at            TIMESTAMPTZ,
    received_at         TIMESTAMPTZ,
    late                BOOLEAN NOT NULL DEFAULT FALSE,
    encoded_by          UUID,
    encoded_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    submitted_at        TIMESTAMPTZ,
    reviewed_by         UUID,
    reviewed_at         TIMESTAMPTZ,
    correction_reason   TEXT NOT NULL DEFAULT '',
    version             INTEGER NOT NULL DEFAULT 0,
    UNIQUE (form_id, revision),
    CHECK (ended_at IS NULL OR started_at IS NULL OR ended_at >= started_at)
);

CREATE TABLE IF NOT EXISTS maint_inspection_answers (
    inspection_id   UUID NOT NULL REFERENCES maint_inspections(id),
    item_key        TEXT NOT NULL,
    result          TEXT NOT NULL CHECK (result IN ('Ok', 'Defect', 'NotApplicable', 'NotInspected')),
    reason          TEXT NOT NULL DEFAULT '',
    observation     TEXT NOT NULL DEFAULT '',
    location_detail TEXT NOT NULL DEFAULT '',
    asset_id        UUID,
    f02_ref         TEXT NOT NULL DEFAULT '',
    issue_id        UUID REFERENCES decision_alerts(id),
    -- Suggested priority from the paper, for the concern created at submit.
    new_priority    TEXT CHECK (new_priority IN ('P1', 'P2', 'P3', 'P4')),
    PRIMARY KEY (inspection_id, item_key)
);
CREATE INDEX IF NOT EXISTS maint_answers_issue_idx ON maint_inspection_answers (issue_id);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS maint_inspection_answers, maint_inspections, maint_concern_events, maint_concern_details; \
                 DELETE FROM decision_alerts WHERE work_item_id IS NULL; \
                 ALTER TABLE decision_alerts ALTER COLUMN work_item_id SET NOT NULL; \
                 ALTER TABLE decision_alerts DROP COLUMN IF EXISTS origin; ALTER TABLE decision_alerts DROP COLUMN IF EXISTS domain;",
            )
            .await?;
        Ok(())
    }
}
