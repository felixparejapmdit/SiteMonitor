//! Every table once, with what backup, restore, Clear data and Load sample data
//! do with it. A test compares this list with the database, so a new table
//! can't be left out of a backup or a clear by accident.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The estate: a package table that restore replaces; Clear data and Load sample data empty it.
    Estate,
    /// Workforce records the package carries as a table: restore replaces it, Clear data
    /// empties it, Load sample data (estate only) keeps it.
    WorkforceTable,
    /// The workforce itself: travels in the package's workforce section; Clear data empties it.
    Workforce,
    /// Workforce safety copies: Clear data keeps them, since they are how a clear is undone.
    Snapshot,
    /// Write replies kept for repeats (`crate::idempotency`): they can carry personnel data,
    /// so Clear data empties them; never in a package.
    Replies,
    /// Accounts, sign-ins, settings, logs and housekeeping: never cleared or replaced as tables
    /// (the package carries the settings and the account history separately).
    Kept,
}

use Kind::*;

/// Package tables are listed parents before children (the restore order).
pub const ALL: &[(&str, Kind)] = &[
    ("base_map_versions", Estate),
    ("spatial_areas", Estate),
    ("work_items", Estate),
    ("project_phases", Estate),
    ("assets", Estate),
    ("estate_agenda_items", Estate),
    ("equipment_reservations", Estate),
    ("asset_transfer_logs", Estate),
    ("manpower_ledger_entries", Estate),
    ("decision_alerts", Estate),
    ("site_photos", Estate),
    ("photo_call_outs", Estate),
    ("timeline_event_records", Estate),
    ("executive_handover_reports", Estate),
    ("notifications", Estate),
    ("domain_reviews", Estate),
    ("domain_changes", Estate),
    // Maintenance, parents before children.
    ("maint_monitor_assignments", Estate),
    ("maint_templates", Estate),
    ("maint_schedules", Estate),
    ("maint_occurrences", Estate),
    ("maint_serials", Estate),
    ("maint_forms", Estate),
    ("maint_form_events", Estate),
    ("maint_concern_details", Estate),
    ("maint_concern_events", Estate),
    ("maint_inspections", Estate),
    ("maint_inspection_answers", Estate),
    ("maint_work_orders", Estate),
    ("maint_work_order_issues", Estate),
    ("maint_work_assignees", Estate),
    ("maint_work_logs", Estate),
    ("maint_work_materials", Estate),
    ("maint_verifications", Estate),
    ("maint_work_events", Estate),
    ("maint_asset_profiles", Estate),
    ("maint_reading_limits", Estate),
    ("maint_readings", Estate),
    ("maint_service_records", Estate),
    ("maint_pm_plans", Estate),
    ("maint_pm_occurrences", Estate),
    ("maint_incidents", Estate),
    ("maint_incident_responders", Estate),
    ("maint_incident_events", Estate),
    ("maint_turnovers", Estate),
    ("maint_alerts", Estate),
    ("maint_report_snapshots", Estate),
    ("maint_consolidations", Estate),
    ("maintenance_classifications", Estate),
    // Residential import (Phase 09): parents before children; sealed columns are `*_sealed`.
    ("res_import_batches", Estate),
    ("res_raw_records", Estate),
    ("res_review_items", Estate),
    ("res_audit_events", Estate),
    ("res_zones", Estate),
    ("res_rooms", Estate),
    ("res_room_aliases", Estate),
    ("res_people", Estate),
    ("res_activity_types", Estate),
    ("res_task_presets", Estate),
    ("res_equipment", Estate),
    ("res_work_orders", Estate),
    ("res_work_order_rooms", Estate),
    ("res_work_order_tasks", Estate),
    ("res_access_requests", Estate),
    ("res_reminders", Estate),
    ("res_planned_tasks", Estate),
    ("res_planned_task_rooms", Estate),
    ("res_replacement_requests", Estate),
    ("res_replacement_followups", Estate),
    // Residential work, monitoring and alerts (Phase 11): parents before children.
    ("res_check_catalog", Estate),
    ("res_monitoring_definitions", Estate),
    ("res_monitoring_observations", Estate),
    ("res_findings", Estate),
    ("res_plan_matches", Estate),
    ("res_alerts", Estate),
    ("res_alert_events", Estate),
    // Residential equipment, access permissions and replacements (Phase 12A).
    ("res_asset_events", Estate),
    // Financial (Phase 13A): parents before children; sealed columns are `*_sealed` (`vault::BMP_SEALED`).
    ("bmp_import_batches", Estate),
    ("bmp_raw_records", Estate),
    ("bmp_review_items", Estate),
    ("bmp_audit_events", Estate),
    ("bmp_projects", Estate),
    ("bmp_boq_items", Estate),
    ("bmp_purchases", Estate),
    ("bmp_purchase_boq", Estate),
    ("bmp_charges", Estate),
    ("bmp_batches", Estate),
    ("bmp_incomes", Estate),
    ("bmp_attachments", Estate),
    ("fin_work_links", Estate),
    ("fin_replacement_links", Estate),
    // Infractions & discipline (Phase 22): parents before children; sealed columns are `*_sealed` (`vault::IDM_SEALED`).
    ("idm_categories", Estate),
    ("idm_action_types", Estate),
    ("idm_thresholds", Estate),
    ("idm_reference_counters", Estate),
    ("idm_cases", Estate),
    ("idm_case_people", Estate),
    ("idm_findings", Estate),
    ("idm_actions", Estate),
    ("idm_statements", Estate),
    ("idm_transcription_revisions", Estate),
    ("idm_attachments", Estate),
    ("idm_alert_marks", Estate),
    ("idm_audit_events", Estate),
    // Construction progress (Phase 26), parents before children.
    ("cp_templates", Estate),
    ("cp_template_items", Estate),
    ("cp_activities", Estate),
    ("cp_daily_reports", Estate),
    ("cp_accomplishments", Estate),
    ("cp_report_photos", Estate),
    ("cp_obligations", Estate),
    ("cp_publications", Estate),
    ("inv_items", Estate),
    ("inv_locations", Estate),
    ("cp_material_requirements", Estate),
    ("cp_procurement_plans", Estate),
    ("inv_reservations", Estate),
    ("inv_balances", Estate),
    ("inv_movements", Estate),
    ("cp_calendars", Estate),
    ("cp_holidays", Estate),
    ("cp_dependencies", Estate),
    ("cp_variations", Estate),
    ("cp_baselines", Estate),
    ("cp_inspections", Estate),
    ("cp_deficiencies", Estate),
    ("cp_assignments", Estate),
    ("cp_equipment_bookings", Estate),
    ("cp_alerts", Estate),
    ("cp_project_members", Estate),
    ("cp_audit_events", Estate),
    ("job_order_requests", WorkforceTable),
    ("workers", Workforce),
    ("workforce_records", Workforce),
    ("workforce_snapshots", Snapshot),
    ("users", Kept),
    ("cp_portfolio_prefs", Kept),
    ("sessions", Kept),
    ("access_audit", Kept),
    ("estate_settings", Kept),
    ("installation_setup", Kept),
    ("idempotency_keys", Replies),
    // Sealed with this installation's personnel key; the decisions are in access_audit too.
    ("profile_change_requests", Kept),
    ("seaql_migrations", Kept),
];

pub fn of(kinds: &[Kind]) -> Vec<&'static str> {
    ALL.iter().filter(|(_, k)| kinds.contains(k)).map(|(t, _)| *t).collect()
}

/// Tables the package carries as tables, in restore order.
pub fn package() -> Vec<&'static str> {
    of(&[Estate, WorkforceTable])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_table_is_listed_once() {
        let names: Vec<_> = ALL.iter().map(|(t, _)| *t).collect();
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len(), "a table is listed twice");
        assert!(package().ends_with(&["job_order_requests"]));
        assert!(!of(&[Estate, WorkforceTable, Workforce]).contains(&"workforce_snapshots"), "Clear data keeps the snapshots");
        assert_eq!(of(&[Replies]), ["idempotency_keys"]);
        assert!(!package().contains(&"idempotency_keys"), "kept replies never travel");
    }

    #[tokio::test]
    async fn registry_matches_the_database() {
        use sea_orm::{ConnectionTrait, DbBackend, Statement};
        let Some(db) = crate::testdb::connect().await else { return };
        let rows = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT table_name::text AS t FROM information_schema.tables WHERE table_schema = current_schema() AND table_type = 'BASE TABLE'",
            ))
            .await
            .unwrap();
        let here: BTreeSet<String> = rows.iter().map(|r| r.try_get("", "t").unwrap()).collect();
        let listed: BTreeSet<String> = ALL.iter().map(|(t, _)| t.to_string()).collect();
        assert_eq!(here.difference(&listed).collect::<Vec<_>>(), Vec::<&String>::new(), "tables missing from tables::ALL");
        assert_eq!(listed.difference(&here).collect::<Vec<_>>(), Vec::<&String>::new(), "tables::ALL names tables that don't exist");
    }
}
