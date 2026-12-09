//! Additive Financial schema (Phase 13A, D-75/D-76): the BMP V3.3 records as typed tables beside an
//! exact sealed raw archive, a review queue and an append-only audit trail. Only the V3.3 importer
//! writes them so far; `/api/financial/*` reads them.
//!
//! Money is `BIGINT *_cents` and quantity `BIGINT *_e4` (ten-thousandths); there are no floats.
//! Columns named `*_sealed` hold personnel-key sealed JSON (`services::vault::BMP_SEALED`).
//! `bmp_audit_events.actor` has no foreign key on purpose (like `res_audit_events`): the table is
//! append-only, and `ON DELETE SET NULL` would update its rows.
//! `down` drops only the tables and the function this migration adds.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &[
    "bmp_attachments", "bmp_batches", "bmp_charges", "bmp_purchase_boq", "bmp_incomes", "bmp_purchases", "bmp_boq_items", "bmp_projects",
    "bmp_audit_events", "bmp_review_items", "bmp_raw_records", "bmp_import_batches",
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261224_000033_financial" }
}

pub const UP: &str = r#"
CREATE TABLE IF NOT EXISTS bmp_import_batches (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_name TEXT NOT NULL,
    source_sha256 TEXT NOT NULL,
    approved_override BOOLEAN NOT NULL DEFAULT false,
    schema_version TEXT NOT NULL,
    export_scope TEXT,
    counts JSONB NOT NULL DEFAULT '{}'::jsonb,
    coverage JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS bmp_raw_records (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    first_batch_id UUID NOT NULL REFERENCES bmp_import_batches(id),
    last_batch_id UUID NOT NULL REFERENCES bmp_import_batches(id),
    collection TEXT NOT NULL,
    source_key TEXT NOT NULL,
    ordinal INT NOT NULL,
    raw_sha256 TEXT NOT NULL,
    raw_sealed JSONB NOT NULL,
    UNIQUE (collection, source_key, raw_sha256)
);
CREATE INDEX IF NOT EXISTS bmp_raw_records_key_idx ON bmp_raw_records (collection, source_key);
CREATE TABLE IF NOT EXISTS bmp_review_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    batch_id UUID NOT NULL REFERENCES bmp_import_batches(id),
    kind TEXT NOT NULL CHECK (kind IN ('UnknownKey','UnknownCollection','BadType','BadDate','BadAmount','BadQuantity','BadStage','BadCategory','BadAttachment','BadAuditRow','RoundedAmount','RoundedQuantity','BrokenReference','AmbiguousFullPayment','MissingFlag','UndatedPayment','EstimateMismatch','Duplicate','SourceMismatch','Overpaid')),
    collection TEXT NOT NULL,
    source_key TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'Open' CHECK (status IN ('Open','Resolved')),
    reason_sealed JSONB,
    resolved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    resolved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (status = 'Open' OR (resolved_at IS NOT NULL AND reason_sealed IS NOT NULL)),
    UNIQUE (kind, collection, source_key)
);
CREATE INDEX IF NOT EXISTS bmp_review_items_status_idx ON bmp_review_items (status, kind);
CREATE TABLE IF NOT EXISTS bmp_audit_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    at TIMESTAMPTZ NOT NULL DEFAULT now(),
    origin TEXT NOT NULL DEFAULT 'native' CHECK (origin IN ('import','native')),
    source_id TEXT,
    actor UUID,
    legacy_actor TEXT,
    project_id UUID,
    project_source_id TEXT,
    entity_type TEXT NOT NULL CHECK (entity_type IN ('project','boq','purchase','income','charge','batch','attachment','import','review')),
    entity_id UUID,
    entity_source_id TEXT,
    action TEXT NOT NULL CHECK (action IN ('CREATE','UPDATE','DELETE','IMPORT','RESOLVE','CLOSEOUT','REOPEN')),
    summary_sealed JSONB,
    diff_sealed JSONB,
    before_sealed JSONB,
    after_sealed JSONB,
    reason_sealed JSONB
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_audit_events_source_idx ON bmp_audit_events (origin, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_audit_events_project_idx ON bmp_audit_events (project_id, at DESC);
CREATE INDEX IF NOT EXISTS bmp_audit_events_entity_idx ON bmp_audit_events (entity_type, entity_id);
CREATE OR REPLACE FUNCTION bmp_audit_events_immutable() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'bmp_audit_events is append-only';
END;
$$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS bmp_audit_events_append_only ON bmp_audit_events;
CREATE TRIGGER bmp_audit_events_append_only BEFORE UPDATE OR DELETE ON bmp_audit_events
    FOR EACH ROW EXECUTE FUNCTION bmp_audit_events_immutable();
CREATE TABLE IF NOT EXISTS bmp_projects (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    name TEXT NOT NULL,
    client_sealed JSONB,
    scope TEXT,
    start_date DATE,
    start_date_raw TEXT,
    status TEXT CHECK (status IS NULL OR status IN ('active','audited','completed')),
    audited_at TIMESTAMPTZ,
    audited_at_raw TEXT,
    closed_at TIMESTAMPTZ,
    closed_at_raw TEXT,
    audited_by_sealed JSONB,
    return_ref_sealed JSONB,
    closeout_notes_sealed JSONB,
    returned_cents BIGINT CHECK (returned_cents IS NULL OR returned_cents >= 0),
    source_created_at TIMESTAMPTZ,
    source_created_at_raw TEXT,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin <> 'native' OR status IS NOT NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_projects_source_idx ON bmp_projects (origin, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_projects_created_idx ON bmp_projects (source_created_at, created_at);
CREATE TABLE IF NOT EXISTS bmp_boq_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    item_name TEXT NOT NULL,
    category TEXT CHECK (category IS NULL OR category IN ('Common Construction Materials','Special Materials')),
    quantity_e4 BIGINT CHECK (quantity_e4 IS NULL OR quantity_e4 > 0),
    unit TEXT,
    est_unit_cents BIGINT CHECK (est_unit_cents IS NULL OR est_unit_cents >= 0),
    est_total_cents BIGINT CHECK (est_total_cents IS NULL OR est_total_cents >= 0),
    sort_order INT,
    source_created_at TIMESTAMPTZ,
    source_created_at_raw TEXT,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin <> 'native' OR (quantity_e4 IS NOT NULL AND est_unit_cents IS NOT NULL AND est_total_cents IS NOT NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_boq_items_source_idx ON bmp_boq_items (origin, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_boq_items_project_idx ON bmp_boq_items (project_id, sort_order);
CREATE TABLE IF NOT EXISTS bmp_purchases (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    item_name TEXT NOT NULL,
    supplier TEXT,
    actual_cents BIGINT CHECK (actual_cents IS NULL OR actual_cents >= 0),
    discount_cents BIGINT CHECK (discount_cents IS NULL OR discount_cents >= 0),
    stage TEXT CHECK (stage IS NULL OR stage IN ('quote','deposit','delivered','paid')),
    delivery_date DATE,
    delivery_date_raw TEXT,
    down_cents BIGINT CHECK (down_cents IS NULL OR down_cents >= 0),
    down_date DATE,
    down_date_raw TEXT,
    full_cents BIGINT CHECK (full_cents IS NULL OR full_cents >= 0),
    full_date DATE,
    full_date_raw TEXT,
    full_includes_charges BOOLEAN,
    source_created_at TIMESTAMPTZ,
    source_created_at_raw TEXT,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin <> 'native' OR (full_includes_charges IS NOT NULL AND stage IS NOT NULL AND actual_cents IS NOT NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_purchases_source_idx ON bmp_purchases (origin, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_purchases_stage_idx ON bmp_purchases (project_id, stage);
CREATE INDEX IF NOT EXISTS bmp_purchases_delivery_idx ON bmp_purchases (project_id, delivery_date);
CREATE INDEX IF NOT EXISTS bmp_purchases_down_idx ON bmp_purchases (project_id, down_date);
CREATE INDEX IF NOT EXISTS bmp_purchases_full_idx ON bmp_purchases (project_id, full_date);
CREATE TABLE IF NOT EXISTS bmp_purchase_boq (
    purchase_id UUID NOT NULL REFERENCES bmp_purchases(id) ON DELETE CASCADE,
    boq_item_id UUID NOT NULL REFERENCES bmp_boq_items(id),
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    ordinal INT NOT NULL DEFAULT 0,
    PRIMARY KEY (purchase_id, boq_item_id)
);
CREATE INDEX IF NOT EXISTS bmp_purchase_boq_project_idx ON bmp_purchase_boq (project_id);
CREATE INDEX IF NOT EXISTS bmp_purchase_boq_item_idx ON bmp_purchase_boq (boq_item_id);
CREATE TABLE IF NOT EXISTS bmp_charges (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    purchase_id UUID NOT NULL REFERENCES bmp_purchases(id) ON DELETE CASCADE,
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    charge_date DATE,
    charge_date_raw TEXT,
    description TEXT NOT NULL,
    amount_cents BIGINT NOT NULL CHECK (amount_cents > 0),
    paid BOOLEAN,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin <> 'native' OR paid IS NOT NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_charges_source_idx ON bmp_charges (purchase_id, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_charges_project_idx ON bmp_charges (project_id, charge_date);
CREATE INDEX IF NOT EXISTS bmp_charges_purchase_idx ON bmp_charges (purchase_id);
CREATE TABLE IF NOT EXISTS bmp_batches (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    purchase_id UUID NOT NULL REFERENCES bmp_purchases(id) ON DELETE CASCADE,
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    quantity_e4 BIGINT NOT NULL CHECK (quantity_e4 > 0),
    unit TEXT,
    delivery_date DATE,
    delivery_date_raw TEXT,
    received BOOLEAN,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin <> 'native' OR received IS NOT NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_batches_source_idx ON bmp_batches (purchase_id, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_batches_project_idx ON bmp_batches (project_id, delivery_date);
CREATE INDEX IF NOT EXISTS bmp_batches_purchase_idx ON bmp_batches (purchase_id);
CREATE TABLE IF NOT EXISTS bmp_incomes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT,
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    amount_cents BIGINT CHECK (amount_cents IS NULL OR amount_cents >= 0),
    income_date DATE,
    income_date_raw TEXT,
    source_sealed JSONB,
    category TEXT,
    notes_sealed JSONB,
    original_id TEXT,
    source_created_at TIMESTAMPTZ,
    source_created_at_raw TEXT,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin <> 'native' OR amount_cents IS NOT NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS bmp_incomes_source_idx ON bmp_incomes (origin, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bmp_incomes_project_idx ON bmp_incomes (project_id, income_date);
CREATE TABLE IF NOT EXISTS bmp_attachments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    origin TEXT NOT NULL CHECK (origin IN ('import','native')),
    version INT NOT NULL DEFAULT 1,
    owner_type TEXT NOT NULL CHECK (owner_type IN ('purchase','income')),
    owner_id UUID NOT NULL,
    project_id UUID NOT NULL REFERENCES bmp_projects(id),
    ordinal INT NOT NULL,
    file_name TEXT NOT NULL,
    content_type TEXT,
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    stored BOOLEAN NOT NULL DEFAULT false,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (owner_type, owner_id, ordinal)
);
CREATE INDEX IF NOT EXISTS bmp_attachments_project_idx ON bmp_attachments (project_id);
CREATE INDEX IF NOT EXISTS bmp_attachments_sha_idx ON bmp_attachments (sha256);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let drops: String = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t} CASCADE;")).collect();
        manager.get_connection().execute_unprepared(&format!("{drops} DROP FUNCTION IF EXISTS bmp_audit_events_immutable();")).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_in_the_sql_is_listed_for_down_and_the_registry() {
        let mut created: Vec<&str> = UP.lines().filter_map(|l| l.strip_prefix("CREATE TABLE IF NOT EXISTS ")).map(|l| l.trim_end_matches(" (")).collect();
        let mut listed = TABLES.to_vec();
        listed.sort();
        created.sort();
        assert_eq!(listed, created);
        let registry = crate::tables::package();
        assert!(TABLES.iter().all(|t| registry.contains(t)), "register every bmp_ table in tables::ALL");
        assert!(crate::services::vault::BMP_SEALED.iter().all(|(t, _)| TABLES.contains(t)));
    }

    #[test]
    fn the_review_kinds_in_the_check_are_the_shared_list() {
        let check = UP.split("kind TEXT NOT NULL CHECK (kind IN (").nth(1).and_then(|s| s.split("))").next()).unwrap();
        let in_sql: Vec<&str> = check.split(',').map(|k| k.trim().trim_matches('\'')).collect();
        assert_eq!(in_sql, shared::financial::REVIEW_KINDS);
        let cats = UP.split("category IN (").nth(1).and_then(|s| s.split(')').next()).unwrap();
        let cats: Vec<&str> = cats.split(',').map(|k| k.trim().trim_matches('\'')).collect();
        assert_eq!(cats, shared::financial::BOQ_CATEGORIES);
    }

    #[test]
    fn every_table_with_a_project_has_an_index_that_starts_with_it() {
        // BMP V3.3 had no secondary indexes and read every record on each load.
        let mut with_project = 0;
        for t in TABLES {
            let body = UP.split(&format!("CREATE TABLE IF NOT EXISTS {t} (")).nth(1).and_then(|s| s.split("\n);").next()).unwrap();
            if body.lines().any(|l| l.trim_start().starts_with("project_id ")) {
                with_project += 1;
                assert!(UP.contains(&format!("ON {t} (project_id")), "{t} has project_id but no index that starts with it");
            }
        }
        assert_eq!(with_project, 8);
    }

    #[test]
    fn every_mapped_column_of_the_field_map_exists() {
        use shared::financial::{Dest, FIELDS};
        for f in FIELDS {
            match f.dest {
                Dest::Column(tc) => {
                    let (table, column) = tc.split_once('.').unwrap();
                    let body = UP.split(&format!("CREATE TABLE IF NOT EXISTS {table} (")).nth(1).and_then(|s| s.split("\n);").next()).unwrap_or_else(|| panic!("{} names a table that doesn't exist", f.row));
                    assert!(body.lines().any(|l| l.trim_start().starts_with(&format!("{column} "))), "{}: {tc} is not a column", f.row);
                }
                Dest::Folded(table) => assert!(TABLES.contains(&table), "{}: {table}", f.row),
                Dest::RawOnly => {}
            }
        }
    }
}
