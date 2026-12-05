//! Access matrix: what each person may do.
//!
//! Every role starts from a default set of permissions; the Office Admin can
//! then grant extra permissions to, or take defaults away from, one person.
//! The effective set is `role defaults + granted - revoked`, and the server
//! checks it on every action.

use serde::{Deserialize, Serialize};

use uuid::Uuid;

use crate::models::{DecisionAlert, User, UserRole};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    // Projects
    ManageProjects,
    UpdateProgress,
    SignOffProjects,
    // Photos
    UploadPhotos,
    ManagePhotoNotes,
    CommentOnPhotos,
    // Crew & equipment
    ManageCrew,
    OperateEquipment,
    ManageEquipment,
    /// Service 5 workforce records: people, their personal details, backups and imports.
    ManageWorkforce,
    /// Clinic ledger: health episodes, clinic visits, vaccines, contact tracing.
    /// Only works while the Clinic module is switched on (Access → Modules).
    ManageClinic,
    // Workforce modules merged from Service 5 DB
    ViewWorkforceReports,
    ManageDuty,
    ManageOvertime,
    ManageVisitations,
    ManageSignatories,
    PrintWorkforce,
    /// Approve job order print requests, and print job orders without asking.
    ApproveJobOrders,
    BackupWorkforce,
    // Issues & decisions
    RaiseIssues,
    PublishDecisions,
    AnswerDecisions,
    // Schedule
    ManageSchedule,
    BookQuietDays,
    // Estate map
    ManageMap,
    // Administration
    ManagePeople,
    ManageAccess,
    ManageSettings,
    // Workspaces: entry only; every record still needs its own permission.
    AccessConstruction,
    AccessMaintenance,
    // Maintenance (internal; off for everyone until granted, never for the owner)
    ViewMaintenance,
    AssignMonitors,
    ManageInspectionTemplates,
    IssueForms,
    EncodeInspections,
    ReviewInspections,
    ManageIssues,
    AssignWork,
    LogWork,
    VerifyWork,
    ManagePlans,
    RecordReadings,
    ViewIncidents,
    ManageIncidents,
}

use Permission::*;

/// Internal maintenance permissions: denied by default, and never effective for the owner.
pub const MAINTENANCE: [Permission; 14] = [
    ViewMaintenance, AssignMonitors, ManageInspectionTemplates, IssueForms, EncodeInspections, ReviewInspections, ManageIssues, AssignWork, LogWork,
    VerifyWork, ManagePlans, RecordReadings, ViewIncidents, ManageIncidents,
];

/// Permissions grouped the way the access matrix shows them.
pub const GROUPS: &[(&str, &[Permission])] = &[
    ("Projects", &[ManageProjects, UpdateProgress, SignOffProjects]),
    ("Site photos", &[UploadPhotos, ManagePhotoNotes, CommentOnPhotos]),
    ("Crew & equipment", &[ManageCrew, OperateEquipment, ManageEquipment]),
    (
        "Workforce (Service 5)",
        &[ManageWorkforce, ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations, ManageSignatories, PrintWorkforce, ApproveJobOrders, BackupWorkforce, ManageClinic],
    ),
    ("Issues & decisions", &[RaiseIssues, PublishDecisions, AnswerDecisions]),
    ("Schedule", &[ManageSchedule, BookQuietDays]),
    ("Estate map", &[ManageMap]),
    ("Administration", &[ManagePeople, ManageAccess, ManageSettings]),
    ("Workspaces", &[AccessConstruction, AccessMaintenance]),
    ("Maintenance", &MAINTENANCE),
];

impl Permission {
    pub const ALL: [Permission; 44] = [
        ManageProjects, UpdateProgress, SignOffProjects, UploadPhotos, ManagePhotoNotes, CommentOnPhotos, ManageCrew,
        OperateEquipment, ManageEquipment, ManageWorkforce, ManageClinic, ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations,
        ManageSignatories, PrintWorkforce, ApproveJobOrders, BackupWorkforce, RaiseIssues, PublishDecisions, AnswerDecisions, ManageSchedule, BookQuietDays,
        ManageMap, ManagePeople, ManageAccess, ManageSettings, AccessConstruction, AccessMaintenance, ViewMaintenance, AssignMonitors,
        ManageInspectionTemplates, IssueForms, EncodeInspections, ReviewInspections, ManageIssues, AssignWork, LogWork, VerifyWork,
        ManagePlans, RecordReadings, ViewIncidents, ManageIncidents,
    ];

    pub fn is_maintenance(self) -> bool {
        MAINTENANCE.contains(&self)
    }

    pub fn label(self) -> &'static str {
        match self {
            ManageProjects => "Create & edit projects",
            UpdateProgress => "Update progress",
            SignOffProjects => "Sign off finished projects",
            UploadPhotos => "Upload site photos",
            ManagePhotoNotes => "Answer & resolve photo notes",
            CommentOnPhotos => "Pin notes on photos",
            ManageCrew => "Move crew between jobs",
            OperateEquipment => "Move & report equipment",
            ManageEquipment => "Add, edit & retire equipment",
            ManageWorkforce => "Assignments, personnel & project groups",
            ManageClinic => "Clinic ledger (medical records)",
            ViewWorkforceReports => "Workforce reports",
            ManageDuty => "Overnight duty",
            ManageOvertime => "Overtime (OT entries & calculator)",
            ManageVisitations => "Visitations",
            ManageSignatories => "Signatories",
            PrintWorkforce => "Print centre (ID cards, job orders, forms)",
            ApproveJobOrders => "Approve job orders for printing",
            BackupWorkforce => "Backup, restore & snapshots",
            RaiseIssues => "Report issues",
            PublishDecisions => "Send decisions to the owner",
            AnswerDecisions => "Answer decisions",
            ManageSchedule => "Plan & reschedule work",
            BookQuietDays => "Book Quiet Days",
            ManageMap => "Edit the estate map",
            ManagePeople => "Add people & reset passwords",
            ManageAccess => "Change access (this matrix)",
            ManageSettings => "Change estate settings",
            AccessConstruction => "Construction workspace",
            AccessMaintenance => "Maintenance workspace",
            ViewMaintenance => "See maintenance records",
            AssignMonitors => "Assign zone monitors",
            ManageInspectionTemplates => "Checklists & inspection schedules",
            IssueForms => "Issue & reconcile paper forms",
            EncodeInspections => "Encode inspections & concerns",
            ReviewInspections => "Review encoded inspections",
            ManageIssues => "Triage maintenance concerns",
            AssignWork => "Create & assign work orders",
            LogWork => "Record work done & materials",
            VerifyWork => "Verify completed work",
            ManagePlans => "Preventive plans, asset profiles & limits",
            RecordReadings => "Record readings & service logs",
            ViewIncidents => "See night incidents",
            ManageIncidents => "Record incidents & turnovers",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ManageProjects => "Start new projects and change their name, dates, phases and team.",
            UpdateProgress => "Finish phases and routine tasks, with proof photos.",
            SignOffProjects => "Give the final approval that closes a finished project.",
            UploadPhotos => "Add progress photos from the field.",
            ManagePhotoNotes => "Reply to and close notes the owner pinned on photos.",
            CommentOnPhotos => "Pin questions on photos and acknowledge updates.",
            ManageCrew => "Set and change how many workers are on each job.",
            OperateEquipment => "Move machines, attach parts, report and clear breakdowns.",
            ManageEquipment => "Add new machines, rename them or retire them.",
            ManageWorkforce => "See and edit worker records (personal details included), import Service 5 backups and restore snapshots.",
            ManageClinic => "See and record health episodes, clinic visits, vaccines and contact tracing. Every change is logged. Needs the Clinic module switched on.",
            ViewWorkforceReports => "See the workforce dashboard, departments, org chart, history log and dependability.",
            ManageDuty => "Make and change overnight duty rosters, duty areas and swaps.",
            ManageOvertime => "Record overtime and use the OT calculator.",
            ManageVisitations => "Schedule and record visitations, visitation groups and ministers.",
            ManageSignatories => "Add signatories, their signatures and the project groups they sign for.",
            PrintWorkforce => "Print ID cards, job orders, attendance lists, family rosters and update forms.",
            ApproveJobOrders => "Approve or reject requests to print job orders, and print them without asking. Anyone else who prints job orders asks first.",
            BackupWorkforce => "Download encrypted backups, import Service 5 backups, restore packages and snapshots.",
            RaiseIssues => "Send problems from the field to the office.",
            PublishDecisions => "Turn field reports into decisions for the owner.",
            AnswerDecisions => "Choose an option on decisions the office sends.",
            ManageSchedule => "Add schedule items and move work to another day.",
            BookQuietDays => "Block days when no noisy work may happen.",
            ManageMap => "Draw and reshape zones, upload and switch base maps.",
            ManagePeople => "Add, edit and deactivate accounts, and reset passwords.",
            ManageAccess => "Grant or remove any permission for anyone.",
            ManageSettings => "Change job times, pick lists and automations, and load sample data or clear the estate.",
            AccessConstruction => "Open the Construction workspace and its projects, issues, schedule and history.",
            AccessMaintenance => "Open the Maintenance workspace and its routine and repair work, issues, schedule and history.",
            ViewMaintenance => "See monitor assignments, inspection schedules and the paper form register (Site Monitors: their zones only).",
            AssignMonitors => "Assign, end and review zone and sub-zone monitors (effective-dated; history is kept).",
            ManageInspectionTemplates => "Create and publish checklist versions and set inspection schedules.",
            IssueForms => "Generate inspections, issue and reprint numbered forms, and record returned, void and missing forms.",
            EncodeInspections => "Encode returned checklists (SM-F01) and concern slips (SM-F02) exactly as written on paper.",
            ReviewInspections => "Accept encoded inspections or return them for correction (never your own).",
            ManageIssues => "Set priority, owner and target date for maintenance concerns, and send one to the owner's decision queue when needed.",
            AssignWork => "Create work orders for concerns, assign the lead and crew, move work between stages, cancel (with approval) and reopen.",
            LogWork => "Record each person's actual contribution (SM-F05) and the materials used.",
            VerifyWork => "Record an independent verification (SM-F06). Nobody verifies work they did or led.",
            ManagePlans => "Set up preventive maintenance plans, equipment maintenance profiles and the limits a qualified operator approved.",
            RecordReadings => "Record pool, elevator and utility readings (SM-F08/09/10), service, breakdowns and returns to service.",
            ViewIncidents => "See night incident records (SM-F07) and duty turnovers. Restricted: not part of general maintenance viewing.",
            ManageIncidents => "Record night incidents against the Overnight Duty roster, their response times, and the morning turnover (SM-F12).",
        }
    }

    /// Permissions that can lock people out or expose everything: shown with a
    /// warning in the matrix and confirmed before saving.
    pub fn is_sensitive(self) -> bool {
        matches!(self, ManagePeople | ManageAccess | ManageSettings | ManageWorkforce | ManageClinic | BackupWorkforce)
    }
}

/// What every person in a role can do unless the matrix says otherwise.
pub fn role_defaults(role: UserRole) -> &'static [Permission] {
    match role {
        // Everyone keeps reaching every existing project: the owner's Showcase
        // shows both kinds of work, and staff could already reach routine jobs.
        UserRole::VipClient => &[SignOffProjects, CommentOnPhotos, AnswerDecisions, BookQuietDays, AccessConstruction, AccessMaintenance],
        UserRole::SiteMonitor => &[
            UpdateProgress, UploadPhotos, ManagePhotoNotes, ManageCrew, OperateEquipment, RaiseIssues, ManageSchedule, AccessConstruction, AccessMaintenance,
        ],
        UserRole::OfficeAdmin => &[
            ManageProjects, UpdateProgress, UploadPhotos, ManagePhotoNotes, ManageCrew, OperateEquipment, ManageEquipment,
            ManageWorkforce, ManageClinic, ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations, ManageSignatories,
            PrintWorkforce, ApproveJobOrders, BackupWorkforce, RaiseIssues, PublishDecisions, ManageSchedule, ManageMap, ManagePeople, ManageAccess, ManageSettings,
            AccessConstruction, AccessMaintenance,
        ],
    }
}

/// One person's departures from their role's defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AccessOverrides {
    #[serde(default)]
    pub granted: Vec<Permission>,
    #[serde(default)]
    pub revoked: Vec<Permission>,
}

impl AccessOverrides {
    /// Drops no-op entries (granting a default, revoking a non-default) and
    /// sorts, so the same access always serialises the same way.
    pub fn normalized(&self, role: UserRole) -> Self {
        let defaults = role_defaults(role);
        let mut granted: Vec<Permission> = self.granted.iter().copied().filter(|p| !defaults.contains(p)).collect();
        let mut revoked: Vec<Permission> =
            self.revoked.iter().copied().filter(|p| defaults.contains(p) && !self.granted.contains(p)).collect();
        granted.sort();
        granted.dedup();
        revoked.sort();
        revoked.dedup();
        AccessOverrides { granted, revoked }
    }

    pub fn effective(&self, role: UserRole) -> Vec<Permission> {
        let mut out: Vec<Permission> = role_defaults(role).iter().copied().filter(|p| !self.revoked.contains(p)).collect();
        out.extend(self.granted.iter().copied());
        // Internal maintenance records never reach the owner, whatever is ticked.
        if role == UserRole::VipClient {
            out.retain(|p| !p.is_maintenance());
        }
        out.sort();
        out.dedup();
        out
    }

    /// Overrides that produce exactly `wanted` for this role.
    pub fn from_effective(role: UserRole, wanted: &[Permission]) -> Self {
        let defaults = role_defaults(role);
        AccessOverrides {
            granted: wanted.iter().copied().filter(|p| !defaults.contains(p)).collect(),
            revoked: defaults.iter().copied().filter(|p| !wanted.contains(p)).collect(),
        }
        .normalized(role)
    }

    pub fn is_default(&self) -> bool {
        self.granted.is_empty() && self.revoked.is_empty()
    }
}

/// Who may see a field report: the office sees every report, the owner sees
/// what was sent to them, and everyone else sees only the reports they wrote.
pub fn can_see_report(user: &User, report: &DecisionAlert) -> bool {
    if user.role == UserRole::VipClient {
        report.status.owner_can_see()
    } else if user.can(Permission::PublishDecisions) {
        true
    } else {
        report.reported_by == Some(user.id)
    }
}

/// Minimum rules for a password; `None` when it's acceptable.
pub fn password_problem(password: &str, username: &str) -> Option<&'static str> {
    let p = password;
    // Never trimmed silently: a pasted space would make the password fail at sign-in.
    if p.trim() != p {
        return Some("Don't start or end the password with a space.");
    }
    if p.chars().count() < 8 {
        return Some("Use at least 8 characters.");
    }
    if p.chars().count() > 128 {
        return Some("Use at most 128 characters.");
    }
    if !username.is_empty() && p.eq_ignore_ascii_case(username.trim()) {
        return Some("Don't use your username as your password.");
    }
    let first = p.chars().next().unwrap_or(' ');
    if p.chars().all(|c| c == first) {
        return Some("That password is too easy to guess.");
    }
    None
}

/// Whether this person may work in `area`. Site Monitors are limited to the
/// zones the office assigned them and every zone inside those; others aren't limited.
pub fn works_in(user: &User, area: Uuid, parent_of: impl Fn(Uuid) -> Option<Uuid>) -> bool {
    if user.role != UserRole::SiteMonitor {
        return true;
    }
    let mut cursor = Some(area);
    // The hop limit guards against a malformed parent loop.
    for _ in 0..64 {
        let Some(z) = cursor else { return false };
        if user.assigned_area_ids.contains(&z) {
            return true;
        }
        cursor = parent_of(z);
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn monitors_work_only_in_their_zones_and_the_zones_inside() {
        use super::*;
        let (garden, rose, pool) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let parent = |z: Uuid| (z == rose).then_some(garden);
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::from_u128(9), "name": "Ana", "role": "SiteMonitor", "phone": "", "username": "ana",
            "assigned_area_ids": [garden], "is_active": true
        }))
        .unwrap();
        assert!(works_in(&u, garden, parent));
        assert!(works_in(&u, rose, parent));
        assert!(!works_in(&u, pool, parent));
        u.assigned_area_ids.clear();
        assert!(!works_in(&u, garden, parent));
        u.role = UserRole::OfficeAdmin;
        assert!(works_in(&u, pool, parent));
    }

    use super::*;

    #[test]
    fn overrides_round_trip_through_effective() {
        let role = UserRole::SiteMonitor;
        let wanted = vec![UpdateProgress, UploadPhotos, ManageMap];
        let o = AccessOverrides::from_effective(role, &wanted);
        assert_eq!(o.granted, vec![ManageMap]);
        assert!(o.revoked.contains(&ManageCrew) && !o.revoked.contains(&UploadPhotos));
        let mut eff = o.effective(role);
        eff.sort();
        let mut w = wanted.clone();
        w.sort();
        assert_eq!(eff, w);
        assert!(AccessOverrides::from_effective(role, role_defaults(role)).is_default());
    }

    #[test]
    fn every_permission_is_in_one_group() {
        for p in Permission::ALL {
            assert_eq!(GROUPS.iter().filter(|(_, ps)| ps.contains(&p)).count(), 1, "{p:?}");
        }
    }

    #[test]
    fn site_team_only_sees_their_own_reports() {
        use crate::models::*;
        use chrono::Utc;
        use uuid::Uuid;
        let person = |role: UserRole| {
            let access = AccessOverrides::default();
            User {
                id: Uuid::new_v4(),
                name: "x".into(),
                role,
                phone: String::new(),
                username: String::new(),
                assigned_area_ids: vec![],
                is_active: true,
                permissions: access.effective(role),
                access,
                must_change_password: false,
                last_sign_in_at: None,
                last_workspace: None,
                appearance: Default::default(),
            }
        };
        let (ana, jun, office, owner) =
            (person(UserRole::SiteMonitor), person(UserRole::SiteMonitor), person(UserRole::OfficeAdmin), person(UserRole::VipClient));
        let report = |by: Option<Uuid>, status: DecisionStatus| DecisionAlert {
            id: Uuid::new_v4(),
            work_item_id: Uuid::new_v4(),
            area_id: Uuid::new_v4(),
            urgency: UrgencyLevel::Standard,
            category: AlertCategory::MaterialDelay,
            title: "t".into(),
            issue_description: "d".into(),
            mitigation_action_taken: String::new(),
            option_a_label: None,
            option_b_label: None,
            status,
            created_at: Utc::now(),
            resolved_at: None,
            photo_url: None,
            reported_by: by,
            office_note: None,
        };
        let anas = report(Some(ana.id), DecisionStatus::OfficeApproved);
        assert!(can_see_report(&ana, &anas));
        assert!(!can_see_report(&jun, &anas), "another site monitor");
        assert!(can_see_report(&office, &anas));
        assert!(!can_see_report(&owner, &anas), "office decisions stay with the office");
        // Even once it's with the owner, other site staff don't see it; reports with no recorded author neither.
        assert!(!can_see_report(&jun, &report(Some(ana.id), DecisionStatus::PublishedPendingClient)));
        assert!(!can_see_report(&jun, &report(None, DecisionStatus::DraftInAdminQueue)));
        assert!(can_see_report(&owner, &report(Some(ana.id), DecisionStatus::PublishedPendingClient)));
    }

    #[test]
    fn password_rules() {
        assert!(password_problem("short", "").is_some());
        assert!(password_problem("aaaaaaaaaaaa", "").is_some());
        assert!(password_problem("ana@estate.ph", "ana@estate.ph").is_some());
        assert!(password_problem("correct horse battery", "ana@estate.ph").is_none());
        assert!(password_problem("correct horse battery ", "").is_some(), "a trailing space is refused, not trimmed");
        assert!(password_problem(" correct horse battery", "").is_some());
    }

    #[test]
    fn workspaces_follow_entry_permissions_and_keep_shared_records_visible() {
        use super::*;
        use crate::models::{Domain, WorkStream};
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::from_u128(1), "name": "Ana", "role": "SiteMonitor", "phone": "", "username": "ana", "assigned_area_ids": []
        }))
        .unwrap();
        u.permissions = AccessOverrides::default().effective(UserRole::SiteMonitor);
        assert_eq!(u.workspaces(), vec![Domain::Construction, Domain::Maintenance], "existing staff keep both");
        assert!(u.sees_domain(None) && u.sees_domain(Some(Domain::Maintenance)));
        u.last_workspace = Some(Domain::Maintenance);
        assert_eq!(u.home_workspace(), Some(Domain::Maintenance));
        // Revoking Maintenance hides its records, falls back to Construction, and keeps shared ones.
        u.access = AccessOverrides { granted: vec![], revoked: vec![AccessMaintenance] };
        u.permissions = u.access.effective(UserRole::SiteMonitor);
        assert!(!u.sees_domain(Some(Domain::Maintenance)));
        assert!(u.sees_domain(Some(Domain::Construction)) && u.sees_domain(None));
        assert_eq!(u.home_workspace(), Some(Domain::Construction), "a remembered workspace never outlives the permission");
        // No workspace at all: nothing domain-owned, not even shared records.
        u.access.revoked.push(AccessConstruction);
        u.permissions = u.access.effective(UserRole::SiteMonitor);
        assert!(!u.sees_domain(None) && u.home_workspace().is_none());
        // Classification rules.
        assert_eq!(Domain::for_stream(WorkStream::CapitalProject), Some(Domain::Construction));
        assert_eq!(Domain::for_stream(WorkStream::RoutineMaintenance), Some(Domain::Maintenance));
        assert_eq!(Domain::for_stream(WorkStream::ReactiveRepair), None, "reactive repairs go to admin review");
        assert_eq!(Domain::parse("maintenance"), Some(Domain::Maintenance));
        assert_eq!(Permission::ALL.len(), GROUPS.iter().map(|(_, g)| g.len()).sum::<usize>(), "every permission is in one matrix group");
    }

    #[test]
    fn maintenance_permissions_start_off_and_never_reach_the_owner() {
        use super::*;
        for role in [UserRole::VipClient, UserRole::SiteMonitor, UserRole::OfficeAdmin] {
            assert!(AccessOverrides::default().effective(role).iter().all(|p| !p.is_maintenance()), "{role:?} starts without maintenance grants");
        }
        let granted = AccessOverrides { granted: MAINTENANCE.to_vec(), revoked: vec![] };
        assert!(granted.effective(UserRole::VipClient).iter().all(|p| !p.is_maintenance()), "even when ticked, the owner gets none");
        assert!(granted.effective(UserRole::SiteMonitor).contains(&ViewMaintenance));
    }
}
