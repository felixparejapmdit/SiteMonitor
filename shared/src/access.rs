//! Access matrix: what each person may do.
//!
//! Every role starts from a default set of permissions; the Office Admin can
//! then grant extra permissions to, or take defaults away from, one person.
//! The effective set is `role defaults + granted - revoked`, and the server
//! checks it on every action.

use serde::{Deserialize, Serialize};

use uuid::Uuid;

use crate::models::{DecisionAlert, Notification, NotificationKind, User, UserRole};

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
    AccessFinancial,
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
    // Residential Maintenance (Phase 10; off for everyone until granted, never for the owner)
    ViewResidential,
    ManageResidential,
    // Residential work, monitoring and alerts (Phase 11; same rules)
    WorkResidential,
    ManageResidentialAlerts,
    // Financial records (Phase 13; D-76): off for everyone until granted, and all need AccessFinancial.
    ViewFinancial,
    EditFinancial,
    ApproveFinancial,
    // Infraction & disciplinary management (IDM, Phase 22): off for everyone until granted, never for a
    // Maytungkulin; a VIP may hold the reading ones only (INFRACTION_READ).
    ViewInfractions,
    RecordInfractions,
    DecideFindings,
    ApproveDiscipline,
    ManageInfractionSettings,
    ViewInfractionEvidence,
    TranscribeStatements,
    VerifyTranscriptions,
    PrintInfractions,
    ViewRepeatInfractions,
    // Construction progress (Phases 26–31): off for everyone until granted, need the Construction
    // workspace, and never effective for the owner until the published reports are verified (D9).
    ViewConstructionProgress,
    RecordDailyProgress,
    VerifyAccomplishments,
    PublishProgressReports,
    ManageConstructionSchedule,
    ManageMaterials,
    ManageStock,
    ApproveVariations,
    ViewProgressAudit,
}

use Permission::*;

/// Internal maintenance permissions: denied by default, and never effective for the owner.
pub const MAINTENANCE: [Permission; 14] = [
    ViewMaintenance, AssignMonitors, ManageInspectionTemplates, IssueForms, EncodeInspections, ReviewInspections, ManageIssues, AssignWork, LogWork,
    VerifyWork, ManagePlans, RecordReadings, ViewIncidents, ManageIncidents,
];

/// Residential Maintenance permissions: denied by default, never effective for the owner (open question O-05).
pub const RESIDENTIAL: [Permission; 4] = [ViewResidential, ManageResidential, WorkResidential, ManageResidentialAlerts];

/// Financial record permissions (D-76): denied by default, they need the Financial workspace too;
/// a VIP may hold `ViewFinancial` only, and a Maytungkulin none.
pub const FINANCIAL: [Permission; 3] = [ViewFinancial, EditFinancial, ApproveFinancial];

/// Infraction & disciplinary management (IDM): denied by default for every role; each action has its own grant.
pub const INFRACTIONS: [Permission; 10] = [
    ViewInfractions, RecordInfractions, DecideFindings, ApproveDiscipline, ManageInfractionSettings, ViewInfractionEvidence, TranscribeStatements,
    VerifyTranscriptions, PrintInfractions, ViewRepeatInfractions,
];

/// The IDM permissions a VIP may be granted: reading only. The rest are never effective for the owner.
pub const INFRACTION_READ: [Permission; 4] = [ViewInfractions, ViewInfractionEvidence, PrintInfractions, ViewRepeatInfractions];

/// Construction progress: denied by default for every role; each needs `AccessConstruction` too.
pub const CONSTRUCTION_PROGRESS: [Permission; 9] = [
    ViewConstructionProgress, RecordDailyProgress, VerifyAccomplishments, PublishProgressReports, ManageConstructionSchedule, ManageMaterials,
    ManageStock, ApproveVariations, ViewProgressAudit,
];

/// Permissions grouped the way the access matrix shows them.
pub const GROUPS: &[(&str, &[Permission])] = &[
    ("Projects", &[ManageProjects, UpdateProgress, SignOffProjects]),
    ("Site photos", &[UploadPhotos, ManagePhotoNotes, CommentOnPhotos]),
    ("Crew & equipment", &[ManageCrew, OperateEquipment, ManageEquipment]),
    (
        "Workforce",
        &[ManageWorkforce, ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations, ManageSignatories, PrintWorkforce, ApproveJobOrders, BackupWorkforce, ManageClinic],
    ),
    ("Issues & decisions", &[RaiseIssues, PublishDecisions, AnswerDecisions]),
    ("Schedule", &[ManageSchedule, BookQuietDays]),
    ("Estate map", &[ManageMap]),
    ("Administration", &[ManagePeople, ManageAccess, ManageSettings]),
    ("Workspaces", &[AccessConstruction, AccessMaintenance, AccessFinancial]),
    ("Maintenance", &MAINTENANCE),
    ("Residential", &RESIDENTIAL),
    ("Financial", &FINANCIAL),
    ("Infractions & discipline", &INFRACTIONS),
    ("Construction progress", &CONSTRUCTION_PROGRESS),
];

impl Permission {
    pub const ALL: [Permission; 71] = [
        ManageProjects, UpdateProgress, SignOffProjects, UploadPhotos, ManagePhotoNotes, CommentOnPhotos, ManageCrew,
        OperateEquipment, ManageEquipment, ManageWorkforce, ManageClinic, ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations,
        ManageSignatories, PrintWorkforce, ApproveJobOrders, BackupWorkforce, RaiseIssues, PublishDecisions, AnswerDecisions, ManageSchedule, BookQuietDays,
        ManageMap, ManagePeople, ManageAccess, ManageSettings, AccessConstruction, AccessMaintenance, AccessFinancial, ViewMaintenance, AssignMonitors,
        ManageInspectionTemplates, IssueForms, EncodeInspections, ReviewInspections, ManageIssues, AssignWork, LogWork, VerifyWork,
        ManagePlans, RecordReadings, ViewIncidents, ManageIncidents, ViewResidential, ManageResidential, WorkResidential, ManageResidentialAlerts,
        ViewFinancial, EditFinancial, ApproveFinancial, ViewInfractions, RecordInfractions, DecideFindings, ApproveDiscipline,
        ManageInfractionSettings, ViewInfractionEvidence, TranscribeStatements, VerifyTranscriptions, PrintInfractions, ViewRepeatInfractions,
        ViewConstructionProgress, RecordDailyProgress, VerifyAccomplishments, PublishProgressReports, ManageConstructionSchedule, ManageMaterials,
        ManageStock, ApproveVariations, ViewProgressAudit,
    ];

    pub fn is_maintenance(self) -> bool {
        MAINTENANCE.contains(&self)
    }

    pub fn is_financial(self) -> bool {
        FINANCIAL.contains(&self)
    }

    pub fn is_residential(self) -> bool {
        RESIDENTIAL.contains(&self)
    }

    pub fn is_infraction(self) -> bool {
        INFRACTIONS.contains(&self)
    }

    pub fn is_construction_progress(self) -> bool {
        CONSTRUCTION_PROGRESS.contains(&self)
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
            AccessFinancial => "Financial workspace",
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
            ViewResidential => "See Residential Maintenance",
            ManageResidential => "Set up Residential Maintenance",
            WorkResidential => "Do Residential work",
            ManageResidentialAlerts => "Handle Residential alerts",
            ViewFinancial => "See Financial records",
            EditFinancial => "Record Financial work",
            ApproveFinancial => "Approve Financial decisions",
            ViewInfractions => "See infraction cases",
            RecordInfractions => "Record infraction cases",
            DecideFindings => "Decide findings",
            ApproveDiscipline => "Approve disciplinary actions",
            ManageInfractionSettings => "Infraction categories, actions & thresholds",
            ViewInfractionEvidence => "See statements & evidence",
            TranscribeStatements => "Transcribe statements",
            VerifyTranscriptions => "Verify transcriptions",
            PrintInfractions => "Print infraction records",
            ViewRepeatInfractions => "See repeat-infraction history",
            ViewConstructionProgress => "See construction progress",
            RecordDailyProgress => "Record daily progress",
            VerifyAccomplishments => "Verify accomplishments",
            PublishProgressReports => "Publish progress reports",
            ManageConstructionSchedule => "Plan activities & templates",
            ManageMaterials => "Plan materials & procurement",
            ManageStock => "Receive & issue stock",
            ApproveVariations => "Approve plan changes",
            ViewProgressAudit => "See the progress audit trail",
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
            AccessFinancial => "Open the Financial workspace. Financial records and actions have their own access checks.",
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
            ViewResidential => "See the Residential overview, zones, rooms, work history and the import review. Rooms are named only on a zone page, and only for zones in your reach.",
            ManageResidential => "Link a Residential zone to a zone on the estate map and resolve import-review items. Every change is logged with its reason.",
            WorkResidential => "Create and update Residential work orders, convert plans into work orders, log monitoring observations and report findings. Reading still needs See Residential Maintenance.",
            ManageResidentialAlerts => "Acknowledge, assign, resolve and verify Residential alerts, and verify Residential work and findings. A person never verifies what they submitted or resolved themselves.",
            ViewFinancial => "See Financial projects, their totals, the review queue and the audit trail. Needs the Financial workspace. Reading only.",
            EditFinancial => "Record Financial work: projects, BOQ items, purchases, charges, delivery batches, incomes and receipts. Every change is logged. Not available to the owner.",
            ApproveFinancial => "Commit an import, close out and reopen a project, delete a record that has history, and decide Financial stages. Resolving a review item needs a reason. Not available to the owner.",
            ViewInfractions => "Search and open infraction cases: the tagged people, findings and disciplinary actions, and each case's history. Every other infraction permission needs this one to be useful.",
            RecordInfractions => "Open and edit cases, tag people, add statements and upload originals, propose disciplinary actions and move a case along. Not available to the owner.",
            DecideFindings => "Record each person's finding (confirmed, cleared, dismissed, overturned), and dismiss or reopen a case. A change to a confirmed finding needs a reason. Not available to the owner.",
            ApproveDiscipline => "Approve or reject a proposed disciplinary action, never one you proposed yourself. Nothing is applied automatically. Not available to the owner.",
            ManageInfractionSettings => "Maintain the infraction categories, the disciplinary action types and the repeat-infraction thresholds. Retired entries stay in old cases. Not available to the owner.",
            ViewInfractionEvidence => "Open the uploaded original statements and documents, and read their transcriptions. Every opening is logged.",
            TranscribeStatements => "Type or paste the text of a handwritten statement next to its original. Each save is a new revision; the original is never changed. Not available to the owner.",
            VerifyTranscriptions => "Mark a transcription as checked against its original, never one you edited last. Not available to the owner.",
            PrintInfractions => "Print a case summary, a person's history or a verified statement, or save them as PDF. Every print is logged.",
            ViewRepeatInfractions => "See how many confirmed infractions each person has in the last 30, 90, 180 and 365 days, and the threshold alerts.",
            ViewConstructionProgress => "See project plans, activities and their physical, verified and accepted progress, for projects in your reach (and on whose team you are, where a project has a team). Needs the Construction workspace.",
            RecordDailyProgress => "Record daily quantities, crews, blockers and no-work days for your projects. Not available to the owner.",
            VerifyAccomplishments => "Verify or reject recorded accomplishments, never ones you recorded yourself. Not available to the owner.",
            PublishProgressReports => "Publish daily, weekly and monthly progress reports. A published report is never changed, only superseded. Not available to the owner.",
            ManageConstructionSchedule => "Add and change project activities, weights and templates, and manage project teams. Every change is logged. Not available to the owner.",
            ManageMaterials => "Plan material requirements and procurement for activities. No prices are shown here; costs stay in Financial. Not available to the owner.",
            ManageStock => "Receive, inspect, reserve and issue stock in the shared materials ledger. Not available to the owner.",
            ApproveVariations => "Approve changes to the plan's scope, quantities or baseline, never ones you proposed yourself. Not available to the owner.",
            ViewProgressAudit => "Read the append-only audit trail of construction progress changes. Not available to the owner.",
        }
    }

    /// Permissions that can lock people out or expose everything: shown with a
    /// warning in the matrix and confirmed before saving.
    pub fn is_sensitive(self) -> bool {
        matches!(self, ManagePeople | ManageAccess | ManageSettings | ManageWorkforce | ManageClinic | BackupWorkforce | AccessFinancial | ViewResidential | ManageResidential | WorkResidential | ManageResidentialAlerts | ViewFinancial | EditFinancial | ApproveFinancial)
            || self.is_infraction()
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
        // Least privilege: everything is granted per person in the access matrix.
        UserRole::OfficeStaff => &[],
        // The worker's own portal is not a permission; nothing can be granted.
        UserRole::Maytungkulin => &[],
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
        if role == UserRole::Maytungkulin {
            return Self::default();
        }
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
        // Internal maintenance records and the clinic ledger never reach the owner, whatever is ticked.
        if role == UserRole::VipClient {
            out.retain(|p| !p.is_maintenance() && !p.is_residential() && *p != ManageClinic && !matches!(p, EditFinancial | ApproveFinancial));
            out.retain(|p| !p.is_infraction() || INFRACTION_READ.contains(p));
            // D9: the owner sees construction progress only once published reports are verified (B3).
            out.retain(|p| !p.is_construction_progress());
        }
        // Construction progress needs the Construction workspace as well.
        if !out.contains(&AccessConstruction) {
            out.retain(|p| !p.is_construction_progress());
        }
        // Financial records need the Financial workspace as well (D-76).
        if !out.contains(&AccessFinancial) {
            out.retain(|p| !p.is_financial());
        }
        // A Maytungkulin gets no permission, whatever is stored or ticked.
        if role == UserRole::Maytungkulin {
            out.clear();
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

/// Whether a stored notice shows to this person (D-48). One about estate work
/// (from a workspace, about a work item, or the owner's digest) needs a
/// workspace that holds it; personal and shared notices always show.
pub fn can_see_notice(user: &User, n: &Notification) -> bool {
    // A deadline warning is estate work even without a work item (the Quiet Day notice).
    let estate = n.domain.is_some()
        || n.work_item_id.is_some()
        || matches!(n.kind, NotificationKind::DailyDigest | NotificationKind::DeadlineWarning);
    !estate || user.sees_domain(n.domain)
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

/// Whether this person may work in `area`. Site Monitors and Office Staff are
/// limited to the zones the office assigned them and every zone inside those;
/// others aren't limited.
pub fn works_in(user: &User, area: Uuid, parent_of: impl Fn(Uuid) -> Option<Uuid>) -> bool {
    if !user.role.zone_scoped() {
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
                worker_id: None,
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

    #[test]
    fn clinic_records_never_reach_the_owner_and_existing_roles_keep_their_workspaces() {
        use super::*;
        let clinic = AccessOverrides { granted: vec![ManageClinic], revoked: vec![] };
        assert!(!clinic.effective(UserRole::VipClient).contains(&ManageClinic), "even when ticked (HOST-317-01)");
        assert!(clinic.effective(UserRole::OfficeStaff).contains(&ManageClinic));
        assert!(AccessOverrides::default().effective(UserRole::OfficeAdmin).contains(&ManageClinic));
        // Staff with no workspace are denied by default; today's roles start with both, so they keep today's reads (D-07).
        for role in [UserRole::VipClient, UserRole::OfficeAdmin, UserRole::SiteMonitor] {
            assert!([AccessConstruction, AccessMaintenance].iter().all(|p| role_defaults(role).contains(p)), "{role:?}");
        }
    }

    #[test]
    fn residential_permissions_start_off_are_sensitive_and_never_reach_the_owner_or_a_maytungkulin() {
        use super::*;
        for role in UserRole::ALL {
            assert!(RESIDENTIAL.iter().all(|p| !role_defaults(role).contains(p)), "{role:?} starts without Residential access");
        }
        let grant = AccessOverrides { granted: RESIDENTIAL.to_vec(), revoked: vec![] };
        for role in [UserRole::OfficeAdmin, UserRole::OfficeStaff, UserRole::SiteMonitor] {
            assert!(RESIDENTIAL.iter().all(|p| grant.effective(role).contains(p)), "{role:?} can be granted both");
        }
        assert!(grant.effective(UserRole::VipClient).iter().all(|p| !p.is_residential()), "hard-denied for the owner (O-05)");
        assert!(grant.effective(UserRole::Maytungkulin).is_empty());
        assert!(RESIDENTIAL.iter().all(|p| p.is_sensitive() && !p.is_maintenance()));
        assert_eq!((ViewResidential.label(), ManageResidential.label()), ("See Residential Maintenance", "Set up Residential Maintenance"));
        assert_eq!((WorkResidential.label(), ManageResidentialAlerts.label()), ("Do Residential work", "Handle Residential alerts"));
        assert_eq!(RESIDENTIAL.len(), 4);
        for p in Permission::ALL {
            assert_eq!(p.is_residential(), RESIDENTIAL.contains(&p));
        }
    }

    #[test]
    fn new_roles_start_with_nothing_and_a_maytungkulin_can_never_be_granted_anything() {
        use super::*;
        assert!(AccessOverrides::default().effective(UserRole::OfficeStaff).is_empty());
        let everything = AccessOverrides { granted: Permission::ALL.to_vec(), revoked: vec![] };
        assert_eq!(everything.effective(UserRole::OfficeStaff).len(), Permission::ALL.len(), "Office Staff can be granted anything");
        assert!(everything.effective(UserRole::Maytungkulin).is_empty(), "even with every box ticked");
        assert!(everything.normalized(UserRole::Maytungkulin).is_default(), "and nothing is stored");
        assert!(!UserRole::Maytungkulin.is_staff() && !UserRole::VipClient.is_staff());
        assert!(UserRole::OfficeStaff.is_staff() && UserRole::OfficeStaff.zone_scoped() && !UserRole::OfficeAdmin.zone_scoped());
    }

    #[test]
    fn financial_entry_is_explicit_and_never_grants_operational_records() {
        use crate::models::Domain;
        for role in UserRole::ALL {
            assert!(!role_defaults(role).contains(&AccessFinancial), "{role:?} keeps its existing defaults");
        }
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "name": "", "role": "OfficeStaff", "phone": "", "username": "", "assigned_area_ids": []
        })).unwrap();
        u.access = AccessOverrides { granted: vec![AccessFinancial], revoked: vec![] };
        u.permissions = u.access.effective(u.role);
        u.last_workspace = Some(Domain::Financial);
        assert_eq!(u.workspaces(), vec![Domain::Financial]);
        assert_eq!(u.home_workspace(), Some(Domain::Financial));
        assert!(u.sees_domain(Some(Domain::Financial)));
        for domain in [None, Some(Domain::Construction), Some(Domain::Maintenance)] {
            assert!(!u.sees_domain(domain), "Financial alone cannot open {domain:?}");
        }
        assert!(!Domain::in_view(Some(Domain::Financial), None), "the Financial view never inherits unclassified estate work");
        assert!(Domain::in_view(Some(Domain::Construction), None), "existing operational shared records stay visible");
        u.permissions = vec![AccessConstruction];
        assert_eq!(u.home_workspace(), Some(Domain::Construction), "revoking Financial invalidates its remembered selection");
        assert!(!u.sees_domain(Some(Domain::Financial)));
        let grant = AccessOverrides { granted: vec![AccessFinancial], revoked: vec![] };
        assert!(grant.effective(UserRole::VipClient).contains(&AccessFinancial), "VIP can be explicitly granted read-only entry");
        assert!(!grant.effective(UserRole::Maytungkulin).contains(&AccessFinancial));
        assert!(AccessFinancial.is_sensitive());
    }

    #[test]
    fn financial_record_permissions_start_off_need_the_workspace_and_have_hard_denials() {
        use super::*;
        assert_eq!(Permission::ALL.len(), 71, "49 before Phase 13, three Financial (D-76), ten IDM (Phase 22) and nine Construction progress (Phase 26)");
        for role in UserRole::ALL {
            assert!(FINANCIAL.iter().all(|p| !role_defaults(role).contains(p)), "{role:?} starts without Financial records, Office Admin included (D-44)");
        }
        let all_three = AccessOverrides { granted: FINANCIAL.to_vec(), revoked: vec![] };
        // Without the workspace nothing is effective, even when ticked.
        for role in [UserRole::OfficeAdmin, UserRole::OfficeStaff, UserRole::SiteMonitor, UserRole::VipClient] {
            assert!(all_three.effective(role).iter().all(|p| !p.is_financial()), "{role:?}: the workspace is needed too");
        }
        let with_workspace = AccessOverrides { granted: [vec![AccessFinancial], FINANCIAL.to_vec()].concat(), revoked: vec![] };
        for role in [UserRole::OfficeAdmin, UserRole::OfficeStaff, UserRole::SiteMonitor] {
            assert!(FINANCIAL.iter().all(|p| with_workspace.effective(role).contains(p)), "{role:?} can be granted all three");
        }
        // A VIP may hold ViewFinancial only; the other two are hard-denied even when ticked (03:15).
        let vip = with_workspace.effective(UserRole::VipClient);
        assert!(vip.contains(&ViewFinancial) && vip.contains(&AccessFinancial));
        assert!(!vip.contains(&EditFinancial) && !vip.contains(&ApproveFinancial));
        // A Maytungkulin is denied all four.
        assert!(with_workspace.effective(UserRole::Maytungkulin).is_empty());
        assert!(with_workspace.normalized(UserRole::Maytungkulin).is_default());
        // Each one is sensitive, named as D-76 says, in one group of its own, and none is a maintenance or Residential permission.
        assert!(FINANCIAL.iter().all(|p| p.is_sensitive() && !p.is_maintenance() && !p.is_residential()));
        assert_eq!((ViewFinancial.label(), EditFinancial.label(), ApproveFinancial.label()), ("See Financial records", "Record Financial work", "Approve Financial decisions"));
        assert_eq!(GROUPS.iter().find(|(g, _)| *g == "Financial").map(|(_, ps)| ps.len()), Some(3));
        for p in Permission::ALL {
            assert_eq!(p.is_financial(), FINANCIAL.contains(&p));
        }
        // Revoking the workspace takes the three away from one person.
        let revoked = AccessOverrides { granted: with_workspace.granted.clone(), revoked: vec![] }.normalized(UserRole::OfficeStaff);
        assert!(AccessOverrides { granted: revoked.granted.into_iter().filter(|p| *p != AccessFinancial).collect(), revoked: vec![] }.effective(UserRole::OfficeStaff).is_empty());
    }

    #[test]
    fn estate_notices_need_an_operational_workspace_and_shared_ones_always_show() {
        use super::*;
        use crate::models::{Domain, Notification, NotificationKind};
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "name": "", "role": "OfficeAdmin", "phone": "", "username": "", "assigned_area_ids": []
        }))
        .unwrap();
        let notice = |kind, work_item_id, domain| Notification {
            id: Uuid::nil(), audience: UserRole::OfficeAdmin, kind, work_item_id, title: String::new(), body: String::new(), lines: vec![],
            visible_from: chrono::Utc::now(), created_at: chrono::Utc::now(), dismissed: false, domain,
        };
        let repair = notice(NotificationKind::DeadlineWarning, Some(Uuid::from_u128(1)), None);
        let maintenance = notice(NotificationKind::General, Some(Uuid::from_u128(2)), Some(Domain::Maintenance));
        let digest = notice(NotificationKind::DailyDigest, None, None);
        let quiet_day = notice(NotificationKind::DeadlineWarning, None, None);
        let shared = [notice(NotificationKind::MorningRosterPrompt, None, None), notice(NotificationKind::General, None, None)];
        u.permissions = vec![AccessFinancial, ManageWorkforce];
        for estate in [&repair, &maintenance, &digest, &quiet_day] {
            assert!(!can_see_notice(&u, estate), "Financial alone: {:?}", estate.kind);
        }
        assert!(shared.iter().all(|n| can_see_notice(&u, n)), "the roster prompt and profile requests stay shared");
        u.permissions = vec![AccessConstruction];
        assert!(can_see_notice(&u, &repair) && can_see_notice(&u, &digest) && can_see_notice(&u, &quiet_day), "unclassified work shows in either operational workspace");
        assert!(!can_see_notice(&u, &maintenance), "another workspace's notice stays hidden");
        u.permissions = vec![AccessMaintenance];
        assert!(can_see_notice(&u, &quiet_day), "Maintenance alone sees the Quiet Day notice");
        u.permissions = vec![];
        assert!(shared.iter().all(|n| can_see_notice(&u, n)), "a personal notice (a Maytungkulin's) needs no workspace");
    }
    #[test]
    fn infraction_permissions_start_off_have_role_ceilings_and_one_group() {
        for role in [UserRole::OfficeAdmin, UserRole::OfficeStaff, UserRole::SiteMonitor, UserRole::VipClient, UserRole::Maytungkulin] {
            assert!(!role_defaults(role).iter().any(|p| p.is_infraction()), "{role:?}: no IDM permission by default");
        }
        let all = AccessOverrides { granted: INFRACTIONS.to_vec(), revoked: vec![] };
        assert_eq!(all.effective(UserRole::OfficeStaff).iter().filter(|p| p.is_infraction()).count(), 10, "Office Staff can be granted every one");
        let vip: Vec<Permission> = all.effective(UserRole::VipClient).into_iter().filter(|p| p.is_infraction()).collect();
        assert_eq!(vip, INFRACTION_READ.to_vec(), "a VIP keeps the reading ones only");
        assert!(all.effective(UserRole::Maytungkulin).is_empty(), "a Maytungkulin never gets IDM");
        assert!(INFRACTIONS.iter().all(|p| p.is_sensitive()));
        assert_eq!(GROUPS.iter().filter(|(_, g)| g.iter().any(|p| p.is_infraction())).count(), 1);
    }

    #[test]
    fn construction_progress_permissions_start_off_need_the_workspace_and_skip_the_owner() {
        for role in UserRole::ALL {
            assert!(!role_defaults(role).iter().any(|p| p.is_construction_progress()), "{role:?}: none by default");
        }
        let all = AccessOverrides { granted: CONSTRUCTION_PROGRESS.to_vec(), revoked: vec![] };
        assert_eq!(all.effective(UserRole::OfficeAdmin).iter().filter(|p| p.is_construction_progress()).count(), 9, "the admin holds Construction");
        assert!(all.effective(UserRole::OfficeStaff).iter().all(|p| !p.is_construction_progress()), "Office Staff without the workspace: none");
        let with_workspace = AccessOverrides { granted: [CONSTRUCTION_PROGRESS.to_vec(), vec![AccessConstruction]].concat(), revoked: vec![] };
        assert_eq!(with_workspace.effective(UserRole::OfficeStaff).iter().filter(|p| p.is_construction_progress()).count(), 9);
        assert!(with_workspace.effective(UserRole::VipClient).iter().all(|p| !p.is_construction_progress()), "D9: none for the owner yet");
        assert!(with_workspace.effective(UserRole::Maytungkulin).is_empty());
        let no_workspace = AccessOverrides { granted: CONSTRUCTION_PROGRESS.to_vec(), revoked: vec![AccessConstruction] };
        assert!(no_workspace.effective(UserRole::OfficeAdmin).iter().all(|p| !p.is_construction_progress()));
        assert!(!CONSTRUCTION_PROGRESS.contains(&ManageSchedule), "the agenda permission stays separate");
        assert_eq!(GROUPS.iter().filter(|(_, g)| g.iter().any(|p| p.is_construction_progress())).count(), 1);
    }
}
