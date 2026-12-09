//! Additive Residential work, monitoring and alerts (Phase 11): native work orders beside the imported
//! history, the plan reconciliation, monitoring checks and observations, findings, and alerts with their
//! append-only history. Nothing the import wrote is changed: imported rows keep `import_status` and a NULL
//! `lifecycle`. Columns named `*_sealed` hold personnel-key sealed JSON (`services::vault`).
//! Lifecycle, severity, due state and access state are separate columns, never one status.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &[
    "res_alert_events", "res_alerts", "res_plan_matches", "res_findings", "res_monitoring_observations",
    "res_monitoring_definitions", "res_check_catalog",
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261222_000031_residential_work" }
}

const UP: &str = r#"
-- Native work beside the import. NULLs are distinct in a UNIQUE index, so native orders (no source id) don't collide.
ALTER TABLE res_work_orders ALTER COLUMN source_id DROP NOT NULL;
ALTER TABLE res_work_orders ALTER COLUMN import_status DROP NOT NULL;
ALTER TABLE res_work_orders
    ADD COLUMN IF NOT EXISTS origin TEXT NOT NULL DEFAULT 'import' CHECK (origin IN ('import','native')),
    ADD COLUMN IF NOT EXISTS lifecycle TEXT CHECK (lifecycle IN ('Draft','Planned','Assigned','InProgress','Submitted','Verified','Closed','Blocked','Deferred')),
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS entered_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS entered_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS actual_start TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS actual_end TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS reporter_sealed JSONB,
    ADD COLUMN IF NOT EXISTS from_plan_id UUID REFERENCES res_planned_tasks(id),
    ADD COLUMN IF NOT EXISTS blocked_reason_sealed JSONB,
    ADD COLUMN IF NOT EXISTS deferred_reason_sealed JSONB,
    ADD COLUMN IF NOT EXISTS assignee_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    ADD COLUMN IF NOT EXISTS submitted_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS submitted_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS verified_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS verified_at TIMESTAMPTZ;
ALTER TABLE res_work_orders ADD CONSTRAINT res_work_orders_origin_shape CHECK (
    (origin = 'import' AND source_id IS NOT NULL AND import_status IS NOT NULL AND lifecycle IS NULL)
    OR (origin = 'native' AND import_status IS NULL AND lifecycle IS NOT NULL));
CREATE UNIQUE INDEX IF NOT EXISTS res_work_orders_from_plan_uq ON res_work_orders (from_plan_id) WHERE from_plan_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS res_work_orders_lifecycle_idx ON res_work_orders (lifecycle) WHERE lifecycle IS NOT NULL;
ALTER TABLE res_work_order_tasks ALTER COLUMN source_id DROP NOT NULL;
ALTER TABLE res_work_order_tasks
    ADD COLUMN IF NOT EXISTS origin TEXT NOT NULL DEFAULT 'import' CHECK (origin IN ('import','native')),
    ADD COLUMN IF NOT EXISTS done_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS done_by UUID REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE res_planned_tasks ADD COLUMN IF NOT EXISTS converted_at TIMESTAMPTZ;
-- A person suppresses a stale imported reminder (audited); the import's own `dismissed` is never touched.
ALTER TABLE res_reminders
    ADD COLUMN IF NOT EXISTS suppressed_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS suppressed_at TIMESTAMPTZ;

CREATE TABLE IF NOT EXISTS res_plan_matches (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    plan_id UUID NOT NULL REFERENCES res_planned_tasks(id),
    work_order_id UUID NOT NULL REFERENCES res_work_orders(id),
    score INT NOT NULL,
    reasons JSONB NOT NULL DEFAULT '[]'::jsonb,
    status TEXT NOT NULL DEFAULT 'Candidate' CHECK (status IN ('Candidate','Confirmed','Rejected')),
    decided_by UUID REFERENCES users(id) ON DELETE SET NULL,
    decided_at TIMESTAMPTZ,
    decision_reason_sealed JSONB,
    UNIQUE (plan_id, work_order_id)
);
CREATE INDEX IF NOT EXISTS res_plan_matches_status_idx ON res_plan_matches (status);

CREATE TABLE IF NOT EXISTS res_check_catalog (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    key TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    event_trigger TEXT,
    proposed BOOLEAN NOT NULL DEFAULT true,
    active BOOLEAN NOT NULL DEFAULT true
);
CREATE TABLE IF NOT EXISTS res_monitoring_definitions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    zone_id UUID NOT NULL REFERENCES res_zones(id),
    room_id UUID REFERENCES res_rooms(id),
    equipment_id UUID REFERENCES res_equipment(id),
    check_key TEXT NOT NULL REFERENCES res_check_catalog(key),
    frequency_days INT CHECK (frequency_days IS NULL OR frequency_days > 0),
    method TEXT NOT NULL DEFAULT '',
    range_min NUMERIC,
    range_max NUMERIC,
    unit TEXT,
    responsible_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    next_due DATE,
    active BOOLEAN NOT NULL DEFAULT true,
    version INT NOT NULL DEFAULT 1,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (range_min IS NULL OR range_max IS NULL OR range_min <= range_max)
);
CREATE INDEX IF NOT EXISTS res_monitoring_definitions_zone_idx ON res_monitoring_definitions (zone_id, active, next_due);
CREATE TABLE IF NOT EXISTS res_monitoring_observations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    definition_id UUID NOT NULL REFERENCES res_monitoring_definitions(id),
    observed_at TIMESTAMPTZ NOT NULL,
    entered_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    entered_by UUID REFERENCES users(id) ON DELETE SET NULL,
    reporter_sealed JSONB,
    result_kind TEXT NOT NULL CHECK (result_kind IN ('Observation','PassFail','Numeric','NotAccessible','NotApplicable')),
    passed BOOLEAN,
    value NUMERIC,
    reason TEXT,
    note_sealed JSONB,
    needs_review BOOLEAN NOT NULL DEFAULT false,
    CHECK (result_kind <> 'PassFail' OR passed IS NOT NULL),
    CHECK (result_kind <> 'Numeric' OR value IS NOT NULL),
    CHECK (result_kind NOT IN ('NotAccessible','NotApplicable') OR length(btrim(coalesce(reason, ''))) > 0)
);
CREATE INDEX IF NOT EXISTS res_monitoring_observations_def_idx ON res_monitoring_observations (definition_id, observed_at);
CREATE TABLE IF NOT EXISTS res_findings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    zone_id UUID NOT NULL REFERENCES res_zones(id),
    room_id UUID REFERENCES res_rooms(id),
    equipment_id UUID REFERENCES res_equipment(id),
    observation_id UUID REFERENCES res_monitoring_observations(id),
    work_order_id UUID REFERENCES res_work_orders(id),
    severity TEXT NOT NULL CHECK (severity IN ('Critical','High','Routine')),
    status TEXT NOT NULL DEFAULT 'Open' CHECK (status IN ('Open','Resolved','Verified')),
    description_sealed JSONB NOT NULL,
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    resolved_at TIMESTAMPTZ,
    resolution_sealed JSONB,
    verified_by UUID REFERENCES users(id) ON DELETE SET NULL,
    verified_at TIMESTAMPTZ,
    version INT NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS res_findings_zone_idx ON res_findings (zone_id, status);

CREATE TABLE IF NOT EXISTS res_alerts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    rule TEXT NOT NULL CHECK (rule IN ('Critical','PastScheduledDate','DueToday','InspectionAging','MonitoringMissed','StaleReminder','IncompleteChecklist')),
    entity TEXT NOT NULL,
    entity_id UUID NOT NULL,
    occurrence TEXT NOT NULL,
    zone_id UUID REFERENCES res_zones(id),
    severity TEXT NOT NULL CHECK (severity IN ('Critical','High','Routine')),
    lifecycle TEXT NOT NULL DEFAULT 'Open' CHECK (lifecycle IN ('Open','Acknowledged','Assigned','Resolved','Verified')),
    due_at TIMESTAMPTZ,
    escalation_due_at TIMESTAMPTZ NOT NULL,
    source TEXT NOT NULL DEFAULT 'sweep',
    evidence JSONB NOT NULL DEFAULT '{}'::jsonb,
    owner_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    next_action TEXT NOT NULL DEFAULT '',
    opened_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    acknowledged_by UUID REFERENCES users(id) ON DELETE SET NULL,
    acknowledged_at TIMESTAMPTZ,
    assigned_by UUID REFERENCES users(id) ON DELETE SET NULL,
    assigned_at TIMESTAMPTZ,
    resolved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    resolved_at TIMESTAMPTZ,
    resolution_sealed JSONB,
    verified_by UUID REFERENCES users(id) ON DELETE SET NULL,
    verified_at TIMESTAMPTZ,
    reopened_count INT NOT NULL DEFAULT 0,
    version INT NOT NULL DEFAULT 1,
    UNIQUE (rule, entity, entity_id, occurrence)
);
CREATE INDEX IF NOT EXISTS res_alerts_lifecycle_idx ON res_alerts (lifecycle, severity);
CREATE INDEX IF NOT EXISTS res_alerts_zone_idx ON res_alerts (zone_id);
CREATE TABLE IF NOT EXISTS res_alert_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    alert_id UUID NOT NULL REFERENCES res_alerts(id),
    at TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor UUID,
    from_state TEXT,
    to_state TEXT NOT NULL,
    note_sealed JSONB
);
CREATE INDEX IF NOT EXISTS res_alert_events_alert_idx ON res_alert_events (alert_id, at);
CREATE OR REPLACE FUNCTION res_alert_events_immutable() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'res_alert_events is append-only';
END;
$$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS res_alert_events_append_only ON res_alert_events;
CREATE TRIGGER res_alert_events_append_only BEFORE UPDATE OR DELETE ON res_alert_events
    FOR EACH ROW EXECUTE FUNCTION res_alert_events_immutable();
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        // The catalogue is seeded by `residential_alerts::ensure_catalog` at first use, not here: a migration stays frozen.
        db.execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let drops: String = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t} CASCADE;")).collect();
        let sql = format!(
            "{drops} DROP FUNCTION IF EXISTS res_alert_events_immutable();
             DELETE FROM res_work_order_tasks WHERE origin = 'native';
             DELETE FROM res_work_order_rooms WHERE work_order_id IN (SELECT id FROM res_work_orders WHERE origin = 'native');
             DELETE FROM res_work_orders WHERE origin = 'native';
             ALTER TABLE res_work_orders DROP CONSTRAINT IF EXISTS res_work_orders_origin_shape;
             DROP INDEX IF EXISTS res_work_orders_from_plan_uq;
             DROP INDEX IF EXISTS res_work_orders_lifecycle_idx;
             ALTER TABLE res_work_orders DROP COLUMN IF EXISTS origin, DROP COLUMN IF EXISTS lifecycle, DROP COLUMN IF EXISTS version,
                DROP COLUMN IF EXISTS entered_by, DROP COLUMN IF EXISTS entered_at, DROP COLUMN IF EXISTS actual_start, DROP COLUMN IF EXISTS actual_end,
                DROP COLUMN IF EXISTS reporter_sealed, DROP COLUMN IF EXISTS from_plan_id, DROP COLUMN IF EXISTS blocked_reason_sealed,
                DROP COLUMN IF EXISTS deferred_reason_sealed, DROP COLUMN IF EXISTS assignee_ids, DROP COLUMN IF EXISTS submitted_by,
                DROP COLUMN IF EXISTS submitted_at, DROP COLUMN IF EXISTS verified_by, DROP COLUMN IF EXISTS verified_at;
             ALTER TABLE res_work_orders ALTER COLUMN source_id SET NOT NULL;
             ALTER TABLE res_work_orders ALTER COLUMN import_status SET NOT NULL;
             ALTER TABLE res_work_order_tasks DROP COLUMN IF EXISTS origin, DROP COLUMN IF EXISTS done_at, DROP COLUMN IF EXISTS done_by;
             ALTER TABLE res_work_order_tasks ALTER COLUMN source_id SET NOT NULL;
             ALTER TABLE res_planned_tasks DROP COLUMN IF EXISTS converted_at;
             ALTER TABLE res_reminders DROP COLUMN IF EXISTS suppressed_by, DROP COLUMN IF EXISTS suppressed_at;"
        );
        manager.get_connection().execute_unprepared(&sql).await?;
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

    #[test]
    fn the_registry_lists_parents_before_children() {
        let all = crate::tables::package();
        let pos = |t: &str| all.iter().position(|x| *x == t).unwrap();
        assert!(pos("res_work_orders") < pos("res_plan_matches") && pos("res_planned_tasks") < pos("res_plan_matches"));
        assert!(pos("res_check_catalog") < pos("res_monitoring_definitions") && pos("res_monitoring_definitions") < pos("res_monitoring_observations") && pos("res_monitoring_observations") < pos("res_findings"));
        assert!(pos("res_alerts") < pos("res_alert_events") && pos("res_replacement_followups") < pos("res_check_catalog"));
        assert!(pos("res_alert_events") < pos("job_order_requests"));
    }
}
