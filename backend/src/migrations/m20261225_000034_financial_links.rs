//! Approved cross-workspace links (Phase 17, D-93): a Construction project names at most one Financial project,
//! and a Residential replacement request names at most one Financial purchase. A link is a reference and nothing
//! more: it never moves or changes a figure. Additive; `down` drops both tables.
//! A linked project or purchase can't be deleted (`ON DELETE RESTRICT`); deleting the operational record frees the link.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261225_000034_financial_links" }
}

pub const UP: &str = r#"
CREATE TABLE IF NOT EXISTS fin_work_links (
    work_item_id   UUID PRIMARY KEY REFERENCES work_items(id) ON DELETE CASCADE,
    bmp_project_id UUID NOT NULL REFERENCES bmp_projects(id) ON DELETE RESTRICT,
    linked_by      UUID REFERENCES users(id) ON DELETE SET NULL,
    linked_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS fin_work_links_project ON fin_work_links (bmp_project_id);
CREATE TABLE IF NOT EXISTS fin_replacement_links (
    replacement_id  UUID PRIMARY KEY REFERENCES res_replacement_requests(id) ON DELETE CASCADE,
    bmp_purchase_id UUID NOT NULL REFERENCES bmp_purchases(id) ON DELETE RESTRICT,
    linked_by       UUID REFERENCES users(id) ON DELETE SET NULL,
    linked_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS fin_replacement_links_purchase ON fin_replacement_links (bmp_purchase_id);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared("DROP TABLE IF EXISTS fin_replacement_links; DROP TABLE IF EXISTS fin_work_links;").await?;
        Ok(())
    }
}
