//! Phase 6: persisted maintenance alerts and frozen report snapshots.
//! Additive only.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261208_000017_alerts_snapshots"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE TABLE IF NOT EXISTS maint_alerts (
    id               UUID PRIMARY KEY,
    rule             TEXT NOT NULL,
    record_id        UUID NOT NULL,
    dedupe_key       TEXT NOT NULL UNIQUE,
    priority         TEXT NOT NULL CHECK (priority IN ('P1', 'P2', 'P3', 'P4')),
    title            TEXT NOT NULL,
    body             TEXT NOT NULL DEFAULT '',
    area_id          UUID,
    link             TEXT NOT NULL DEFAULT '',
    first_seen_at    TIMESTAMPTZ NOT NULL,
    last_seen_at     TIMESTAMPTZ NOT NULL,
    escalation_level INTEGER NOT NULL DEFAULT 0,
    escalated_at     TIMESTAMPTZ,
    acknowledged_by  UUID,
    acknowledged_at  TIMESTAMPTZ,
    snoozed_until    TIMESTAMPTZ,
    snooze_reason    TEXT NOT NULL DEFAULT '',
    resolved_at      TIMESTAMPTZ,
    version          INTEGER NOT NULL DEFAULT 0,
    CHECK (snoozed_until IS NULL OR snooze_reason <> '')
);
CREATE INDEX IF NOT EXISTS maint_alerts_live_idx ON maint_alerts (resolved_at, priority);

CREATE TABLE IF NOT EXISTS maint_report_snapshots (
    id           UUID PRIMARY KEY,
    kind         TEXT NOT NULL CHECK (kind IN ('Morning', 'Evening', 'Weekly', 'Monthly')),
    period_key   TEXT NOT NULL,
    period_start DATE NOT NULL,
    taken_at     TIMESTAMPTZ NOT NULL,
    stats        JSONB NOT NULL,
    taken_by     UUID,
    UNIQUE (kind, period_key)
);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("DROP TABLE IF EXISTS maint_report_snapshots, maint_alerts;").await?;
        Ok(())
    }
}
