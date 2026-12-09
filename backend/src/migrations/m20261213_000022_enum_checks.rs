//! CHECK constraints on the 15 columns the server reads as enums, so a value it
//! cannot read is refused when written instead of failing every later read
//! (additive only; rows that already break the rule are reported, not changed).

use sea_orm_migration::prelude::*;

use crate::enum_checks::{check_sql, Frozen};

/// The 15 columns exactly as Phase 02 shipped them. Frozen: a later change to
/// `enum_checks::columns()` ships in its own migration (24 widened the audience
/// and added `users.role`; 26 added the job order status).
pub(super) const COLUMNS: &Frozen = &[
    ("assets", "health", &["Operational", "NeedsMaintenance", "BrokenDown"]),
    ("assets", "impact_level", &["NoImpact", "MinorDelay", "FullWorkStoppage"]),
    ("assets", "mobility", &["MobileMachinery", "FixedInfrastructure", "ModularComponent"]),
    ("decision_alerts", "category", &["MaterialDelay", "DesignDecision", "ScheduleChange", "EquipmentBreakdown", "RoutineUpdate"]),
    (
        "decision_alerts",
        "status",
        &[
            "DraftInAdminQueue", "PublishedPendingClient", "ApprovedOptionA", "ApprovedOptionB", "AcknowledgedReceipt", "OnHold", "NeedsDetails",
            "OfficeApproved", "OfficeDeclined",
        ],
    ),
    ("decision_alerts", "urgency", &["Standard", "High", "Urgent"]),
    ("estate_agenda_items", "event_type", &["TargetDeadline", "IntrusiveMaintenance", "RoutineMaintenance", "VipSpecialOccasion"]),
    ("estate_agenda_items", "intrusion_level", &["Silent", "VisualDisturbance", "NoiseHeavy", "UtilityCut"]),
    ("notifications", "audience", &["VipClient", "OfficeAdmin", "SiteMonitor"]),
    ("notifications", "kind", &["MorningRosterPrompt", "DeadlineWarning", "AnticipationCard", "DailyDigest", "General"]),
    ("photo_call_outs", "status", &["Open", "InReview", "Resolved"]),
    (
        "spatial_areas",
        "zone_class",
        &["MajorResidential", "MinorResidential", "MultiPurposeFacility", "Recreational", "UtilityInfrastructure", "ContractorOperations"],
    ),
    (
        "timeline_event_records",
        "delay_category",
        &["None", "Weather", "EquipmentFailure", "MaterialShortage", "ClientDecision", "SiteInstability"],
    ),
    ("work_items", "status", &["Planning", "InProgress", "Halted", "PendingSignOff", "CompletedAndArchived", "Cancelled"]),
    ("work_items", "stream", &["CapitalProject", "RoutineMaintenance", "ReactiveRepair"]),
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261213_000022_enum_checks"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(&check_sql(COLUMNS)).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let sql: String = COLUMNS
            .iter()
            .map(|(table, column, _)| format!("ALTER TABLE {table} DROP CONSTRAINT IF EXISTS {table}_{column}_valid;\n"))
            .collect();
        manager.get_connection().execute_unprepared(&sql).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::{m20261215_000024_roles_worker_link as m24, m20261217_000026_job_order_status as m26};
    use super::*;

    #[test]
    fn phase_02_shipped_these_15_columns() {
        let pairs: Vec<String> = COLUMNS.iter().map(|(t, c, _)| format!("{t}.{c}")).collect();
        assert_eq!(pairs.len(), 15);
        assert!(!pairs.contains(&"users.role".to_string()), "users.role came with migration 24");
        let audience = COLUMNS.iter().find(|(t, c, _)| (*t, *c) == ("notifications", "audience")).unwrap().2;
        assert_eq!(audience, ["VipClient", "OfficeAdmin", "SiteMonitor"], "three roles until migration 24");
    }

    /// Applied in order, the migrations' frozen lists give exactly today's
    /// registry. A registry change without its migration fails here; so does a
    /// migration whose list drifted. List each new CHECK migration below.
    #[test]
    fn the_frozen_lists_add_up_to_the_registry() {
        assert_eq!(m24::COLUMNS.iter().map(|(t, c, _)| format!("{t}.{c}")).collect::<Vec<_>>(), ["notifications.audience", "users.role"]);
        let mut built = BTreeMap::new();
        for list in [COLUMNS, m24::COLUMNS, m26::COLUMNS] {
            for (table, column, values) in list {
                built.insert((*table, *column), values.iter().map(|v| String::from(*v)).collect::<Vec<_>>());
            }
        }
        let live: BTreeMap<_, _> = crate::enum_checks::columns().into_iter().map(|(t, c, v)| ((t, c), v)).collect();
        assert_eq!(built, live);
    }
}
