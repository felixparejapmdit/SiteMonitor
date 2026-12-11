//! Columns stored as enum variant names (`convert::try_dec` can't read anything
//! else: lists skip such a row, single reads answer 500), with every allowed
//! value. The start-up / `audit-data` report reads this list; the CHECK
//! constraints come from frozen copies in the migrations (22, 24 and 26), so a
//! released migration does the same on every install.
//!
//! Adding a variant or a column: `variants!` stops compiling until it is listed
//! here; then add a migration holding a literal copy of the new list that runs
//! [`check_sql`] on it, and add that migration to the test in migration 22.

use sea_orm::{ConnectionTrait, DbBackend, Statement};
use shared::job_orders::JobOrderStatus;
use shared::*;

use crate::convert::enc;

macro_rules! variants {
    ($ty:ident: $($v:ident),+ $(,)?) => {{
        #[allow(dead_code)]
        fn exhaustive(x: $ty) {
            match x {
                $($ty::$v)|+ => {}
            }
        }
        vec![$(enc(&$ty::$v)),+]
    }};
}

/// (table, column, allowed values).
pub fn columns() -> Vec<(&'static str, &'static str, Vec<String>)> {
    vec![
        ("assets", "health", variants!(AssetHealth: Operational, NeedsMaintenance, BrokenDown)),
        ("assets", "impact_level", variants!(ImpactLevel: NoImpact, MinorDelay, FullWorkStoppage)),
        ("assets", "mobility", variants!(MobilityType: MobileMachinery, FixedInfrastructure, ModularComponent)),
        (
            "decision_alerts",
            "category",
            variants!(AlertCategory: MaterialDelay, DesignDecision, ScheduleChange, EquipmentBreakdown, RoutineUpdate),
        ),
        (
            "decision_alerts",
            "status",
            variants!(DecisionStatus: DraftInAdminQueue, PublishedPendingClient, ApprovedOptionA, ApprovedOptionB,
                AcknowledgedReceipt, OnHold, NeedsDetails, OfficeApproved, OfficeDeclined),
        ),
        ("decision_alerts", "urgency", variants!(UrgencyLevel: Standard, High, Urgent)),
        (
            "estate_agenda_items",
            "event_type",
            variants!(AgendaEventType: TargetDeadline, IntrusiveMaintenance, RoutineMaintenance, VipSpecialOccasion),
        ),
        (
            "estate_agenda_items",
            "intrusion_level",
            variants!(IntrusionLevel: Silent, VisualDisturbance, NoiseHeavy, UtilityCut),
        ),
        ("notifications", "audience", variants!(UserRole: VipClient, OfficeAdmin, SiteMonitor, OfficeStaff, Maytungkulin)),
        (
            "notifications",
            "kind",
            variants!(NotificationKind: MorningRosterPrompt, DeadlineWarning, AnticipationCard, DailyDigest, General),
        ),
        ("photo_call_outs", "status", variants!(CallOutStatus: Open, InReview, Resolved)),
        (
            "spatial_areas",
            "zone_class",
            variants!(ZoneClass: MajorResidential, MinorResidential, MultiPurposeFacility, Recreational,
                UtilityInfrastructure, ContractorOperations),
        ),
        (
            "timeline_event_records",
            "delay_category",
            variants!(DelayCategory: None, Weather, EquipmentFailure, MaterialShortage, ClientDecision, SiteInstability),
        ),
        (
            "work_items",
            "status",
            variants!(WorkStatus: Planning, InProgress, Halted, PendingSignOff, CompletedAndArchived, Cancelled),
        ),
        ("work_items", "stream", variants!(WorkStream: CapitalProject, RoutineMaintenance, ReactiveRepair)),
        // Replaces the inline three-role users_role_check (migration 24).
        ("users", "role", variants!(UserRole: VipClient, OfficeAdmin, SiteMonitor, OfficeStaff, Maytungkulin)),
        // Read by every job order list (migration 26).
        ("job_order_requests", "status", variants!(JobOrderStatus: Pending, Approved, Rejected)),
    ]
}

/// (table, column, allowed values) as a migration ships them: literals, never
/// read from [`columns`].
pub type Frozen = [(&'static str, &'static str, &'static [&'static str])];

fn quoted(values: &[impl AsRef<str>]) -> String {
    values.iter().map(|v| format!("'{}'", v.as_ref())).collect::<Vec<_>>().join(", ")
}

/// Idempotent SQL that (re)creates each `<table>_<column>_valid` CHECK. New
/// writes are checked at once; existing rows are validated only when they all
/// pass, otherwise the constraint stays NOT VALID and [`report`] names them.
pub fn check_sql(columns: &Frozen) -> String {
    columns
        .iter()
        .map(|(table, column, values)| {
            let name = format!("{table}_{column}_valid");
            let list = quoted(values);
            format!(
                "ALTER TABLE {table} DROP CONSTRAINT IF EXISTS {name};\n\
                 ALTER TABLE {table} ADD CONSTRAINT {name} CHECK ({column} IN ({list})) NOT VALID;\n\
                 DO $$ BEGIN\n\
                   IF EXISTS (SELECT 1 FROM {table} WHERE {column} NOT IN ({list})) THEN\n\
                     RAISE WARNING '{table}.{column} holds values outside the allowed list; constraint {name} left NOT VALID';\n\
                   ELSE\n\
                     ALTER TABLE {table} VALIDATE CONSTRAINT {name};\n\
                   END IF;\n\
                 END $$;\n"
            )
        })
        .collect()
}

/// One line per stored value outside its column's list ("table.column: value x count").
pub async fn report(db: &impl ConnectionTrait) -> Result<Vec<String>, sea_orm::DbErr> {
    let mut lines = Vec::new();
    for (table, column, values) in columns() {
        let sql = format!(
            "SELECT {column}::text AS value, count(*) AS n FROM {table} WHERE {column} NOT IN ({}) GROUP BY 1 ORDER BY 1",
            quoted(&values)
        );
        for row in db.query_all(Statement::from_string(DbBackend::Postgres, sql)).await? {
            let value: String = row.try_get("", "value")?;
            let n: i64 = row.try_get("", "n")?;
            lines.push(format!("{table}.{column}: {value:?} x {n}"));
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::try_dec;

    #[test]
    fn listed_values_are_the_stored_spellings() {
        assert_eq!(try_dec::<WorkStatus>("PendingSignOff"), Some(WorkStatus::PendingSignOff));
        assert_eq!(try_dec::<DelayCategory>("None"), Some(DelayCategory::None));
        let cols = columns();
        assert_eq!(cols.len(), 17);
        for (table, column, values) in &cols {
            assert!(!values.is_empty(), "{table}.{column}");
            // Plain identifiers only, so quoting them into SQL is safe.
            assert!(values.iter().all(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric())), "{table}.{column}: {values:?}");
        }
        let status = &cols.iter().find(|(t, c, _)| *t == "work_items" && *c == "status").unwrap().2;
        assert!(status.contains(&"PendingSignOff".to_string()) && status.len() == 6);
    }

    #[tokio::test]
    async fn database_refuses_unknown_enum_values() {
        use sea_orm::TransactionTrait;
        let Some(db) = crate::testdb::connect().await else { return };
        for (table, column, _) in columns() {
            let name = format!("{table}_{column}_valid");
            let row = db
                .query_one(Statement::from_string(
                    DbBackend::Postgres,
                    format!("SELECT convalidated FROM pg_constraint WHERE conname = '{name}'"),
                ))
                .await
                .unwrap();
            let validated: bool = row.unwrap_or_else(|| panic!("missing constraint {name}")).try_get("", "convalidated").unwrap();
            assert!(validated, "{name} is NOT VALID");
            // Where the table has a row, writing an unknown value must fail (rolled back either way).
            let txn = db.begin().await.unwrap();
            let sql = format!("UPDATE {table} SET {column} = 'NotAVariant' WHERE ctid = (SELECT ctid FROM {table} LIMIT 1)");
            let result = txn.execute_unprepared(&sql).await;
            txn.rollback().await.unwrap();
            match result {
                Err(e) => assert!(e.to_string().contains(&name), "{table}.{column}: {e}"),
                Ok(r) => assert_eq!(r.rows_affected(), 0, "{table}.{column} accepted an unknown value"),
            }
        }
        // Job order requests are often empty: a new row shows the CHECK at work either way.
        for (status, accepted) in [("Pending", true), ("NotAVariant", false)] {
            let txn = db.begin().await.unwrap();
            let sql = format!("INSERT INTO job_order_requests (id, batch, requested_by, status) VALUES (gen_random_uuid(), '{{}}'::jsonb, gen_random_uuid(), '{status}')");
            let result = txn.execute_unprepared(&sql).await;
            txn.rollback().await.unwrap();
            assert_eq!(result.is_ok(), accepted, "job order status {status}: {result:?}");
        }
    }

    #[test]
    fn check_sql_names_each_constraint_and_lists_the_values() {
        const COLUMNS: &Frozen = &[("work_items", "status", &["Planning", "Halted"]), ("users", "role", &["VipClient"])];
        let sql = check_sql(COLUMNS);
        for (table, column, _) in COLUMNS {
            assert_eq!(sql.matches(&format!("ADD CONSTRAINT {table}_{column}_valid ")).count(), 1, "{table}.{column}");
        }
        assert!(sql.contains("CHECK (status IN ('Planning', 'Halted')) NOT VALID"), "{sql}");
    }
}
