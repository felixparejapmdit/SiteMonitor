//! Construction portfolio preferences (Phase 27 / B2): each account's favourite projects and saved
//! views of the Projects page. Kept apart from Appearance (which is the look, not the data shown).
//! Ids of projects that later disappear are simply ignored when the page is drawn.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261228_000037_portfolio_prefs" }
}

const UP: &str = r#"
CREATE TABLE IF NOT EXISTS cp_portfolio_prefs (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    favorites UUID[] NOT NULL DEFAULT '{}' CHECK (cardinality(favorites) <= 500),
    views JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(views) = 'array'),
    version INT NOT NULL DEFAULT 1,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("DROP TABLE IF EXISTS cp_portfolio_prefs;").await?;
        Ok(())
    }
}
