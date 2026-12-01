//! Construction and Maintenance workspaces. Additive only: a nullable domain on
//! the records a workspace owns (projects, their schedule items and notices),
//! the account's last workspace, an admin review queue for records that can't
//! be classified with certainty, and an append-only log of every domain change.
//! Children of a project (phases, photos, issues, handover, timeline, crew
//! ledger) take the project's domain and get no column of their own.
//! The backfill runs in `services::domains::reconcile` (idempotent, at start-up).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261202_000011_workspaces"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
ALTER TABLE work_items ADD COLUMN IF NOT EXISTS domain TEXT CHECK (domain IN ('Construction', 'Maintenance'));
ALTER TABLE estate_agenda_items ADD COLUMN IF NOT EXISTS domain TEXT CHECK (domain IN ('Construction', 'Maintenance'));
ALTER TABLE notifications ADD COLUMN IF NOT EXISTS domain TEXT CHECK (domain IN ('Construction', 'Maintenance'));
ALTER TABLE users ADD COLUMN IF NOT EXISTS last_workspace TEXT CHECK (last_workspace IN ('Construction', 'Maintenance'));
CREATE INDEX IF NOT EXISTS work_items_domain_idx ON work_items (domain);
CREATE INDEX IF NOT EXISTS estate_agenda_items_domain_idx ON estate_agenda_items (domain);
CREATE INDEX IF NOT EXISTS notifications_domain_idx ON notifications (domain);

-- Records that need a person to decide their workspace.
CREATE TABLE IF NOT EXISTS domain_reviews (
    table_name     TEXT NOT NULL,
    record_id      UUID NOT NULL,
    title          TEXT NOT NULL DEFAULT '',
    reason         TEXT NOT NULL,
    status         TEXT NOT NULL DEFAULT 'Pending' CHECK (status IN ('Pending', 'Decided')),
    decided_domain TEXT CHECK (decided_domain IN ('Construction', 'Maintenance')),
    decided_by     UUID,
    decided_at     TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (table_name, record_id)
);

-- Every domain assignment made by a person, never edited or deleted.
CREATE TABLE IF NOT EXISTS domain_changes (
    id          UUID PRIMARY KEY,
    table_name  TEXT NOT NULL,
    record_id   UUID NOT NULL,
    from_domain TEXT,
    to_domain   TEXT NOT NULL,
    reason      TEXT NOT NULL,
    changed_by  UUID,
    changed_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS domain_changes_record_idx ON domain_changes (table_name, record_id);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS domain_changes; DROP TABLE IF EXISTS domain_reviews; \
                 ALTER TABLE users DROP COLUMN IF EXISTS last_workspace; \
                 ALTER TABLE notifications DROP COLUMN IF EXISTS domain; \
                 ALTER TABLE estate_agenda_items DROP COLUMN IF EXISTS domain; \
                 ALTER TABLE work_items DROP COLUMN IF EXISTS domain;",
            )
            .await?;
        Ok(())
    }
}
