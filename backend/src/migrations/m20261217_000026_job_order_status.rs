//! A CHECK on `job_order_requests.status`: every job order list reads it as an
//! enum, so one bad value (from a package or an import) would fail them all.
//!
//! Also drops the write replies kept so far: from now on they are kept sealed
//! with the personnel key (`crate::idempotency`), and the older ones are plain
//! text. Only the repeat window is lost: a write still queued on a phone may be
//! saved twice, once.

use sea_orm_migration::prelude::*;

use crate::enum_checks::{check_sql, Frozen};

/// This migration's CHECK, frozen (see migration 22).
pub(super) const COLUMNS: &Frozen = &[("job_order_requests", "status", &["Pending", "Approved", "Rejected"])];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261217_000026_job_order_status"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(&check_sql(COLUMNS)).await?;
        db.execute_unprepared("DELETE FROM idempotency_keys").await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The purged replies stay gone: nothing needs them.
        manager
            .get_connection()
            .execute_unprepared("ALTER TABLE job_order_requests DROP CONSTRAINT IF EXISTS job_order_requests_status_valid;")
            .await?;
        Ok(())
    }
}
