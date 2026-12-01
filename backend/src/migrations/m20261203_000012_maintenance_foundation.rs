//! Maintenance foundation (Phase 1B). Additive only: monitor assignments,
//! versioned checklist templates, inspection schedules, their occurrences and
//! the serial-numbered paper form register. Zone, worker and user ids are
//! checked by the service layer (restores and imports truncate those tables);
//! links inside maintenance are real foreign keys.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261203_000012_maintenance_foundation"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE TABLE IF NOT EXISTS maint_monitor_assignments (
    id             UUID PRIMARY KEY,
    worker_id      UUID NOT NULL,
    area_id        UUID NOT NULL,
    role           TEXT NOT NULL CHECK (role IN ('ZoneMonitor', 'SubZoneMonitor', 'BackupMonitor')),
    effective_from DATE NOT NULL,
    effective_to   DATE,
    coverage       TEXT NOT NULL DEFAULT '',
    notes          TEXT NOT NULL DEFAULT '',
    ended_reason   TEXT NOT NULL DEFAULT '',
    approved_by    UUID,
    created_by     UUID,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (effective_to IS NULL OR effective_to >= effective_from)
);
CREATE INDEX IF NOT EXISTS maint_monitor_area_idx ON maint_monitor_assignments (area_id, effective_from);
CREATE INDEX IF NOT EXISTS maint_monitor_worker_idx ON maint_monitor_assignments (worker_id);

CREATE TABLE IF NOT EXISTS maint_templates (
    id           UUID PRIMARY KEY,
    slug         TEXT NOT NULL,
    form_code    TEXT NOT NULL,
    name         TEXT NOT NULL,
    version      INTEGER NOT NULL CHECK (version > 0),
    status       TEXT NOT NULL CHECK (status IN ('Draft', 'Published', 'Retired')),
    items        JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_by   UUID,
    published_at TIMESTAMPTZ,
    published_by UUID,
    UNIQUE (slug, version)
);

CREATE TABLE IF NOT EXISTS maint_schedules (
    id                 UUID PRIMARY KEY,
    template_slug      TEXT NOT NULL,
    area_id            UUID NOT NULL,
    frequency          TEXT NOT NULL CHECK (frequency IN ('Daily', 'Weekly')),
    weekday            SMALLINT CHECK (weekday IS NULL OR weekday BETWEEN 0 AND 6),
    due_time           TEXT NOT NULL,
    assignee_worker_id UUID,
    starts_on          DATE NOT NULL,
    ended_on           DATE,
    notes              TEXT NOT NULL DEFAULT '',
    created_by         UUID,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (ended_on IS NULL OR ended_on >= starts_on),
    CHECK (frequency = 'Daily' OR weekday IS NOT NULL)
);

-- One row per schedule and day, ever: generating twice never duplicates.
CREATE TABLE IF NOT EXISTS maint_occurrences (
    id                 UUID PRIMARY KEY,
    schedule_id        UUID NOT NULL REFERENCES maint_schedules(id),
    occurrence_key     TEXT NOT NULL UNIQUE,
    area_id            UUID NOT NULL,
    template_id        UUID NOT NULL REFERENCES maint_templates(id),
    due_on             DATE NOT NULL,
    due_time           TEXT NOT NULL,
    assignee_worker_id UUID,
    status             TEXT NOT NULL CHECK (status IN ('Scheduled', 'Issued', 'Returned', 'Encoded', 'Missing', 'Excepted')),
    reason             TEXT NOT NULL DEFAULT '',
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_occurrences_due_idx ON maint_occurrences (due_on, area_id);

-- Serial counters per form code and year; serials are never reused.
CREATE TABLE IF NOT EXISTS maint_serials (
    scope TEXT PRIMARY KEY,
    last  BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS maint_forms (
    id                 UUID PRIMARY KEY,
    serial             TEXT NOT NULL UNIQUE,
    form_code          TEXT NOT NULL,
    template_id        UUID NOT NULL REFERENCES maint_templates(id),
    occurrence_id      UUID REFERENCES maint_occurrences(id),
    area_id            UUID NOT NULL,
    assignee_worker_id UUID,
    due_on             DATE,
    status             TEXT NOT NULL CHECK (status IN ('Issued', 'Returned', 'Encoded', 'Void', 'Missing')),
    issued_at          TIMESTAMPTZ NOT NULL,
    issued_by          UUID,
    returned_at        TIMESTAMPTZ,
    received_by        TEXT NOT NULL DEFAULT '',
    reason             TEXT NOT NULL DEFAULT '',
    print_count        INTEGER NOT NULL DEFAULT 1,
    last_printed_at    TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS maint_forms_status_idx ON maint_forms (status, due_on);
-- At most one live form per occurrence (a void one can be replaced).
CREATE UNIQUE INDEX IF NOT EXISTS maint_forms_live_occurrence_idx ON maint_forms (occurrence_id)
    WHERE occurrence_id IS NOT NULL AND status <> 'Void';

CREATE TABLE IF NOT EXISTS maint_form_events (
    id      UUID PRIMARY KEY,
    form_id UUID NOT NULL REFERENCES maint_forms(id),
    kind    TEXT NOT NULL,
    reason  TEXT NOT NULL DEFAULT '',
    actor   UUID,
    at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_form_events_form_idx ON maint_form_events (form_id, at);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS maint_form_events, maint_forms, maint_serials, maint_occurrences, maint_schedules, maint_templates, \
                 maint_monitor_assignments;",
            )
            .await?;
        Ok(())
    }
}
