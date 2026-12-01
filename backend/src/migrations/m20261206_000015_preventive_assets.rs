//! Phase 4: preventive maintenance and specialized assets. Additive only.
//! Equipment stays in the shared `assets` registry; these tables add its
//! maintenance profile, approved reading limits (versioned), readings,
//! service records, and preventive plans with their occurrences.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261206_000015_preventive_assets"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE TABLE IF NOT EXISTS maint_asset_profiles (
    asset_id              UUID PRIMARY KEY,
    kind                  TEXT NOT NULL CHECK (kind IN ('Pool', 'Elevator', 'Ups', 'Genset', 'WaterPurification', 'Other')),
    indoor                BOOLEAN NOT NULL DEFAULT FALSE,
    model                 TEXT NOT NULL DEFAULT '',
    serial_no             TEXT NOT NULL DEFAULT '',
    contractor            TEXT NOT NULL DEFAULT '',
    certificate_no        TEXT NOT NULL DEFAULT '',
    certificate_expiry    DATE,
    next_service_due      DATE,
    out_of_service        BOOLEAN NOT NULL DEFAULT FALSE,
    out_of_service_reason TEXT NOT NULL DEFAULT '',
    notes                 TEXT NOT NULL DEFAULT '',
    version               INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS maint_reading_limits (
    id               UUID PRIMARY KEY,
    asset_id         UUID NOT NULL,
    parameter        TEXT NOT NULL,
    unit             TEXT NOT NULL DEFAULT '',
    min              DOUBLE PRECISION,
    max              DOUBLE PRECISION,
    version          INTEGER NOT NULL CHECK (version > 0),
    approved_by_name TEXT NOT NULL,
    approved_at      TIMESTAMPTZ NOT NULL,
    recorded_by      UUID,
    UNIQUE (asset_id, parameter, version),
    CHECK (min IS NULL OR max IS NULL OR min <= max)
);

CREATE TABLE IF NOT EXISTS maint_readings (
    id                 UUID PRIMARY KEY,
    asset_id           UUID NOT NULL,
    taken_at           TIMESTAMPTZ NOT NULL,
    operator_name      TEXT NOT NULL,
    operator_worker_id UUID,
    form_serial        TEXT NOT NULL DEFAULT '',
    "values"           JSONB NOT NULL DEFAULT '{}'::jsonb,
    observations       TEXT NOT NULL DEFAULT '',
    chemical_additions TEXT NOT NULL DEFAULT '',
    retest_of          UUID REFERENCES maint_readings(id),
    out_of_limit       JSONB NOT NULL DEFAULT '[]'::jsonb,
    limits_version     INTEGER NOT NULL DEFAULT 0,
    recorded_by        UUID,
    recorded_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_readings_asset_idx ON maint_readings (asset_id, taken_at);

CREATE TABLE IF NOT EXISTS maint_service_records (
    id                 UUID PRIMARY KEY,
    asset_id           UUID NOT NULL,
    kind               TEXT NOT NULL CHECK (kind IN ('Service', 'Inspection', 'Breakdown', 'ReturnToService', 'Certificate')),
    on_date            DATE NOT NULL,
    provider           TEXT NOT NULL DEFAULT '',
    description        TEXT NOT NULL,
    certificate_no     TEXT NOT NULL DEFAULT '',
    certificate_expiry DATE,
    next_service_due   DATE,
    authorized_by_name TEXT NOT NULL DEFAULT '',
    recorded_by        UUID,
    recorded_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_service_asset_idx ON maint_service_records (asset_id, on_date);

CREATE TABLE IF NOT EXISTS maint_pm_plans (
    id             UUID PRIMARY KEY,
    title          TEXT NOT NULL,
    area_id        UUID NOT NULL,
    asset_id       UUID,
    every_days     INTEGER NOT NULL CHECK (every_days > 0),
    window_days    INTEGER NOT NULL CHECK (window_days >= 0),
    qualified_role TEXT NOT NULL DEFAULT '',
    instructions   TEXT NOT NULL DEFAULT '',
    disruptive     BOOLEAN NOT NULL DEFAULT FALSE,
    starts_on      DATE NOT NULL,
    ended_on       DATE,
    approved_by    UUID,
    created_by     UUID,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS maint_pm_occurrences (
    id                 UUID PRIMARY KEY,
    plan_id            UUID NOT NULL REFERENCES maint_pm_plans(id),
    occurrence_key     TEXT NOT NULL UNIQUE,
    due_on             DATE NOT NULL,
    window_end         DATE NOT NULL,
    status             TEXT NOT NULL CHECK (status IN ('Due', 'Done', 'Missed', 'Deferred')),
    quiet_day_conflict BOOLEAN NOT NULL DEFAULT FALSE,
    done_at            TIMESTAMPTZ,
    done_by_worker_id  UUID,
    notes              TEXT NOT NULL DEFAULT '',
    recorded_by        UUID
);
CREATE INDEX IF NOT EXISTS maint_pm_occ_due_idx ON maint_pm_occurrences (due_on);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS maint_pm_occurrences, maint_pm_plans, maint_service_records, maint_readings, maint_reading_limits, maint_asset_profiles;",
            )
            .await?;
        Ok(())
    }
}
