//! Phase 5: night incidents (SM-F07) linked to the Overnight Duty roster, and
//! duty turnovers (SM-F12). Additive only; the roster itself stays in the
//! workforce records and is only read.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261207_000016_incidents"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
-- Concerns opened from an incident keep that origin (widens the 000013 check).
ALTER TABLE decision_alerts DROP CONSTRAINT IF EXISTS decision_alerts_origin_check;
ALTER TABLE decision_alerts ADD CONSTRAINT decision_alerts_origin_check CHECK (origin IN ('Photo', 'Paper', 'Incident'));

CREATE TABLE IF NOT EXISTS maint_incidents (
    id                     UUID PRIMARY KEY,
    number                 TEXT NOT NULL UNIQUE,
    occurred_at            TIMESTAMPTZ NOT NULL,
    area_id                UUID NOT NULL,
    location_detail        TEXT NOT NULL DEFAULT '',
    category               TEXT NOT NULL DEFAULT '',
    description            TEXT NOT NULL,
    priority               TEXT NOT NULL CHECK (priority IN ('P1', 'P2', 'P3', 'P4')),
    reporter_name          TEXT NOT NULL,
    reporter_worker_id     UUID,
    form_serial            TEXT NOT NULL DEFAULT '',
    duty_date              DATE NOT NULL,
    on_duty                JSONB NOT NULL DEFAULT '[]'::jsonb,
    outside_duty_hours     BOOLEAN NOT NULL DEFAULT FALSE,
    duty_officer_worker_id UUID,
    duty_officer_name      TEXT NOT NULL DEFAULT '',
    dispatched_at          TIMESTAMPTZ,
    acknowledged_at        TIMESTAMPTZ,
    arrived_at             TIMESTAMPTZ,
    mitigated_at           TIMESTAMPTZ,
    closed_at              TIMESTAMPTZ,
    external_contact       TEXT NOT NULL DEFAULT '',
    external_at            TIMESTAMPTZ,
    actions                TEXT NOT NULL DEFAULT '',
    mitigation             TEXT NOT NULL DEFAULT '',
    handover_notes         TEXT NOT NULL DEFAULT '',
    status                 TEXT NOT NULL CHECK (status IN ('Open', 'Responding', 'Mitigated', 'Closed')),
    issue_id               UUID REFERENCES decision_alerts(id),
    created_by             UUID,
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    version                INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS maint_incidents_night_idx ON maint_incidents (duty_date);
CREATE UNIQUE INDEX IF NOT EXISTS maint_incidents_f07_uq ON maint_incidents (form_serial) WHERE form_serial <> '';

-- Who actually responded (not the whole roster).
CREATE TABLE IF NOT EXISTS maint_incident_responders (
    incident_id UUID NOT NULL REFERENCES maint_incidents(id),
    worker_id   UUID NOT NULL,
    PRIMARY KEY (incident_id, worker_id)
);

-- The incident timeline, append-only.
CREATE TABLE IF NOT EXISTS maint_incident_events (
    id          UUID PRIMARY KEY,
    incident_id UUID NOT NULL REFERENCES maint_incidents(id),
    kind        TEXT NOT NULL,
    detail      JSONB NOT NULL DEFAULT '{}'::jsonb,
    note        TEXT NOT NULL DEFAULT '',
    actor       UUID,
    at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_incident_events_idx ON maint_incident_events (incident_id, at);

CREATE TABLE IF NOT EXISTS maint_turnovers (
    id                 UUID PRIMARY KEY,
    duty_date          DATE NOT NULL,
    outgoing_name      TEXT NOT NULL,
    outgoing_worker_id UUID,
    incoming_name      TEXT NOT NULL,
    incoming_worker_id UUID,
    unresolved         TEXT NOT NULL DEFAULT '',
    restricted_areas   TEXT NOT NULL DEFAULT '',
    pending_actions    TEXT NOT NULL DEFAULT '',
    responsible        TEXT NOT NULL DEFAULT '',
    open_incidents     JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_by         UUID,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    acknowledged_by    UUID,
    acknowledged_at    TIMESTAMPTZ,
    version            INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS maint_turnovers_night_idx ON maint_turnovers (duty_date);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS maint_turnovers, maint_incident_events, maint_incident_responders, maint_incidents; \
                 UPDATE decision_alerts SET origin = 'Paper' WHERE origin = 'Incident'; \
                 ALTER TABLE decision_alerts DROP CONSTRAINT IF EXISTS decision_alerts_origin_check; \
                 ALTER TABLE decision_alerts ADD CONSTRAINT decision_alerts_origin_check CHECK (origin IN ('Photo', 'Paper'));",
            )
            .await?;
        Ok(())
    }
}
