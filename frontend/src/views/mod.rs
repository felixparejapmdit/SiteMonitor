//! Pages.

pub mod access;
pub mod admin_map_studio;
pub mod auth;
pub mod agenda_view;
pub mod appearance;
pub mod archive;
pub mod assignments;
pub mod construction_daily;
pub mod construction_materials;
pub mod construction_projects;
pub mod construction_schedule;
pub mod home;
pub mod infractions;
pub mod job_orders;
pub mod people;
pub mod clinic;
pub mod encoder;
pub mod financial;
pub mod financial_audit;
pub mod financial_closeout;
pub mod financial_costing;
pub mod financial_encode;
pub mod financial_guard;
pub mod financial_keys;
pub mod financial_ledger;
pub mod financial_menu;
pub mod financial_onboarding;
pub mod financial_purchases;
pub mod financial_receipts;
pub mod financial_undo;
pub mod personnel;
pub mod portal;
pub mod profile;
pub mod print_export;
pub mod workforce_more;
pub mod workforce_ops;
pub mod workforce_print;
pub mod workforce_sheets;
pub mod workforce_pages;
pub mod workforce_extra;
pub mod project_editor;
pub mod settings;
pub mod workspaces;
pub mod maint;
pub mod staff;
pub mod sync_review;
pub mod vip;

use shared::Permission;

use crate::state::AppState;

/// The tabs inside each tabbed page. The page's tab bar and the sidebar's
/// sub-items list the same tabs and share the open one (`ui::PAGE_TABS`).
/// Named after the Service 5 pages they replace.
pub const WORKFORCE_TABS: &[&str] =
    &["Assignments", "Departments", "ID Cards", "Project Groups", "Visitations", "Reassign Volunteers", "Attendance Gen", "Update Forms", "Archived Personnel", "Profile Requests", "Areas & zones"];
pub const OPERATIONS_TABS: &[&str] = &[
    "Overnight Duty", "Duty History", "Encoder", "Monthly Attendance", "OT Calculator", "OT Entries", "Org Chart", "History Log", "Dependability", "Signatories",
    "Bulk Update", "Pick Lists", "Print",
];
pub const CLINIC_TABS: &[&str] = &["Health episodes", "Clearance", "Clinic visits", "Vaccines", "Medications", "Contact tracing", "Audit trail"];

pub fn settings_tabs(app: AppState) -> Vec<&'static str> {
    // Appearance is personal, so everyone has it; the estate's settings need the permission.
    if !app.can(Permission::ManageSettings) {
        return vec!["Appearance"];
    }
    let mut t = vec!["General", "Crew", "Issues", "Schedule"];
    // Service 5's Admin & tools: Backup DB, Restore DB, Daily Snapshot.
    if app.can(Permission::BackupWorkforce) {
        t.extend(["Backup DB", "Restore DB", "Daily Snapshot"]);
    }
    t.push("Estate data");
    t.push("Workspaces");
    t.push("Appearance");
    t
}

/// The permission (Access page) that opens a Workforce or Operations tab.
pub fn tab_permission(tab: &str) -> Permission {
    match tab {
        "Dashboard" | "Departments" | "Org Chart" | "History Log" | "Dependability" => Permission::ViewWorkforceReports,
        "ID Cards" | "Attendance Gen" | "Update Forms" | "Print" => Permission::PrintWorkforce,
        "Visitations" => Permission::ManageVisitations,
        "Overnight Duty" | "Duty History" => Permission::ManageDuty,
        "OT Calculator" | "OT Entries" => Permission::ManageOvertime,
        "Signatories" => Permission::ManageSignatories,
        _ => Permission::ManageWorkforce,
    }
}

/// Any of these reads the workers list (mirrors `WORKFORCE_MODULES` in
/// backend/src/routes/workforce.rs, which refuses everyone else).
pub const WORKFORCE_MODULES: [Permission; 10] = [
    Permission::ManageWorkforce, Permission::ManageCrew, Permission::ViewWorkforceReports, Permission::ManageDuty, Permission::ManageOvertime,
    Permission::ManageVisitations, Permission::ManageSignatories, Permission::PrintWorkforce, Permission::BackupWorkforce, Permission::ManageClinic,
];

/// May read the workers list (Crew, the people in quick search).
pub fn reads_workforce(app: AppState) -> bool {
    WORKFORCE_MODULES.iter().any(|p| app.can(*p))
}

/// Tabs for a page key ("" = the page has none).
pub fn page_tabs(app: AppState, page: &str) -> Vec<&'static str> {
    match page {
        "workforce" => WORKFORCE_TABS.iter().copied().filter(|t| app.can(tab_permission(t))).collect(),
        "operations" => OPERATIONS_TABS.iter().copied().filter(|t| app.can(tab_permission(t))).collect(),
        "clinic" => CLINIC_TABS.to_vec(),
        "settings" => settings_tabs(app),
        construction_projects::PAGE => construction_projects::TABS.to_vec(),
        construction_materials::PAGE => construction_materials::TABS.to_vec(),
        infractions::PAGE => infractions::tabs(app),
        maint::forms::PAGE => maint::forms::TABS.to_vec(),
        maint::inspections::PAGE => maint::inspections::TABS.to_vec(),
        maint::assets::PAGE => maint::assets::TABS.to_vec(),
        maint::incidents::PAGE => maint::incidents::TABS.to_vec(),
        _ => vec![],
    }
}

/// Pages whose sections are separate pages (Financial, Residential): their links, shown under the sidebar item.
pub fn route_sections(app: AppState, route: &crate::Route) -> Vec<(&'static str, crate::Route)> {
    match route {
        crate::Route::Financial {} => financial::sections(app),
        crate::Route::MaintResidential {} => maint::residential_work::sections(app),
        _ => vec![],
    }
}
