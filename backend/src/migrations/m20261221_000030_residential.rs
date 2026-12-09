//! Additive Residential schema: an exact raw archive of the Residential export, typed
//! tables beside it, a review queue and an append-only audit trail. No routes read these yet.
//! Columns named `*_sealed` hold personnel-key sealed JSON (`services::vault`).
//! `res_people.worker_id` has no foreign key on purpose: Clear data and package restore
//! truncate or delete `workers`, which a reference would block.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &[
    "res_replacement_followups", "res_replacement_requests", "res_planned_task_rooms", "res_planned_tasks",
    "res_reminders", "res_access_requests", "res_work_order_tasks", "res_work_order_rooms", "res_work_orders",
    "res_equipment", "res_task_presets", "res_activity_types", "res_people", "res_room_aliases", "res_rooms",
    "res_zones", "res_audit_events", "res_review_items", "res_raw_records", "res_import_batches",
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261221_000030_residential" }
}

const UP: &str = r#"
CREATE TABLE IF NOT EXISTS res_import_batches (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_name TEXT NOT NULL,
    source_sha256 TEXT NOT NULL,
    approved_override BOOLEAN NOT NULL DEFAULT false,
    schema_version INT NOT NULL,
    exported_at TIMESTAMPTZ,
    exported_at_raw TEXT,
    source_serial TEXT,
    counts JSONB NOT NULL DEFAULT '{}'::jsonb,
    coverage JSONB NOT NULL DEFAULT '{}'::jsonb,
    reconciliation JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS res_raw_records (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    first_batch_id UUID NOT NULL REFERENCES res_import_batches(id),
    last_batch_id UUID NOT NULL REFERENCES res_import_batches(id),
    collection TEXT NOT NULL,
    source_key TEXT NOT NULL,
    ordinal INT NOT NULL,
    raw_sha256 TEXT NOT NULL,
    raw_sealed JSONB NOT NULL,
    UNIQUE (collection, source_key, raw_sha256)
);
CREATE INDEX IF NOT EXISTS res_raw_records_key_idx ON res_raw_records (collection, source_key);
CREATE TABLE IF NOT EXISTS res_review_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    batch_id UUID NOT NULL REFERENCES res_import_batches(id),
    collection TEXT NOT NULL,
    source_key TEXT NOT NULL,
    rule TEXT NOT NULL CHECK (rule IN ('UnmappedZone','UnmappedRoom','UnresolvedAsset','UnresolvedActivity','OrphanTask','IncompleteTaskUnderCompleted','NameMatch','MissingSupervisor','StaleReminder','DefectNote','UnknownKey','UnknownCollection','BadTimestamp','Duplicate')),
    detail TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'Open' CHECK (status IN ('Open','Resolved')),
    resolution TEXT,
    resolved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    resolved_at TIMESTAMPTZ,
    UNIQUE (rule, collection, source_key)
);
CREATE TABLE IF NOT EXISTS res_audit_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    at TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor UUID,
    entity TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    action TEXT NOT NULL,
    before JSONB,
    after JSONB,
    reason TEXT NOT NULL DEFAULT ''
);
CREATE OR REPLACE FUNCTION res_audit_events_immutable() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'res_audit_events is append-only';
END;
$$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS res_audit_events_append_only ON res_audit_events;
CREATE TRIGGER res_audit_events_append_only BEFORE UPDATE OR DELETE ON res_audit_events
    FOR EACH ROW EXECUTE FUNCTION res_audit_events_immutable();
CREATE TABLE IF NOT EXISTS res_zones (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    level TEXT,
    sort_order INT,
    overdue_threshold_days INT,
    warning_threshold_days INT,
    historical BOOLEAN NOT NULL DEFAULT false,
    spatial_area_id UUID REFERENCES spatial_areas(id) ON DELETE SET NULL
);
CREATE TABLE IF NOT EXISTS res_rooms (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    zone_code TEXT NOT NULL,
    zone_id UUID REFERENCES res_zones(id),
    label_sealed JSONB NOT NULL,
    sort_order INT NOT NULL,
    UNIQUE (zone_code, sort_order)
);
CREATE TABLE IF NOT EXISTS res_room_aliases (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    room_id UUID NOT NULL REFERENCES res_rooms(id),
    alias_sealed JSONB NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('directory','order','plan','equipment'))
);
CREATE TABLE IF NOT EXISTS res_people (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    kind TEXT NOT NULL CHECK (kind IN ('Technician','Guard')),
    source_key TEXT NOT NULL,
    name_sealed JSONB NOT NULL,
    active BOOLEAN NOT NULL DEFAULT false,
    worker_id UUID,
    UNIQUE (kind, source_key)
);
CREATE TABLE IF NOT EXISTS res_activity_types (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    name TEXT,
    icon TEXT,
    sort_order INT
);
CREATE TABLE IF NOT EXISTS res_task_presets (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    activity_type_id UUID REFERENCES res_activity_types(id),
    label TEXT,
    sort_order INT
);
CREATE TABLE IF NOT EXISTS res_equipment (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    zone_id UUID REFERENCES res_zones(id),
    room_id UUID REFERENCES res_rooms(id),
    room_raw_sealed JSONB,
    label TEXT,
    category TEXT,
    brand TEXT,
    serial_or_batch TEXT,
    quantity INT,
    status TEXT,
    install_date DATE,
    install_date_raw TEXT,
    eol_date DATE,
    eol_date_raw TEXT,
    lifespan_days INT,
    installed_by_sealed JSONB,
    notes_sealed JSONB,
    parts JSONB NOT NULL DEFAULT '[]'::jsonb
);
CREATE INDEX IF NOT EXISTS res_equipment_zone_idx ON res_equipment (zone_id);
CREATE INDEX IF NOT EXISTS res_equipment_room_idx ON res_equipment (room_id);
CREATE TABLE IF NOT EXISTS res_work_orders (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    zone_id UUID REFERENCES res_zones(id),
    zone_wide BOOLEAN NOT NULL DEFAULT false,
    activity_type_id UUID REFERENCES res_activity_types(id),
    status TEXT,
    import_status TEXT NOT NULL CHECK (import_status IN ('historical_completed','historical_open')),
    scheduled_date DATE,
    scheduled_date_raw TEXT,
    start_time_raw TEXT,
    end_time_raw TEXT,
    completed_at TIMESTAMPTZ,
    completed_at_raw TEXT,
    source_created_at TIMESTAMPTZ,
    source_created_at_raw TEXT,
    estimated_minutes INT,
    notes_sealed JSONB,
    technician_names_sealed JSONB
);
CREATE INDEX IF NOT EXISTS res_work_orders_zone_idx ON res_work_orders (zone_id, status, scheduled_date);
CREATE TABLE IF NOT EXISTS res_work_order_rooms (
    work_order_id UUID NOT NULL REFERENCES res_work_orders(id) ON DELETE CASCADE,
    ordinal INT NOT NULL,
    room_id UUID REFERENCES res_rooms(id),
    room_raw_sealed JSONB NOT NULL,
    PRIMARY KEY (work_order_id, ordinal)
);
CREATE TABLE IF NOT EXISTS res_work_order_tasks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    work_order_id UUID REFERENCES res_work_orders(id),
    label TEXT,
    sort_order INT,
    status TEXT,
    equipment_id UUID REFERENCES res_equipment(id),
    equipment_source_id TEXT,
    equipment_label TEXT,
    equipment_action TEXT,
    equipment_action_custom TEXT
);
CREATE INDEX IF NOT EXISTS res_work_order_tasks_order_idx ON res_work_order_tasks (work_order_id);
CREATE TABLE IF NOT EXISTS res_access_requests (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    work_order_id UUID REFERENCES res_work_orders(id),
    approved BOOLEAN,
    requested_at TIMESTAMPTZ,
    requested_at_raw TEXT,
    responded_at TIMESTAMPTZ,
    responded_at_raw TEXT,
    reminder_at TIMESTAMPTZ,
    reminder_at_raw TEXT,
    reminder_dismissed BOOLEAN,
    guard_id UUID REFERENCES res_people(id),
    requested_guard_sealed JSONB,
    responder_sealed JSONB,
    notes_sealed JSONB
);
CREATE INDEX IF NOT EXISTS res_access_requests_order_idx ON res_access_requests (work_order_id);
CREATE TABLE IF NOT EXISTS res_reminders (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    approval_id UUID REFERENCES res_access_requests(id),
    work_order_id UUID REFERENCES res_work_orders(id),
    created_at TIMESTAMPTZ,
    created_at_raw TEXT,
    fire_at TIMESTAMPTZ,
    fire_at_raw TEXT,
    dismissed BOOLEAN
);
CREATE INDEX IF NOT EXISTS res_reminders_approval_idx ON res_reminders (approval_id);
CREATE INDEX IF NOT EXISTS res_reminders_order_idx ON res_reminders (work_order_id);
CREATE TABLE IF NOT EXISTS res_planned_tasks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    zone_id UUID REFERENCES res_zones(id),
    zone_wide BOOLEAN NOT NULL DEFAULT false,
    activity_type_id UUID REFERENCES res_activity_types(id),
    status TEXT,
    scheduled_date DATE,
    scheduled_date_raw TEXT,
    start_time_raw TEXT,
    end_time_raw TEXT,
    source_created_at TIMESTAMPTZ,
    source_created_at_raw TEXT,
    estimated_minutes INT,
    notes_sealed JSONB,
    technician_names_sealed JSONB,
    task_labels JSONB NOT NULL DEFAULT '[]'::jsonb
);
CREATE INDEX IF NOT EXISTS res_planned_tasks_zone_idx ON res_planned_tasks (zone_id, status, scheduled_date);
CREATE TABLE IF NOT EXISTS res_planned_task_rooms (
    planned_task_id UUID NOT NULL REFERENCES res_planned_tasks(id) ON DELETE CASCADE,
    ordinal INT NOT NULL,
    room_id UUID REFERENCES res_rooms(id),
    room_raw_sealed JSONB NOT NULL,
    PRIMARY KEY (planned_task_id, ordinal)
);
CREATE TABLE IF NOT EXISTS res_replacement_requests (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id TEXT NOT NULL UNIQUE,
    device_id UUID REFERENCES res_equipment(id),
    device_source_id TEXT,
    part_id TEXT,
    part_name TEXT,
    scope TEXT,
    reason_sealed JSONB,
    decision TEXT,
    submitted_at TIMESTAMPTZ,
    submitted_at_raw TEXT,
    submitted_by_sealed JSONB,
    responded_at TIMESTAMPTZ,
    responded_at_raw TEXT,
    responded_by_sealed JSONB,
    response_notes_sealed JSONB,
    forwarded_at TIMESTAMPTZ,
    forwarded_at_raw TEXT,
    forwarded_by_sealed JSONB,
    po_confirmed BOOLEAN,
    po_confirmed_at TIMESTAMPTZ,
    po_confirmed_at_raw TEXT,
    po_reference TEXT
);
CREATE TABLE IF NOT EXISTS res_replacement_followups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_key TEXT NOT NULL UNIQUE
);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let drops: String = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t} CASCADE;")).collect();
        manager.get_connection().execute_unprepared(&format!("{drops} DROP FUNCTION IF EXISTS res_audit_events_immutable();")).await?;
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
        assert!(TABLES.iter().all(|t| registry.contains(t)), "register every res_ table in tables::ALL");
    }
}
