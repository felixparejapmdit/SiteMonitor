//! Office Staff and Maytungkulin roles (D-01), the account-to-worker link
//! (D-02) and personal notices. Additive only.
//!
//! `users.worker_id` has no foreign key on purpose: restores and Replace imports
//! delete and re-insert workers under the same ids, and Clear data truncates
//! them. A foreign key would either unlink every Maytungkulin on each of those
//! (`ON DELETE SET NULL`) or make them fail (`TRUNCATE` refuses a referenced
//! table). The portal checks at every request that the linked worker exists.

use sea_orm_migration::prelude::*;

use crate::enum_checks::{check_sql, Frozen};

const FIVE_ROLES: &[&str] = &["VipClient", "OfficeAdmin", "SiteMonitor", "OfficeStaff", "Maytungkulin"];

/// This migration's own CHECKs, frozen (see migration 22).
pub(super) const COLUMNS: &Frozen = &[("notifications", "audience", FIVE_ROLES), ("users", "role", FIVE_ROLES)];

/// Migration 22's audience list, put back by `down`.
const BEFORE: &Frozen = &[("notifications", "audience", &["VipClient", "OfficeAdmin", "SiteMonitor"])];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261215_000024_roles_worker_link"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        // `users.role` and `notifications.audience` take five roles; the old
        // three-role CHECK goes once the new one is in.
        db.execute_unprepared(&check_sql(COLUMNS)).await?;
        db.execute_unprepared(
            r#"
ALTER TABLE users DROP CONSTRAINT IF EXISTS users_role_check;
ALTER TABLE users ADD COLUMN IF NOT EXISTS worker_id UUID;
CREATE UNIQUE INDEX IF NOT EXISTS users_worker_id_key ON users (worker_id) WHERE worker_id IS NOT NULL;
ALTER TABLE notifications ADD COLUMN IF NOT EXISTS recipient_id UUID REFERENCES users(id) ON DELETE CASCADE;
CREATE INDEX IF NOT EXISTS notifications_recipient_idx ON notifications (recipient_id) WHERE recipient_id IS NOT NULL;
"#,
        )
        .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        // The three-role CHECKs again; this fails while an account has a new role (change it first).
        db.execute_unprepared(&check_sql(BEFORE)).await?;
        db.execute_unprepared(
            "ALTER TABLE users DROP CONSTRAINT IF EXISTS users_role_valid;
             ALTER TABLE users DROP CONSTRAINT IF EXISTS users_role_check;
             ALTER TABLE users ADD CONSTRAINT users_role_check CHECK (role IN ('VipClient', 'OfficeAdmin', 'SiteMonitor'));
             DROP INDEX IF EXISTS notifications_recipient_idx;
             ALTER TABLE notifications DROP COLUMN IF EXISTS recipient_id;
             DROP INDEX IF EXISTS users_worker_id_key;
             ALTER TABLE users DROP COLUMN IF EXISTS worker_id;",
        )
        .await?;
        Ok(())
    }
}
