//! Profile changes a Maytungkulin asks for, waiting for the office (Phase 06).
//! The values themselves are sealed with the personnel key, like the worker
//! records; `fields` names what changed (no values) for lists and the audit.
//! Kept per installation, not in database packages (`tables.rs`). Additive only.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261216_000025_profile_requests"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE TABLE IF NOT EXISTS profile_change_requests (
    id                UUID PRIMARY KEY,
    -- No foreign key, as for users.worker_id (migration 24).
    worker_id         UUID NOT NULL,
    requested_by      UUID REFERENCES users(id) ON DELETE SET NULL,
    requested_by_name TEXT NOT NULL,
    requested_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Sealed JSON: {"worker_name", "changes": [{field, old, new}], "reason"}.
    data              JSONB NOT NULL,
    fields            TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'Pending' CHECK (status IN ('Pending', 'Approved', 'Rejected')),
    reviewed_by       UUID REFERENCES users(id) ON DELETE SET NULL,
    reviewer_name     TEXT,
    decided_at        TIMESTAMPTZ,
    decision_note     TEXT NOT NULL DEFAULT '',
    CHECK ((status = 'Pending') = (decided_at IS NULL))
);
-- One waiting request per worker: a second one would race the first.
CREATE UNIQUE INDEX IF NOT EXISTS profile_change_requests_one_pending ON profile_change_requests (worker_id) WHERE status = 'Pending';
CREATE INDEX IF NOT EXISTS profile_change_requests_by_idx ON profile_change_requests (requested_by, requested_at DESC);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("DROP TABLE IF EXISTS profile_change_requests;").await?;
        Ok(())
    }
}
