//! Job order print requests: someone who may print job orders but not approve
//! them asks first, and an approver approves or rejects (additive only).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261212_000021_job_order_requests"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE TABLE IF NOT EXISTS job_order_requests (
    id                UUID PRIMARY KEY,
    -- Exactly what the print view prints: people (none = everyone), date, scope, signatory.
    batch             JSONB NOT NULL,
    requested_by      UUID NOT NULL,
    requested_by_name TEXT NOT NULL DEFAULT '',
    requested_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    status            TEXT NOT NULL DEFAULT 'Pending',
    decided_by_name   TEXT,
    decided_at        TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS job_order_requests_status_idx ON job_order_requests (status, requested_at DESC);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("DROP TABLE IF EXISTS job_order_requests;").await?;
        Ok(())
    }
}
