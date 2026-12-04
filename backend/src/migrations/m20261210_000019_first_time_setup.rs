//! First-time setup: a fresh installation has no accounts until whoever
//! installs it creates the first Office Admin. This one-row table records that
//! setup is done, so it never reopens, not even if accounts later disappear.
//! Additive only: an installation that already has accounts is marked done,
//! and no account is changed.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261210_000019_first_time_setup"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "CREATE TABLE IF NOT EXISTS installation_setup (
                     id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
                     completed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
                     first_admin_id UUID
                 );
                 INSERT INTO installation_setup (id) SELECT 1 WHERE EXISTS (SELECT 1 FROM users) ON CONFLICT (id) DO NOTHING;",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("DROP TABLE IF EXISTS installation_setup;").await?;
        Ok(())
    }
}
