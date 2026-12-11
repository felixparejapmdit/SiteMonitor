//! Financial workspace entry is additive. Only the account's remembered
//! workspace changes: operational records keep their two-domain CHECKs.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261219_000028_financial_workspace"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE users DROP CONSTRAINT IF EXISTS users_last_workspace_check; \
             ALTER TABLE users ADD CONSTRAINT users_last_workspace_check \
             CHECK (last_workspace IN ('Construction', 'Maintenance', 'Financial'));",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "UPDATE users SET last_workspace = NULL WHERE last_workspace = 'Financial'; \
             ALTER TABLE users DROP CONSTRAINT IF EXISTS users_last_workspace_check; \
             ALTER TABLE users ADD CONSTRAINT users_last_workspace_check \
             CHECK (last_workspace IN ('Construction', 'Maintenance'));",
            )
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    #[tokio::test]
    async fn financial_only_widens_the_remembered_workspace_constraint() {
        let Some(db) = crate::testdb::connect().await else {
            return;
        };
        let rows = db.query_all(Statement::from_string(DbBackend::Postgres,
            "SELECT c.conrelid::regclass::text AS table_name, c.conname::text AS name, pg_get_constraintdef(c.oid) AS rule \
             FROM pg_constraint c WHERE c.contype = 'c' AND c.connamespace = current_schema()::regnamespace \
             AND c.conrelid IN ('users'::regclass, 'work_items'::regclass, 'estate_agenda_items'::regclass, \
                              'decision_alerts'::regclass, 'domain_reviews'::regclass, 'notifications'::regclass)",
        )).await.unwrap();
        let allowing: Vec<_> = rows
            .iter()
            .filter(|r| {
                r.try_get::<String>("", "rule")
                    .unwrap()
                    .contains("Financial")
            })
            .collect();
        assert_eq!(
            allowing.len(),
            1,
            "operational record domains must not start accepting Financial"
        );
        assert_eq!(
            allowing[0].try_get::<String>("", "table_name").unwrap(),
            "users"
        );
        assert_eq!(
            allowing[0].try_get::<String>("", "name").unwrap(),
            "users_last_workspace_check"
        );
    }
}
