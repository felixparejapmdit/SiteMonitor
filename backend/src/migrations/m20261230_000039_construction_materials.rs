//! Construction materials (Phase 29 / B4). Additive; `down` drops what it added.
//!
//! - `inv_items`, `inv_locations`: the shared stock catalogue (D6: one `inv_` ledger, Construction first;
//!   Maintenance's `maint_work_materials` stays separate until it is integrated on purpose).
//! - `inv_movements`: the append-only ledger. Each row moves a quantity between buckets
//!   (Quarantine, OnHand, Issued, Consumed, Rejected; NULL = outside the estate).
//! - `inv_balances`: the stock per item, location, bucket and owning project (nil for pooled stock). It is
//!   written only by `services::inventory::post`, in the same transaction as its movement, under row locks;
//!   the CHECK keeps it from going below zero.
//! - `inv_reservations`: on-hand stock held for a project; what is free is on hand minus what is held.
//! - `cp_material_requirements`, `cp_procurement_plans`: what a project needs, when, and how it is bought.
//! - References into Financial (`bmp_boq_items`, `bmp_purchases`, `bmp_batches`) are checked when written but
//!   carry no foreign key: Financial deletes, re-imports, restores and truncates its own tables, and a key
//!   from here would block that (D3: Financial is not forked). A missing target reads as "no longer in Financial".

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261230_000039_construction_materials" }
}

const UP: &str = r#"
CREATE TABLE IF NOT EXISTS inv_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    code TEXT NOT NULL UNIQUE CHECK (code ~ '^[A-Z0-9][A-Z0-9._-]{0,29}$'),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    unit TEXT NOT NULL CHECK (length(unit) BETWEEN 1 AND 20),
    category TEXT NOT NULL DEFAULT '' CHECK (length(category) <= 60),
    active BOOLEAN NOT NULL DEFAULT true,
    version INT NOT NULL DEFAULT 1,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS inv_locations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL UNIQUE CHECK (length(name) BETWEEN 1 AND 120),
    kind TEXT NOT NULL CHECK (kind IN ('Site','Store')),
    work_item_id UUID REFERENCES work_items(id) ON DELETE RESTRICT,
    active BOOLEAN NOT NULL DEFAULT true,
    version INT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((kind = 'Site') = (work_item_id IS NOT NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS inv_locations_one_site ON inv_locations (work_item_id) WHERE kind = 'Site';

CREATE TABLE IF NOT EXISTS cp_material_requirements (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE RESTRICT,
    activity_id UUID REFERENCES cp_activities(id) ON DELETE RESTRICT,
    item_id UUID NOT NULL REFERENCES inv_items(id) ON DELETE RESTRICT,
    qty_e4 BIGINT NOT NULL CHECK (qty_e4 > 0),
    required_on DATE NOT NULL,
    bmp_boq_item_id UUID,
    notes TEXT NOT NULL DEFAULT '' CHECK (length(notes) <= 2000),
    archived_at TIMESTAMPTZ,
    version INT NOT NULL DEFAULT 1,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS cp_material_requirements_item ON cp_material_requirements (work_item_id, required_on);

CREATE TABLE IF NOT EXISTS cp_procurement_plans (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    requirement_id UUID NOT NULL REFERENCES cp_material_requirements(id) ON DELETE RESTRICT,
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE RESTRICT,
    item_id UUID NOT NULL REFERENCES inv_items(id) ON DELETE RESTRICT,
    qty_e4 BIGINT NOT NULL CHECK (qty_e4 > 0),
    lead_time_days INT NOT NULL DEFAULT 0 CHECK (lead_time_days BETWEEN 0 AND 730),
    inspection_days INT NOT NULL DEFAULT 0 CHECK (inspection_days BETWEEN 0 AND 90),
    buffer_days INT NOT NULL DEFAULT 0 CHECK (buffer_days BETWEEN 0 AND 90),
    state TEXT NOT NULL DEFAULT 'Planned' CHECK (state IN ('Planned','Requested','Approved','Ordered','Cancelled')),
    requested_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    requested_at TIMESTAMPTZ,
    approved_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    approved_at TIMESTAMPTZ,
    expected_on DATE,
    bmp_purchase_id UUID,
    reason TEXT NOT NULL DEFAULT '' CHECK (length(reason) <= 2000),
    version INT NOT NULL DEFAULT 1,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (approved_by IS NULL OR approved_by <> requested_by),
    CHECK (state IN ('Planned','Cancelled') OR requested_by IS NOT NULL),
    CHECK (state NOT IN ('Approved','Ordered') OR approved_by IS NOT NULL),
    CHECK (state <> 'Cancelled' OR reason <> '')
);

CREATE TABLE IF NOT EXISTS inv_reservations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    item_id UUID NOT NULL REFERENCES inv_items(id) ON DELETE RESTRICT,
    location_id UUID NOT NULL REFERENCES inv_locations(id) ON DELETE RESTRICT,
    work_item_id UUID NOT NULL REFERENCES work_items(id) ON DELETE RESTRICT,
    requirement_id UUID REFERENCES cp_material_requirements(id) ON DELETE RESTRICT,
    qty_e4 BIGINT NOT NULL CHECK (qty_e4 > 0),
    issued_e4 BIGINT NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT 'Active' CHECK (state IN ('Active','Released','Issued')),
    version INT NOT NULL DEFAULT 1,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (issued_e4 BETWEEN 0 AND qty_e4),
    CHECK (state = 'Released' OR (state = 'Issued') = (issued_e4 = qty_e4))
);
CREATE INDEX IF NOT EXISTS inv_reservations_key ON inv_reservations (item_id, location_id) WHERE state = 'Active';

CREATE TABLE IF NOT EXISTS inv_balances (
    item_id UUID NOT NULL REFERENCES inv_items(id) ON DELETE RESTRICT,
    location_id UUID NOT NULL REFERENCES inv_locations(id) ON DELETE RESTRICT,
    bucket TEXT NOT NULL CHECK (bucket IN ('Quarantine','OnHand','Issued','Consumed','Rejected')),
    work_item_id UUID NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000',
    qty_e4 BIGINT NOT NULL DEFAULT 0 CHECK (qty_e4 >= 0),
    PRIMARY KEY (item_id, location_id, bucket, work_item_id)
);

CREATE TABLE IF NOT EXISTS inv_movements (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    seq BIGINT GENERATED BY DEFAULT AS IDENTITY,
    kind TEXT NOT NULL CHECK (kind IN ('Receipt','Accept','Reject','Issue','Consume','Return','AdjustUp','AdjustDown','Transfer')),
    item_id UUID NOT NULL REFERENCES inv_items(id) ON DELETE RESTRICT,
    location_id UUID NOT NULL REFERENCES inv_locations(id) ON DELETE RESTRICT,
    to_location_id UUID REFERENCES inv_locations(id) ON DELETE RESTRICT,
    from_bucket TEXT CHECK (from_bucket IN ('Quarantine','OnHand','Issued','Consumed','Rejected')),
    to_bucket TEXT CHECK (to_bucket IN ('Quarantine','OnHand','Issued','Consumed','Rejected')),
    work_item_id UUID REFERENCES work_items(id) ON DELETE RESTRICT,
    activity_id UUID REFERENCES cp_activities(id) ON DELETE RESTRICT,
    plan_id UUID REFERENCES cp_procurement_plans(id) ON DELETE RESTRICT,
    reservation_id UUID REFERENCES inv_reservations(id) ON DELETE RESTRICT,
    bmp_batch_id UUID,
    qty_e4 BIGINT NOT NULL CHECK (qty_e4 > 0),
    reason TEXT NOT NULL DEFAULT '' CHECK (length(reason) <= 2000),
    client_event_id UUID NOT NULL UNIQUE,
    actor UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK (from_bucket IS NOT NULL OR to_bucket IS NOT NULL),
    CHECK ((kind = 'Transfer') = (to_location_id IS NOT NULL)),
    CHECK (kind NOT IN ('AdjustUp','AdjustDown','Reject') OR reason <> ''),
    CHECK (kind NOT IN ('Issue','Consume','Return') OR work_item_id IS NOT NULL)
);
CREATE INDEX IF NOT EXISTS inv_movements_item ON inv_movements (item_id, location_id, seq);
CREATE INDEX IF NOT EXISTS inv_movements_plan ON inv_movements (plan_id) WHERE plan_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS inv_movements_batch ON inv_movements (bmp_batch_id) WHERE bmp_batch_id IS NOT NULL;

DROP TRIGGER IF EXISTS inv_movements_append_only ON inv_movements;
CREATE TRIGGER inv_movements_append_only BEFORE UPDATE OR DELETE ON inv_movements
    FOR EACH ROW EXECUTE FUNCTION cp_append_only();
DROP TRIGGER IF EXISTS inv_items_touch ON inv_items;
CREATE TRIGGER inv_items_touch BEFORE UPDATE ON inv_items FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS inv_locations_touch ON inv_locations;
CREATE TRIGGER inv_locations_touch BEFORE UPDATE ON inv_locations FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS cp_material_requirements_touch ON cp_material_requirements;
CREATE TRIGGER cp_material_requirements_touch BEFORE UPDATE ON cp_material_requirements FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS cp_procurement_plans_touch ON cp_procurement_plans;
CREATE TRIGGER cp_procurement_plans_touch BEFORE UPDATE ON cp_procurement_plans FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
DROP TRIGGER IF EXISTS inv_reservations_touch ON inv_reservations;
CREATE TRIGGER inv_reservations_touch BEFORE UPDATE ON inv_reservations FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION cp_touch();
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS inv_movements;
                 DROP TABLE IF EXISTS inv_balances;
                 DROP TABLE IF EXISTS inv_reservations;
                 DROP TABLE IF EXISTS cp_procurement_plans;
                 DROP TABLE IF EXISTS cp_material_requirements;
                 DROP TABLE IF EXISTS inv_locations;
                 DROP TABLE IF EXISTS inv_items;",
            )
            .await?;
        Ok(())
    }
}
