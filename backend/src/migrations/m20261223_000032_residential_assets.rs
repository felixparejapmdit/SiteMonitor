//! Additive Residential equipment, access permissions and replacements (Phase 12A): native equipment beside the
//! imported register (imported rows can be retired or replaced, never edited), an asset-event history, access
//! requests that carry a decision, a scope, a window and an expiry, and a replacement pipeline whose stages are
//! separate (approval is not purchase, purchase is not installation). Nothing the import wrote is changed.
//! Columns named `*_sealed` hold personnel-key sealed JSON (`services::vault`).
//! Dates and times a person did not give stay NULL: `created_at` is not backfilled for imported rows.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &["res_asset_events"];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261223_000032_residential_assets" }
}

/// The 11A rule list, and what 12A adds to it.
const RULES_11A: &str = "'Critical','PastScheduledDate','DueToday','InspectionAging','MonitoringMissed','StaleReminder','IncompleteChecklist'";
const RULES_12A: &str = "'AssetRepair','Eol','PermissionBlocked','Replacement'";

/// One event for each imported task that names equipment or an action. Idempotent through the UNIQUE index.
/// A frozen copy of what the importer runs on every import.
const PROJECT_EVENTS: &str = r#"
INSERT INTO res_asset_events (equipment_id, equipment_source_id, label, action, custom_action, work_order_id, task_id, at, at_raw, origin)
SELECT t.equipment_id, t.equipment_source_id, t.equipment_label, t.equipment_action, t.equipment_action_custom, t.work_order_id, t.id, o.completed_at, o.completed_at_raw, 'import'
FROM res_work_order_tasks t LEFT JOIN res_work_orders o ON o.id = t.work_order_id
WHERE t.origin = 'import' AND (NULLIF(btrim(coalesce(t.equipment_action, '')), '') IS NOT NULL OR t.equipment_id IS NOT NULL OR NULLIF(btrim(coalesce(t.equipment_label, '')), '') IS NOT NULL)
ON CONFLICT (task_id) WHERE origin = 'import' DO NOTHING;
"#;

fn up_sql() -> String {
    format!(
        r#"
-- Equipment: imported rows keep their values; native rows have no source id.
ALTER TABLE res_equipment ALTER COLUMN source_id DROP NOT NULL;
ALTER TABLE res_equipment
    ADD COLUMN IF NOT EXISTS origin TEXT NOT NULL DEFAULT 'import' CHECK (origin IN ('import','native')),
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS tracked BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN IF NOT EXISTS retired_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS retired_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS retired_reason_sealed JSONB,
    ADD COLUMN IF NOT EXISTS replaced_by UUID REFERENCES res_equipment(id),
    ADD COLUMN IF NOT EXISTS created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ;
-- Quantity-based records (quantity above one) are batches, not tracked devices.
UPDATE res_equipment SET tracked = false WHERE quantity > 1;
ALTER TABLE res_equipment ADD CONSTRAINT res_equipment_origin_shape CHECK (origin = 'native' OR source_id IS NOT NULL);
CREATE INDEX IF NOT EXISTS res_equipment_replaced_idx ON res_equipment (replaced_by) WHERE replaced_by IS NOT NULL;

-- One row per thing that happened to an asset. Imported events are projected from the imported tasks.
CREATE TABLE IF NOT EXISTS res_asset_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    equipment_id UUID REFERENCES res_equipment(id),
    equipment_source_id TEXT,
    label TEXT,
    action TEXT,
    custom_action TEXT,
    work_order_id UUID REFERENCES res_work_orders(id),
    task_id UUID REFERENCES res_work_order_tasks(id),
    at TIMESTAMPTZ,
    at_raw TEXT,
    origin TEXT NOT NULL DEFAULT 'native' CHECK (origin IN ('import','native')),
    actor UUID REFERENCES users(id) ON DELETE SET NULL,
    note_sealed JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (origin = 'import' OR (length(btrim(coalesce(action, ''))) > 0 AND equipment_id IS NOT NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS res_asset_events_task_uq ON res_asset_events (task_id) WHERE origin = 'import';
CREATE INDEX IF NOT EXISTS res_asset_events_equipment_idx ON res_asset_events (equipment_id, at);
{PROJECT_EVENTS}

-- Access requests: a native request carries its own decision (imported rows keep `approved`).
ALTER TABLE res_access_requests ALTER COLUMN source_id DROP NOT NULL;
ALTER TABLE res_access_requests
    ADD COLUMN IF NOT EXISTS origin TEXT NOT NULL DEFAULT 'import' CHECK (origin IN ('import','native')),
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS decision TEXT CHECK (decision IN ('Pending','Approved','Denied')),
    ADD COLUMN IF NOT EXISTS scope TEXT CHECK (scope IN ('WorkOrder','Zone')),
    ADD COLUMN IF NOT EXISTS zone_id UUID REFERENCES res_zones(id),
    ADD COLUMN IF NOT EXISTS window_start TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS window_end TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS expires_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS revoked_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS revoked_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS revoked_reason_sealed JSONB,
    ADD COLUMN IF NOT EXISTS recorded_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ;
ALTER TABLE res_access_requests ADD CONSTRAINT res_access_requests_origin_shape CHECK (
    (origin = 'import' AND source_id IS NOT NULL AND decision IS NULL AND scope IS NULL)
    OR (origin = 'native' AND decision IS NOT NULL AND ((scope = 'WorkOrder' AND work_order_id IS NOT NULL) OR (scope = 'Zone' AND zone_id IS NOT NULL)))
);
ALTER TABLE res_access_requests ADD CONSTRAINT res_access_requests_window_order CHECK (window_end IS NULL OR window_start IS NULL OR window_end >= window_start);
CREATE INDEX IF NOT EXISTS res_access_requests_zone_idx ON res_access_requests (zone_id) WHERE zone_id IS NOT NULL;

-- Replacements: a native request has a stage; imported rows are derived by the API and never edited.
ALTER TABLE res_replacement_requests ALTER COLUMN source_id DROP NOT NULL;
ALTER TABLE res_replacement_requests
    ADD COLUMN IF NOT EXISTS origin TEXT NOT NULL DEFAULT 'import' CHECK (origin IN ('import','native')),
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS stage TEXT CHECK (stage IN ('Submitted','Approved','Rejected','Forwarded','PoConfirmed','Installed','Verified','Cancelled')),
    ADD COLUMN IF NOT EXISTS installed_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS installed_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS new_equipment_id UUID REFERENCES res_equipment(id),
    ADD COLUMN IF NOT EXISTS verified_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS verified_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS cancelled_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS cancelled_reason_sealed JSONB,
    ADD COLUMN IF NOT EXISTS purchase_ref TEXT,
    ADD COLUMN IF NOT EXISTS zone_id UUID REFERENCES res_zones(id),
    ADD COLUMN IF NOT EXISTS created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ;
ALTER TABLE res_replacement_requests ADD CONSTRAINT res_replacement_requests_origin_shape CHECK (
    (origin = 'import' AND source_id IS NOT NULL AND stage IS NULL) OR (origin = 'native' AND stage IS NOT NULL AND device_id IS NOT NULL));
CREATE INDEX IF NOT EXISTS res_replacement_requests_device_idx ON res_replacement_requests (device_id);

-- Follow-ups: a native one belongs to a request and has no source key (NULLs are distinct in the UNIQUE).
ALTER TABLE res_replacement_followups ALTER COLUMN source_key DROP NOT NULL;
ALTER TABLE res_replacement_followups
    ADD COLUMN IF NOT EXISTS request_id UUID REFERENCES res_replacement_requests(id),
    ADD COLUMN IF NOT EXISTS responsible_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS due_date DATE,
    ADD COLUMN IF NOT EXISTS note_sealed JSONB,
    ADD COLUMN IF NOT EXISTS done_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS done_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS version INT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ;
ALTER TABLE res_replacement_followups ADD CONSTRAINT res_replacement_followups_shape CHECK (source_key IS NOT NULL OR request_id IS NOT NULL);
CREATE INDEX IF NOT EXISTS res_replacement_followups_request_idx ON res_replacement_followups (request_id) WHERE request_id IS NOT NULL;

-- Alerts: the four new rules.
ALTER TABLE res_alerts DROP CONSTRAINT IF EXISTS res_alerts_rule_check;
ALTER TABLE res_alerts ADD CONSTRAINT res_alerts_rule_check CHECK (rule IN ({RULES_11A},{RULES_12A}));
"#
    )
}

fn down_sql() -> String {
    format!(
        r#"
-- Native rows go first (they can't exist without the columns this removes), children before parents.
DELETE FROM res_replacement_followups WHERE source_key IS NULL;
DELETE FROM res_replacement_requests WHERE origin = 'native';
UPDATE res_monitoring_definitions SET equipment_id = NULL WHERE equipment_id IN (SELECT id FROM res_equipment WHERE origin = 'native');
UPDATE res_findings SET equipment_id = NULL WHERE equipment_id IN (SELECT id FROM res_equipment WHERE origin = 'native');
{drops}
UPDATE res_equipment SET replaced_by = NULL;
DELETE FROM res_equipment WHERE origin = 'native';
DELETE FROM res_access_requests WHERE origin = 'native';
-- The alert history is append-only; the rows of the new rules go with their history, for this one statement.
ALTER TABLE res_alert_events DISABLE TRIGGER res_alert_events_append_only;
DELETE FROM res_alert_events WHERE alert_id IN (SELECT id FROM res_alerts WHERE rule IN ({RULES_12A}));
ALTER TABLE res_alert_events ENABLE TRIGGER res_alert_events_append_only;
DELETE FROM res_alerts WHERE rule IN ({RULES_12A});
ALTER TABLE res_alerts DROP CONSTRAINT IF EXISTS res_alerts_rule_check;
ALTER TABLE res_alerts ADD CONSTRAINT res_alerts_rule_check CHECK (rule IN ({RULES_11A}));

DROP INDEX IF EXISTS res_replacement_followups_request_idx;
ALTER TABLE res_replacement_followups DROP CONSTRAINT IF EXISTS res_replacement_followups_shape;
ALTER TABLE res_replacement_followups DROP COLUMN IF EXISTS request_id, DROP COLUMN IF EXISTS responsible_user_id, DROP COLUMN IF EXISTS due_date,
    DROP COLUMN IF EXISTS note_sealed, DROP COLUMN IF EXISTS done_at, DROP COLUMN IF EXISTS done_by, DROP COLUMN IF EXISTS version,
    DROP COLUMN IF EXISTS created_by, DROP COLUMN IF EXISTS created_at;
ALTER TABLE res_replacement_followups ALTER COLUMN source_key SET NOT NULL;

DROP INDEX IF EXISTS res_replacement_requests_device_idx;
ALTER TABLE res_replacement_requests DROP CONSTRAINT IF EXISTS res_replacement_requests_origin_shape;
ALTER TABLE res_replacement_requests DROP COLUMN IF EXISTS origin, DROP COLUMN IF EXISTS version, DROP COLUMN IF EXISTS stage, DROP COLUMN IF EXISTS installed_at,
    DROP COLUMN IF EXISTS installed_by, DROP COLUMN IF EXISTS new_equipment_id, DROP COLUMN IF EXISTS verified_at, DROP COLUMN IF EXISTS verified_by,
    DROP COLUMN IF EXISTS cancelled_at, DROP COLUMN IF EXISTS cancelled_reason_sealed, DROP COLUMN IF EXISTS purchase_ref, DROP COLUMN IF EXISTS zone_id,
    DROP COLUMN IF EXISTS created_by, DROP COLUMN IF EXISTS created_at;
ALTER TABLE res_replacement_requests ALTER COLUMN source_id SET NOT NULL;

DROP INDEX IF EXISTS res_access_requests_zone_idx;
ALTER TABLE res_access_requests DROP CONSTRAINT IF EXISTS res_access_requests_origin_shape;
ALTER TABLE res_access_requests DROP CONSTRAINT IF EXISTS res_access_requests_window_order;
ALTER TABLE res_access_requests DROP COLUMN IF EXISTS origin, DROP COLUMN IF EXISTS version, DROP COLUMN IF EXISTS decision, DROP COLUMN IF EXISTS scope,
    DROP COLUMN IF EXISTS zone_id, DROP COLUMN IF EXISTS window_start, DROP COLUMN IF EXISTS window_end, DROP COLUMN IF EXISTS expires_at,
    DROP COLUMN IF EXISTS revoked_at, DROP COLUMN IF EXISTS revoked_by, DROP COLUMN IF EXISTS revoked_reason_sealed, DROP COLUMN IF EXISTS recorded_by,
    DROP COLUMN IF EXISTS created_by, DROP COLUMN IF EXISTS created_at;
ALTER TABLE res_access_requests ALTER COLUMN source_id SET NOT NULL;

DROP INDEX IF EXISTS res_equipment_replaced_idx;
ALTER TABLE res_equipment DROP CONSTRAINT IF EXISTS res_equipment_origin_shape;
ALTER TABLE res_equipment DROP COLUMN IF EXISTS origin, DROP COLUMN IF EXISTS version, DROP COLUMN IF EXISTS tracked, DROP COLUMN IF EXISTS retired_at,
    DROP COLUMN IF EXISTS retired_by, DROP COLUMN IF EXISTS retired_reason_sealed, DROP COLUMN IF EXISTS replaced_by, DROP COLUMN IF EXISTS created_by,
    DROP COLUMN IF EXISTS created_at;
ALTER TABLE res_equipment ALTER COLUMN source_id SET NOT NULL;
"#,
        drops = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t} CASCADE;")).collect::<String>()
    )
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(&up_sql()).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(&down_sql()).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_in_the_sql_is_listed_for_down_and_the_registry() {
        let up = up_sql();
        let mut created: Vec<&str> = up.lines().filter_map(|l| l.strip_prefix("CREATE TABLE IF NOT EXISTS ")).map(|l| l.trim_end_matches(" (")).collect();
        let mut listed = TABLES.to_vec();
        listed.sort();
        created.sort();
        assert_eq!(listed, created);
        let registry = crate::tables::package();
        assert!(TABLES.iter().all(|t| registry.contains(t)), "register every res_ table in tables::ALL");
    }

    #[test]
    fn the_rule_list_keeps_the_11a_rules_and_adds_the_new_ones() {
        let all: Vec<String> = shared::residential_work::AlertRule::ALL.iter().map(|r| format!("'{}'", r.key())).collect();
        let sql = format!("{RULES_11A},{RULES_12A}");
        assert!(all.iter().all(|r| sql.contains(r.as_str())), "every AlertRule is allowed by the CHECK");
        assert_eq!(sql.matches(',').count() + 1, all.len(), "and nothing else");
        assert!(up_sql().contains("res_alerts_rule_check") && down_sql().contains(RULES_11A));
    }

    #[test]
    fn the_registry_lists_the_events_after_their_parents() {
        let all = crate::tables::package();
        let pos = |t: &str| all.iter().position(|x| *x == t).unwrap();
        assert!(pos("res_work_order_tasks") < pos("res_asset_events") && pos("res_equipment") < pos("res_asset_events") && pos("res_asset_events") < pos("job_order_requests"));
    }

    #[test]
    fn the_projection_is_idempotent_by_construction() {
        assert!(PROJECT_EVENTS.contains("ON CONFLICT (task_id) WHERE origin = 'import' DO NOTHING"));
    }
}
