//! Personnel profile schema v2 adds typed deployment and canonical zone fields.
//! Their values remain encrypted; backfill runs after the personnel key loads.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261126_000010_worker_deployment"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(
            "ALTER TABLE workers ADD COLUMN IF NOT EXISTS profile_schema_version SMALLINT NOT NULL DEFAULT 1;"
        ).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("ALTER TABLE workers DROP COLUMN IF EXISTS profile_schema_version;").await?;
        Ok(())
    }
}
