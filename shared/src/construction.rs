//! Construction progress (Phases 26–31): the contract between the server and the web app, and the
//! progress roll-up.
//!
//! - **Phases stay the work packages.** Their weights (whole percents, 100 in total) are the package
//!   weights; activities under a phase share that phase by their own weights, normalised within it.
//! - **Fixed decimal only.** Quantities are `Qty` (4 decimals); percentages are ten-thousandths of a
//!   percent (`*_e4`, 100% = 1 000 000). Rounding happens once, for display.
//! - **Physical, verified and accepted progress are kept apart** (D2). The project's shown percentage is
//!   the verified one, still held at 99% until sign-off (`labels::displayed_progress`).
//! - Every existing phase has one milestone activity kept in step with it (`ActivitySource::Phase`), so a
//!   project on `ProgressMode::Phases` shows exactly what the legacy formula showed.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::money::Qty;

/// One whole (a share or a fraction) in ten-thousandths.
pub const E4: i64 = 10_000;
/// 100% in ten-thousandths of a percent.
pub const FULL_E4: i64 = 100 * E4;
/// The planned quantity of a milestone: one, done or not done.
pub const MILESTONE_QTY: Qty = Qty(E4);
/// The planned quantity of a manual activity: 100 (percent), entered with a justification.
pub const MANUAL_QTY: Qty = Qty(100 * E4);
pub const MAX_NAME: usize = 120;
pub const MAX_CODE: usize = 20;
pub const MAX_UNIT: usize = 20;

/// What kind of construction a project is (D1). The workspace is still decided by the stream;
/// repairs stay in Maintenance.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum ProjectCategory {
    #[default]
    Construction,
    Renovation,
    Remediation,
}

impl ProjectCategory {
    pub const ALL: [ProjectCategory; 3] = [ProjectCategory::Construction, ProjectCategory::Renovation, ProjectCategory::Remediation];

    pub fn label(self) -> &'static str {
        match self {
            ProjectCategory::Construction => "Construction",
            ProjectCategory::Renovation => "Renovation",
            ProjectCategory::Remediation => "Remediation",
        }
    }
}

/// How a project's percentage is calculated. A project changes mode explicitly (B3); until then
/// every project counts finished phases, as it always did.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum ProgressMode {
    #[default]
    Phases,
    Activities,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ActivityMethod {
    /// Measured: verified quantity over the approved quantity.
    Quantity,
    /// Done or not done (planned quantity is `MILESTONE_QTY`).
    Milestone,
    /// A percentage entered by an authorised person with a justification (planned quantity is `MANUAL_QTY`).
    Manual,
}

impl ActivityMethod {
    pub fn label(self) -> &'static str {
        match self {
            ActivityMethod::Quantity => "Measured quantity",
            ActivityMethod::Milestone => "Milestone",
            ActivityMethod::Manual => "Manual percentage",
        }
    }
}

/// `Phase`: the milestone kept in step with a project phase. `Plan`: added to the plan by a person.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ActivitySource {
    Phase,
    Plan,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AccomplishmentState {
    Recorded,
    Verified,
    Accepted,
    Rejected,
}

/// A person's role on one project (D7). Ordered: each role can do what the ones before it can.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProjectRole {
    Viewer,
    Encoder,
    Supervisor,
    Manager,
}

impl ProjectRole {
    pub const ALL: [ProjectRole; 4] = [ProjectRole::Viewer, ProjectRole::Encoder, ProjectRole::Supervisor, ProjectRole::Manager];

    pub fn label(self) -> &'static str {
        match self {
            ProjectRole::Viewer => "Viewer",
            ProjectRole::Encoder => "Encoder",
            ProjectRole::Supervisor => "Supervisor",
            ProjectRole::Manager => "Project manager",
        }
    }
}

// ------------------------------------------------------------------ roll-up

/// One activity's cumulative quantities, by how far they got: `physical` counts everything not
/// rejected, `verified` what was verified or accepted, `accepted` what was accepted. Reversals are
/// already included (they are negative entries).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RollupActivity {
    pub method: ActivityMethod,
    pub weight_e4: i64,
    pub planned: Qty,
    pub physical: Qty,
    pub verified: Qty,
    pub accepted: Qty,
}

/// One phase (work package). With no activities, the phase counts as done or not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollupPhase {
    pub weight_percentage: u8,
    pub completed: bool,
    pub activities: Vec<RollupActivity>,
}

/// Project progress in ten-thousandths of a percent.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Rollup {
    pub physical_e4: i64,
    pub verified_e4: i64,
    pub accepted_e4: i64,
}

impl Rollup {
    /// The whole percentage shown for verified progress, rounded down (a project never shows a
    /// percentage it hasn't reached). `labels::displayed_progress` then applies the 99% hold.
    pub fn shown(&self) -> u8 {
        (self.verified_e4.clamp(0, FULL_E4) / E4) as u8
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollupError {
    /// The phase weights don't add up to 100.
    PhaseWeights(u32),
    /// An activity weight must be more than 0 and at most 100.
    ActivityWeight,
    /// A planned quantity must be more than 0.
    NothingPlanned,
    /// A cumulative quantity fell below 0 (a reversal bigger than what was done).
    Negative,
    /// More was done than planned; an overrun needs an approved change first.
    Overrun,
    /// A milestone is either done or not.
    PartialMilestone,
    /// Verified can't exceed physical, nor accepted exceed verified.
    OutOfOrder,
}

impl std::fmt::Display for RollupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RollupError::PhaseWeights(t) => write!(f, "The phase shares add up to {t}%. They must add up to exactly 100%."),
            RollupError::ActivityWeight => f.write_str("Every activity needs a weight above 0."),
            RollupError::NothingPlanned => f.write_str("A measured activity needs a planned quantity above 0."),
            RollupError::Negative => f.write_str("A correction can't take an activity below zero."),
            RollupError::Overrun => f.write_str("This is more than the planned quantity. Record a change to the plan first."),
            RollupError::PartialMilestone => f.write_str("A milestone is either done or not done."),
            RollupError::OutOfOrder => f.write_str("Verified work can't exceed recorded work, nor accepted work exceed verified work."),
        }
    }
}

impl std::error::Error for RollupError {}

/// Weighted physical, verified and accepted progress (DOMAIN_AND_DATA: `100 * Σ wᵢ·fᵢ`).
///
/// Each phase contributes its weight times the weighted mean of its activities' fractions. Terms are
/// summed in 10⁻⁸ percent (each rounded down) and the total rounded once to 10⁻⁴, so exact results (56%)
/// stay exact; `Rollup::shown` rounds down and the 99% hold covers anything that rounds up to 100.
pub fn rollup(phases: &[RollupPhase]) -> Result<Rollup, RollupError> {
    let total: u32 = phases.iter().map(|p| p.weight_percentage as u32).sum();
    if phases.is_empty() || total != 100 {
        return Err(RollupError::PhaseWeights(total));
    }
    let (mut physical, mut verified, mut accepted) = (0i128, 0i128, 0i128);
    for p in phases {
        let w = p.weight_percentage as i128 * 100_000_000; // the phase's share in 10⁻⁸ percent
        if p.activities.is_empty() {
            if p.completed {
                physical += w;
                verified += w;
            }
            continue;
        }
        let mut shares = 0i128;
        for a in &p.activities {
            check_activity(a)?;
            shares += a.weight_e4 as i128;
        }
        for a in &p.activities {
            let part = |q: Qty| w * a.weight_e4 as i128 * q.0 as i128 / (shares * a.planned.0 as i128);
            physical += part(a.physical);
            verified += part(a.verified);
            accepted += part(a.accepted);
        }
    }
    let e4 = |v: i128| ((v + 5_000) / 10_000) as i64;
    Ok(Rollup { physical_e4: e4(physical), verified_e4: e4(verified), accepted_e4: e4(accepted) })
}

fn check_activity(a: &RollupActivity) -> Result<(), RollupError> {
    if a.weight_e4 <= 0 || a.weight_e4 > FULL_E4 {
        return Err(RollupError::ActivityWeight);
    }
    if a.planned.0 <= 0 {
        return Err(RollupError::NothingPlanned);
    }
    for q in [a.physical, a.verified, a.accepted] {
        if q.0 < 0 {
            return Err(RollupError::Negative);
        }
        if q.0 > a.planned.0 {
            return Err(RollupError::Overrun);
        }
        if a.method == ActivityMethod::Milestone && q.0 != 0 && q.0 != a.planned.0 {
            return Err(RollupError::PartialMilestone);
        }
    }
    if a.verified.0 > a.physical.0 || a.accepted.0 > a.verified.0 {
        return Err(RollupError::OutOfOrder);
    }
    Ok(())
}

// ------------------------------------------------------------------ contract

/// One activity of the plan, with its cumulative quantities. No prices: costs live in Financial (D3).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Activity {
    pub id: Uuid,
    pub work_item_id: Uuid,
    pub phase_id: Uuid,
    pub code: String,
    pub name: String,
    pub unit: String,
    pub method: ActivityMethod,
    pub source: ActivitySource,
    pub planned: Qty,
    /// Its share of the phase, relative to the other activities of the same phase.
    pub weight_e4: i64,
    pub order_index: i32,
    pub version: i32,
    pub archived: bool,
    pub physical: Qty,
    pub verified: Qty,
    pub accepted: Qty,
}

/// One phase with its activities.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PhaseActivities {
    pub phase_id: Uuid,
    pub phase_name: String,
    pub weight_percentage: u8,
    pub completed: bool,
    pub activities: Vec<Activity>,
}

/// `GET /api/construction/projects/{id}/activities`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectPlan {
    pub work_item_id: Uuid,
    /// The project's version, for changes that need it.
    pub version: i32,
    pub mode: ProgressMode,
    pub progress: Rollup,
    pub phases: Vec<PhaseActivities>,
}

/// `POST /api/construction/projects/{id}/activities` (no version) and `PUT /api/construction/activities/{id}`
/// (the activity's version, required). A phase milestone only takes a new weight.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveActivityRequest {
    pub phase_id: Uuid,
    pub code: String,
    pub name: String,
    pub unit: String,
    pub method: ActivityMethod,
    pub planned: Qty,
    pub weight_e4: i64,
    #[serde(default)]
    pub version: Option<i32>,
}

/// Which column (0-based) holds each field of a plan import. Method and duration are optional: without a
/// method column every row is measured (Quantity).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct PlanMapping {
    pub phase: usize,
    pub code: usize,
    pub name: usize,
    pub unit: usize,
    pub planned: usize,
    pub weight: usize,
    #[serde(default)]
    pub method: Option<usize>,
    #[serde(default)]
    pub duration: Option<usize>,
}

/// The fields a plan import maps, with the header names it recognises on its own (lower case).
pub const PLAN_FIELDS: [(&str, &[&str]); 8] = [
    ("Phase", &["phase"]),
    ("Code", &["code"]),
    ("Name", &["name", "activity"]),
    ("Unit", &["unit"]),
    ("Planned quantity", &["planned", "planned quantity", "quantity", "qty"]),
    ("Weight (%)", &["weight", "weight (%)", "weight %"]),
    ("Method", &["method"]),
    ("Duration (working days)", &["duration", "duration (working days)", "days"]),
];

/// `POST /api/construction/projects/{id}/import`: a CSV plan. `commit: false` checks every row as a save
/// would and saves nothing (the preview); `commit: true` saves every row or, if any row has a problem, none.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportPlanRequest {
    pub csv: String,
    pub mapping: PlanMapping,
    pub commit: bool,
}

/// One data row of an import as the server read it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportRow {
    /// The row's number in the file (the header is row 1).
    pub row: usize,
    pub code: String,
    pub name: String,
    pub phase: String,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportPlanReply {
    pub rows: Vec<ImportRow>,
    /// Activities saved (0 for a preview or when any row has a problem).
    pub added: usize,
    pub committed: bool,
}

/// `POST /api/construction/activities/{id}/archive`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchiveActivityRequest {
    pub version: i32,
    pub reason: String,
}

/// Checks an activity form; returns the planned quantity to store (fixed for milestones and manual ones).
pub fn check_activity_form(req: &SaveActivityRequest) -> Result<Qty, String> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(format!("Give the activity a name (up to {MAX_NAME} characters)."));
    }
    let code = req.code.trim();
    if code.is_empty() || code.chars().count() > MAX_CODE || !code.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
        return Err(format!("The code needs 1 to {MAX_CODE} letters, digits, dots, dashes or underscores."));
    }
    if req.unit.trim().chars().count() > MAX_UNIT {
        return Err(format!("Keep the unit to {MAX_UNIT} characters."));
    }
    if req.weight_e4 <= 0 || req.weight_e4 > FULL_E4 {
        return Err("The weight must be more than 0 and at most 100.".into());
    }
    match req.method {
        ActivityMethod::Quantity if !req.planned.is_positive() => Err("A measured activity needs a planned quantity above 0.".into()),
        ActivityMethod::Quantity if req.unit.trim().is_empty() => Err("A measured activity needs a unit (m², m³, pcs…).".into()),
        ActivityMethod::Quantity => Ok(req.planned),
        ActivityMethod::Milestone => Ok(MILESTONE_QTY),
        ActivityMethod::Manual => Ok(MANUAL_QTY),
    }
}

/// A person on a project's team (D7).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectMember {
    pub user_id: Uuid,
    pub name: String,
    pub role: ProjectRole,
    pub added_at: DateTime<Utc>,
}

/// `POST /api/construction/projects/{id}/members`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AddMemberRequest {
    pub user_id: Uuid,
    pub role: ProjectRole,
}

/// `PUT /api/construction/projects/{id}/members/{user_id}`: `previous` must still be the role, so two
/// people changing the same member don't overwrite each other unnoticed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChangeMemberRequest {
    pub previous: ProjectRole,
    pub role: ProjectRole,
}

/// One entry of a project's Construction audit trail (append-only).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditEvent {
    pub seq: i64,
    pub at: DateTime<Utc>,
    pub actor_name: Option<String>,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub action: String,
    pub summary: String,
    pub reason: String,
}

/// A reusable plan (versioned: saving a template makes a new version; old projects keep theirs).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Template {
    pub id: Uuid,
    pub slug: String,
    pub version: i32,
    pub name: String,
    pub category: ProjectCategory,
    pub active: bool,
    pub items: Vec<TemplateItem>,
}

/// One activity of a template, under its phase.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TemplateItem {
    pub phase_name: String,
    pub phase_weight: u8,
    pub code: String,
    pub name: String,
    pub unit: String,
    pub method: ActivityMethod,
    pub planned: Qty,
    pub weight_e4: i64,
}

/// `POST /api/construction/templates`: a new template, or the next version of `slug`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveTemplateRequest {
    pub slug: String,
    pub name: String,
    pub category: ProjectCategory,
    pub items: Vec<TemplateItem>,
}

/// Checks a template: a key, a name, and phases whose shares add up to 100 (each phase with one share).
pub fn check_template(req: &SaveTemplateRequest) -> Result<(), String> {
    let slug = req.slug.trim();
    if slug.is_empty() || slug.len() > 40 || !slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err("The template key needs 1 to 40 lowercase letters, digits or dashes.".into());
    }
    if req.name.trim().is_empty() || req.name.trim().chars().count() > MAX_NAME {
        return Err(format!("Give the template a name (up to {MAX_NAME} characters)."));
    }
    if req.items.is_empty() || req.items.len() > 300 {
        return Err("A template needs 1 to 300 activities.".into());
    }
    let mut phases: Vec<(&str, u8)> = Vec::new();
    let mut codes = std::collections::HashSet::new();
    for i in &req.items {
        let name = i.phase_name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err("Every activity needs a phase name (up to 80 characters).".into());
        }
        match phases.iter().find(|(n, _)| *n == name) {
            Some((_, w)) if *w != i.phase_weight => return Err(format!("\u{201c}{name}\u{201d} has two different shares.")),
            Some(_) => {}
            None => phases.push((name, i.phase_weight)),
        }
        let form = SaveActivityRequest {
            phase_id: Uuid::nil(),
            code: i.code.clone(),
            name: i.name.clone(),
            unit: i.unit.clone(),
            method: i.method,
            planned: i.planned,
            weight_e4: i.weight_e4,
            version: None,
        };
        check_activity_form(&form)?;
        if !codes.insert(i.code.trim().to_ascii_uppercase()) {
            return Err(format!("The code {} is used twice.", i.code.trim()));
        }
    }
    if phases.iter().any(|(_, w)| !(1..=100).contains(w)) {
        return Err("Every phase needs a share between 1% and 100%.".into());
    }
    let total: u32 = phases.iter().map(|(_, w)| *w as u32).sum();
    if total != 100 {
        return Err(format!("The phase shares add up to {total}%. They must add up to exactly 100%."));
    }
    Ok(())
}

/// A template's phases (name, share) in the order they first appear.
pub fn template_phases(items: &[TemplateItem]) -> Vec<(String, u8)> {
    let mut phases: Vec<(String, u8)> = Vec::new();
    for i in items {
        if !phases.iter().any(|(n, _)| n == i.phase_name.trim()) {
            phases.push((i.phase_name.trim().to_string(), i.phase_weight));
        }
    }
    phases
}

// ------------------------------------------------------------------ portfolio (Phase 27 / B2)

/// One row of the Projects page (`GET /api/construction/portfolio`). No prices (D3); no planned or
/// forecast figure until a baseline exists (B5).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PortfolioRow {
    pub id: Uuid,
    pub area_id: Uuid,
    pub title: String,
    pub category: ProjectCategory,
    pub status: crate::WorkStatus,
    /// The percentage every page shows (held at 99% until sign-off).
    pub progress: u8,
    pub mode: ProgressMode,
    pub physical_e4: i32,
    pub verified_e4: i32,
    pub accepted_e4: i32,
    pub phases_total: u32,
    pub phases_done: u32,
    /// The first unfinished phase.
    pub current_phase: Option<String>,
    pub deadline: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// This person's role on the project's team (None: no team, or they manage every project).
    pub role: Option<ProjectRole>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum PortfolioSort {
    #[default]
    Updated,
    Name,
    Progress,
    Deadline,
}

impl PortfolioSort {
    pub const ALL: [PortfolioSort; 4] = [PortfolioSort::Updated, PortfolioSort::Name, PortfolioSort::Progress, PortfolioSort::Deadline];
    pub fn label(self) -> &'static str {
        match self {
            PortfolioSort::Updated => "Recently changed",
            PortfolioSort::Name => "Name",
            PortfolioSort::Progress => "Progress",
            PortfolioSort::Deadline => "Target date",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum PortfolioShow {
    #[default]
    Active,
    Finished,
    All,
}

impl PortfolioShow {
    pub const ALL: [PortfolioShow; 3] = [PortfolioShow::Active, PortfolioShow::Finished, PortfolioShow::All];
    pub fn label(self) -> &'static str {
        match self {
            PortfolioShow::Active => "Active",
            PortfolioShow::Finished => "Finished",
            PortfolioShow::All => "All",
        }
    }
    pub fn keeps(self, status: crate::WorkStatus) -> bool {
        match self {
            PortfolioShow::Active => status.is_active(),
            PortfolioShow::Finished => !status.is_active(),
            PortfolioShow::All => true,
        }
    }
}

/// A saved view of the Projects page: its tab, search, sort and filters.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SavedView {
    pub name: String,
    #[serde(default)]
    pub category: Option<ProjectCategory>,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub sort: PortfolioSort,
    #[serde(default)]
    pub show: PortfolioShow,
    #[serde(default)]
    pub favorites_only: bool,
}

/// One account's favourites and saved views (`PUT /api/construction/portfolio/prefs`, replaced whole).
/// `version` is 0 until the first save.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct PortfolioPrefs {
    pub favorites: Vec<Uuid>,
    pub views: Vec<SavedView>,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Portfolio {
    pub rows: Vec<PortfolioRow>,
    pub prefs: PortfolioPrefs,
}

pub const MAX_FAVORITES: usize = 500;
pub const MAX_VIEWS: usize = 20;

/// Tidies and checks preferences: favourites once each (at most 500), up to 20 views with distinct
/// names of 1 to 60 characters and searches of at most 120.
pub fn check_prefs(mut p: PortfolioPrefs) -> Result<PortfolioPrefs, String> {
    let mut seen = std::collections::HashSet::new();
    p.favorites.retain(|id| seen.insert(*id));
    if p.favorites.len() > MAX_FAVORITES {
        return Err(format!("Up to {MAX_FAVORITES} favourites."));
    }
    if p.views.len() > MAX_VIEWS {
        return Err(format!("Up to {MAX_VIEWS} saved views. Remove one first."));
    }
    let mut names = std::collections::HashSet::new();
    for v in &mut p.views {
        v.name = v.name.trim().to_string();
        v.query = v.query.trim().to_string();
        if v.name.is_empty() || v.name.chars().count() > 60 {
            return Err("Give each view a name of up to 60 characters.".into());
        }
        if v.query.chars().count() > 120 {
            return Err("A saved search can be up to 120 characters.".into());
        }
        if !names.insert(v.name.to_lowercase()) {
            return Err(format!("There is already a view called \u{201c}{}\u{201d}.", v.name));
        }
    }
    Ok(p)
}

// ------------------------------------------------------------------ daily reporting (Phase 28 / B3)

/// D5: a person may change their own entry for this long after recording it (server clock).
pub const CORRECTION_WINDOW_SECS: i64 = 900;
pub const MAX_TEXT: usize = 2000;

/// What a work day was. A day with no report is unknown, never zero.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum DayKind {
    #[default]
    Work,
    NoWork,
    Curing,
    Blocked,
    NonWorking,
}

impl DayKind {
    pub const ALL: [DayKind; 5] = [DayKind::Work, DayKind::NoWork, DayKind::Curing, DayKind::Blocked, DayKind::NonWorking];
    pub fn label(self) -> &'static str {
        match self {
            DayKind::Work => "Work done",
            DayKind::NoWork => "No work",
            DayKind::Curing => "Curing / waiting",
            DayKind::Blocked => "Blocked",
            DayKind::NonWorking => "Non-working day",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum ReportState {
    #[default]
    Draft,
    Submitted,
    Verified,
    Returned,
}

impl ReportState {
    pub fn label(self) -> &'static str {
        match self {
            ReportState::Draft => "Draft",
            ReportState::Submitted => "Waiting for verification",
            ReportState::Verified => "Verified",
            ReportState::Returned => "Returned for changes",
        }
    }
    /// Entries and the report's own fields can change only while it is with its encoders.
    pub fn open(self) -> bool {
        matches!(self, ReportState::Draft | ReportState::Returned)
    }
}

/// One recorded quantity (or a reversal of one).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: Uuid,
    pub activity_id: Uuid,
    pub activity_code: String,
    pub activity_name: String,
    pub unit: String,
    pub qty: Qty,
    pub state: AccomplishmentState,
    pub reverses_id: Option<Uuid>,
    pub reason: String,
    pub note: String,
    pub workers: i32,
    pub hours_e4: i64,
    pub recorded_by: Uuid,
    pub recorded_by_name: String,
    pub recorded_at: DateTime<Utc>,
    pub verified_by_name: Option<String>,
    pub version: i32,
    /// Until when its recorder may still change it (D5); None once that has passed or it left Recorded.
    pub editable_until: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReportPhoto {
    pub id: Uuid,
    pub url: String,
    pub caption: String,
}

/// `GET /api/construction/projects/{id}/daily/{date}`: the day's report (`id: None` before anything was saved).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailyReport {
    pub id: Option<Uuid>,
    pub work_item_id: Uuid,
    pub title: String,
    pub mode: ProgressMode,
    pub work_date: NaiveDate,
    pub state: ReportState,
    pub day_kind: DayKind,
    pub workers: i32,
    pub hours_e4: i64,
    pub blockers: String,
    pub inspection_concern: String,
    pub materials_concern: String,
    pub notes: String,
    pub return_reason: String,
    pub submitted_by: Option<Uuid>,
    pub submitted_by_name: Option<String>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub verified_by_name: Option<String>,
    pub verified_at: Option<DateTime<Utc>>,
    pub version: i32,
    pub entries: Vec<Entry>,
    pub photos: Vec<ReportPhoto>,
    pub due_at: Option<DateTime<Utc>>,
    pub late: bool,
    /// The caller's reach on this project.
    pub role: Option<ProjectRole>,
}

/// `PUT /api/construction/projects/{id}/daily/{date}`: the report's own fields (a draft, kept on the server).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SaveReportRequest {
    pub day_kind: DayKind,
    pub workers: i32,
    pub hours_e4: i64,
    pub blockers: String,
    pub inspection_concern: String,
    pub materials_concern: String,
    pub notes: String,
    /// The version read (None: the first save of the day).
    pub version: Option<i32>,
}

pub fn check_report_form(r: &SaveReportRequest) -> Result<(), String> {
    if !(0..=10_000).contains(&r.workers) {
        return Err("Workers must be between 0 and 10 000.".into());
    }
    if !(0..=240_000 * E4).contains(&r.hours_e4) {
        return Err("Hours must be between 0 and 240 000.".into());
    }
    for t in [&r.blockers, &r.inspection_concern, &r.materials_concern, &r.notes] {
        if t.chars().count() > MAX_TEXT {
            return Err(format!("Each note can be up to {MAX_TEXT} characters."));
        }
    }
    Ok(())
}

/// What submitting needs on top of the form: a blocked day says what blocks it.
pub fn check_submit(day_kind: DayKind, blockers: &str) -> Result<(), String> {
    if day_kind == DayKind::Blocked && blockers.trim().is_empty() {
        return Err("Say what is blocking the work before sending a blocked day.".into());
    }
    Ok(())
}

/// `POST /api/construction/projects/{id}/daily/{date}/entries`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecordEntryRequest {
    pub activity_id: Uuid,
    pub qty: Qty,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub workers: i32,
    #[serde(default)]
    pub hours_e4: i64,
    /// Made once by the device; a repeat of the same entry is not counted twice.
    pub client_event_id: Uuid,
}

/// `PUT /api/construction/entries/{id}` (its recorder, within the correction window).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EditEntryRequest {
    pub qty: Qty,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub workers: i32,
    #[serde(default)]
    pub hours_e4: i64,
    pub version: i32,
}

/// `POST /api/construction/entries/{id}/reverse`: a correction after the window, verified like any entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReverseEntryRequest {
    pub reason: String,
    pub client_event_id: Uuid,
}

pub fn check_entry(qty: Qty, note: &str, workers: i32, hours_e4: i64) -> Result<(), String> {
    if qty.0 <= 0 {
        return Err("Record a quantity above zero. To take some back, reverse the entry.".into());
    }
    if note.chars().count() > MAX_TEXT || !(0..=10_000).contains(&workers) || !(0..=240_000 * E4).contains(&hours_e4) {
        return Err("Check the note, workers and hours.".into());
    }
    Ok(())
}

/// D5: only the recorder, only while it is still just recorded, only within the window (server clock,
/// measured from the original time, which never moves).
pub fn may_edit_entry(recorder: Uuid, actor: Uuid, state: AccomplishmentState, recorded_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    recorder == actor && state == AccomplishmentState::Recorded && (now - recorded_at).num_seconds() < CORRECTION_WINDOW_SECS
}

/// Submit, verify or return a report.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ReportActionRequest {
    pub version: i32,
    #[serde(default)]
    pub reason: String,
}

/// `POST /api/construction/projects/{id}/daily/{date}/photos`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AddReportPhotoRequest {
    pub data_url: String,
    #[serde(default)]
    pub caption: String,
}

/// One line of the Daily Updates queue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QueueItem {
    pub work_item_id: Uuid,
    pub title: String,
    pub work_date: NaiveDate,
    pub state: Option<ReportState>,
    pub due_at: Option<DateTime<Utc>>,
    pub late: bool,
    pub role: Option<ProjectRole>,
    /// The person who sent it (so a verifier can see it is their own).
    pub submitted_by: Option<Uuid>,
}

/// `GET /api/construction/daily`: reports to write (with late ones from earlier days) and reports to verify.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct DailyQueue {
    pub today: Option<NaiveDate>,
    pub to_write: Vec<QueueItem>,
    pub to_verify: Vec<QueueItem>,
}

/// `POST /api/construction/projects/{id}/mode`: an explicit switch of how the percentage is counted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModeChangeRequest {
    pub mode: ProgressMode,
    pub version: i32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModeChange {
    pub mode: ProgressMode,
    pub before: u8,
    pub after: u8,
    pub version: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
pub enum Period {
    #[default]
    Daily,
    Weekly,
    Monthly,
}

impl Period {
    pub const ALL: [Period; 3] = [Period::Daily, Period::Weekly, Period::Monthly];
    pub fn label(self) -> &'static str {
        match self {
            Period::Daily => "Daily",
            Period::Weekly => "Weekly",
            Period::Monthly => "Monthly",
        }
    }
    /// The period containing `day`: the day itself, its Monday-to-Sunday week, or its calendar month.
    pub fn range(self, day: NaiveDate) -> (NaiveDate, NaiveDate) {
        use chrono::Datelike;
        match self {
            Period::Daily => (day, day),
            Period::Weekly => {
                let start = day - chrono::Duration::days(day.weekday().num_days_from_monday() as i64);
                (start, start + chrono::Duration::days(6))
            }
            Period::Monthly => {
                let start = day.with_day(1).unwrap_or(day);
                let next = if start.month() == 12 { NaiveDate::from_ymd_opt(start.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(start.year(), start.month() + 1, 1) };
                (start, next.map(|n| n - chrono::Duration::days(1)).unwrap_or(start))
            }
        }
    }
}

/// `POST /api/construction/projects/{id}/publications`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PublishRequest {
    pub period: Period,
    /// Any day in the period.
    pub day: NaiveDate,
}

/// What a publication froze: verified figures only, no prices and no worker names (server-redacted).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Snapshot {
    pub title: String,
    pub category: ProjectCategory,
    pub zone: String,
    pub mode: ProgressMode,
    /// The percentage shown (verified, held at 99% until sign-off).
    pub progress: u8,
    pub verified_e4: i64,
    pub accepted_e4: i64,
    pub phases: Vec<SnapshotPhase>,
    pub days: Vec<SnapshotDay>,
    /// Verified quantities in the period, per activity.
    pub done: Vec<SnapshotQty>,
    /// The last three activities verified complete.
    pub completed: Vec<SnapshotQty>,
    /// Activities under way (some verified work, not yet complete).
    pub ongoing: Vec<SnapshotQty>,
    pub missing_days: Vec<NaiveDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotPhase {
    pub name: String,
    pub weight_percentage: u8,
    pub completed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotDay {
    pub work_date: NaiveDate,
    pub day_kind: DayKind,
    pub state: ReportState,
    pub workers: i32,
    pub hours_e4: i64,
    pub blockers: String,
    pub late: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotQty {
    pub code: String,
    pub name: String,
    pub unit: String,
    pub qty: Qty,
    pub planned: Qty,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Publication {
    pub id: Uuid,
    pub work_item_id: Uuid,
    pub period: Period,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub revision: i32,
    pub supersedes: Option<Uuid>,
    pub calc_version: i32,
    pub baseline_version: Option<i32>,
    pub automatic: bool,
    pub published_by_name: Option<String>,
    pub published_at: DateTime<Utc>,
    pub snapshot: Snapshot,
}

/// The roll-up's version, frozen into every publication (raise it whenever the formula changes).
pub const CALC_VERSION: i32 = 1;

#[cfg(test)]
mod reporting_tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    #[test]
    fn the_correction_window_is_the_recorders_and_never_restarts() {
        let (me, other) = (Uuid::new_v4(), Uuid::new_v4());
        let at = Utc.with_ymd_and_hms(2026, 12, 10, 8, 0, 0).unwrap();
        assert!(may_edit_entry(me, me, AccomplishmentState::Recorded, at, at + Duration::seconds(899)));
        assert!(!may_edit_entry(me, me, AccomplishmentState::Recorded, at, at + Duration::seconds(900)));
        assert!(!may_edit_entry(me, other, AccomplishmentState::Recorded, at, at));
        assert!(!may_edit_entry(me, me, AccomplishmentState::Verified, at, at));
    }

    #[test]
    fn periods_are_the_day_its_monday_week_or_its_month() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(); // a Thursday
        assert_eq!(Period::Daily.range(d), (d, d));
        assert_eq!(Period::Weekly.range(d), (NaiveDate::from_ymd_opt(2026, 12, 7).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 13).unwrap()));
        assert_eq!(Period::Monthly.range(d), (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 31).unwrap()));
        let feb = NaiveDate::from_ymd_opt(2028, 2, 14).unwrap();
        assert_eq!(Period::Monthly.range(feb).1, NaiveDate::from_ymd_opt(2028, 2, 29).unwrap());
    }

    #[test]
    fn reports_and_entries_are_checked() {
        assert!(check_submit(DayKind::Blocked, "  ").is_err());
        assert!(check_submit(DayKind::Blocked, "Rain").is_ok());
        assert!(check_report_form(&SaveReportRequest { workers: -1, ..Default::default() }).is_err());
        assert!(check_entry(Qty(0), "", 0, 0).is_err(), "zero is not a quantity");
        assert!(check_entry(Qty(-5), "", 0, 0).is_err(), "negative only through a reversal");
        assert!(check_entry(Qty(5), "", 3, 8 * E4).is_ok());
        assert!(ReportState::Returned.open() && !ReportState::Submitted.open());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portfolio_prefs_are_tidied_and_bounded() {
        let id = Uuid::new_v4();
        let view = |name: &str| SavedView { name: name.into(), ..Default::default() };
        let p = check_prefs(PortfolioPrefs { favorites: vec![id, id], views: vec![view("  Mine ")], version: 0 }).unwrap();
        assert_eq!(p.favorites, vec![id]);
        assert_eq!(p.views[0].name, "Mine");
        assert!(check_prefs(PortfolioPrefs { views: vec![view("A"), view("a")], ..Default::default() }).is_err(), "names are unique, ignoring case");
        assert!(check_prefs(PortfolioPrefs { views: vec![view(" ")], ..Default::default() }).is_err());
        assert!(check_prefs(PortfolioPrefs { views: (0..21).map(|i| view(&i.to_string())).collect(), ..Default::default() }).is_err());
        assert!(PortfolioShow::Active.keeps(crate::WorkStatus::PendingSignOff) && !PortfolioShow::Active.keeps(crate::WorkStatus::Cancelled));
    }

    fn weighted(weight_pct: i64, planned: i64, done: i64) -> RollupActivity {
        let q = Qty(done);
        RollupActivity { method: ActivityMethod::Quantity, weight_e4: weight_pct * E4, planned: Qty(planned), physical: q, verified: q, accepted: Qty(0) }
    }

    fn one(activities: Vec<RollupActivity>) -> Vec<RollupPhase> {
        vec![RollupPhase { weight_percentage: 100, completed: false, activities }]
    }

    #[test]
    fn the_56_percent_example() {
        // Weights 10/25/35/20/10 %, fractions 100/100/60/0/0 % (DOMAIN_AND_DATA) as one package…
        let r = rollup(&one(vec![
            weighted(10, 50_000, 50_000),
            weighted(25, 120_000, 120_000),
            weighted(35, 1_000_000, 600_000),
            weighted(20, 30_000, 0),
            weighted(10, 10_000, 0),
        ]))
        .unwrap();
        assert_eq!(r.verified_e4, 56 * E4);
        assert_eq!(r.physical_e4, 56 * E4);
        assert_eq!(r.accepted_e4, 0);
        assert_eq!(r.shown(), 56);
        // …and as five packages of one activity each.
        let five: Vec<RollupPhase> = [(10, 1, 1), (25, 4, 4), (35, 10, 6), (20, 3, 0), (10, 7, 0)]
            .into_iter()
            .map(|(w, p, d)| RollupPhase { weight_percentage: w, completed: false, activities: vec![weighted(1, p * E4, d * E4)] })
            .collect();
        assert_eq!(rollup(&five).unwrap().verified_e4, 56 * E4);
    }

    #[test]
    fn shares_within_a_phase_are_normalised_and_leaf_weights_sum_to_one() {
        // A 60% package with activities weighted 1:3 (effectively 15% and 45%), a 40% package of one activity.
        let phases = vec![
            RollupPhase { weight_percentage: 60, completed: false, activities: vec![weighted(1, E4, E4), weighted(3, 2 * E4, E4)] },
            RollupPhase { weight_percentage: 40, completed: false, activities: vec![weighted(7, 4 * E4, E4)] },
        ];
        // 15·1 + 45·½ + 40·¼ = 47.5
        assert_eq!(rollup(&phases).unwrap().verified_e4, 475_000);
        let all_done = vec![
            RollupPhase { weight_percentage: 60, completed: false, activities: vec![weighted(1, E4, E4), weighted(3, 2 * E4, 2 * E4)] },
            RollupPhase { weight_percentage: 40, completed: false, activities: vec![weighted(7, 4 * E4, 4 * E4)] },
        ];
        assert_eq!(rollup(&all_done).unwrap().verified_e4, FULL_E4, "effective leaf weights add up to exactly 100%");
    }

    #[test]
    fn thirds_never_show_a_false_100_nor_lose_an_exact_whole() {
        // All but one ten-thousandth of a unit done: never shown as 100 before sign-off.
        let almost = rollup(&one(vec![weighted(1, 3 * E4, 3 * E4), weighted(1, 3 * E4, 3 * E4), weighted(1, 3 * E4, 3 * E4 - 1)])).unwrap();
        assert!(almost.verified_e4 <= FULL_E4);
        assert_eq!(crate::labels::displayed_progress(almost.shown(), false), 99, "never 100 before sign-off");
        // One unit of three in each of three equal activities is 33.33…%: shown as 33.
        assert_eq!(rollup(&one(vec![weighted(1, 3 * E4, E4); 3])).unwrap().shown(), 33);
        // Three equal thirds, all done: exactly 100, not 99.9999.
        assert_eq!(rollup(&one(vec![weighted(1, 3 * E4, 3 * E4); 3])).unwrap().verified_e4, FULL_E4);
        // Seven equal sevenths, three done: 42.857…% shows 42.
        assert_eq!(rollup(&one([vec![weighted(1, E4, E4); 3], vec![weighted(1, E4, 0); 4]].concat())).unwrap().shown(), 42);
    }

    #[test]
    fn invalid_input_is_refused() {
        let single = |a: RollupActivity| rollup(&one(vec![a]));
        assert_eq!(single(weighted(1, 0, 0)), Err(RollupError::NothingPlanned), "zero denominator");
        assert_eq!(single(weighted(0, E4, 0)), Err(RollupError::ActivityWeight));
        assert_eq!(single(weighted(1, E4, -1)), Err(RollupError::Negative), "a reversal below zero");
        assert_eq!(single(weighted(1, E4, E4 + 1)), Err(RollupError::Overrun), "an unapproved overrun");
        assert_eq!(single(RollupActivity { method: ActivityMethod::Milestone, ..weighted(1, E4, E4 / 2) }), Err(RollupError::PartialMilestone));
        assert_eq!(single(RollupActivity { physical: Qty(1), ..weighted(1, E4, 2) }), Err(RollupError::OutOfOrder));
        assert_eq!(rollup(&[]), Err(RollupError::PhaseWeights(0)));
        assert_eq!(rollup(&[RollupPhase { weight_percentage: 90, completed: true, activities: vec![] }]), Err(RollupError::PhaseWeights(90)));
    }

    #[test]
    fn partial_quantities_and_a_reversal() {
        // 8 of 10 verified, then a failed inspection reverses 3: cumulative 5 of 10.
        assert_eq!(rollup(&one(vec![weighted(1, 10 * E4, 8 * E4)])).unwrap().shown(), 80);
        assert_eq!(rollup(&one(vec![weighted(1, 10 * E4, 8 * E4 - 3 * E4)])).unwrap().shown(), 50);
        // 2.5 of 7.5 m³: one third.
        assert_eq!(rollup(&one(vec![weighted(1, 75_000, 25_000)])).unwrap().verified_e4, 333_333);
    }

    #[test]
    fn physical_verified_and_accepted_stay_apart() {
        let a = RollupActivity { method: ActivityMethod::Quantity, weight_e4: E4, planned: Qty(10 * E4), physical: Qty(9 * E4), verified: Qty(6 * E4), accepted: Qty(2 * E4) };
        let r = rollup(&one(vec![a])).unwrap();
        assert_eq!((r.physical_e4, r.verified_e4, r.accepted_e4), (90 * E4, 60 * E4, 20 * E4));
        assert_eq!(r.shown(), 60, "the project shows verified progress");
    }

    #[test]
    fn phase_milestones_match_the_legacy_formula() {
        use crate::labels::weighted_progress;
        use crate::models::ProjectPhase;
        // Every completion pattern of a few weight splits: the milestone roll-up equals the legacy integer sum.
        for weights in [vec![100u8], vec![40, 60], vec![10, 25, 35, 20, 10], vec![1, 1, 98], vec![33, 33, 34]] {
            for mask in 0u32..(1 << weights.len()) {
                let legacy: Vec<ProjectPhase> = weights
                    .iter()
                    .enumerate()
                    .map(|(i, w)| ProjectPhase {
                        id: Uuid::nil(),
                        work_item_id: Uuid::nil(),
                        phase_name: String::new(),
                        order_index: i as u8,
                        weight_percentage: *w,
                        is_completed: mask & (1 << i) != 0,
                        completed_at: None,
                        proof_photo_url: None,
                    })
                    .collect();
                let as_milestones: Vec<RollupPhase> = legacy
                    .iter()
                    .map(|p| {
                        let q = if p.is_completed { MILESTONE_QTY } else { Qty(0) };
                        let m = RollupActivity { method: ActivityMethod::Milestone, weight_e4: E4, planned: MILESTONE_QTY, physical: q, verified: q, accepted: Qty(0) };
                        RollupPhase { weight_percentage: p.weight_percentage, completed: p.is_completed, activities: vec![m] }
                    })
                    .collect();
                let without_activities: Vec<RollupPhase> =
                    legacy.iter().map(|p| RollupPhase { weight_percentage: p.weight_percentage, completed: p.is_completed, activities: vec![] }).collect();
                let expected = weighted_progress(&legacy);
                assert_eq!(rollup(&as_milestones).unwrap().shown(), expected, "{weights:?} {mask:b}");
                assert_eq!(rollup(&without_activities).unwrap().shown(), expected);
            }
        }
    }

    #[test]
    fn activity_and_template_forms() {
        let form = SaveActivityRequest {
            phase_id: Uuid::nil(),
            code: "C-1.2".into(),
            name: "Pour slab".into(),
            unit: "m³".into(),
            method: ActivityMethod::Quantity,
            planned: Qty(120 * E4),
            weight_e4: 5 * E4,
            version: None,
        };
        assert_eq!(check_activity_form(&form), Ok(Qty(120 * E4)));
        assert!(check_activity_form(&SaveActivityRequest { planned: Qty(0), ..form.clone() }).is_err());
        assert!(check_activity_form(&SaveActivityRequest { code: "a b".into(), ..form.clone() }).is_err());
        assert!(check_activity_form(&SaveActivityRequest { weight_e4: 0, ..form.clone() }).is_err());
        assert_eq!(check_activity_form(&SaveActivityRequest { method: ActivityMethod::Milestone, planned: Qty(0), ..form.clone() }), Ok(MILESTONE_QTY));
        let item = |phase: &str, w: u8, code: &str| TemplateItem {
            phase_name: phase.into(),
            phase_weight: w,
            code: code.into(),
            name: "Work".into(),
            unit: "m²".into(),
            method: ActivityMethod::Quantity,
            planned: Qty(E4),
            weight_e4: E4,
        };
        let t = SaveTemplateRequest {
            slug: "interior-fit-out".into(),
            name: "Interior".into(),
            category: ProjectCategory::Renovation,
            items: vec![item("Walls", 40, "W1"), item("Walls", 40, "W2"), item("Floors", 60, "F1")],
        };
        assert_eq!(check_template(&t), Ok(()));
        assert!(check_template(&SaveTemplateRequest { items: vec![item("Walls", 40, "W1"), item("Walls", 30, "W2"), item("Floors", 60, "F1")], ..t.clone() }).is_err());
        assert!(check_template(&SaveTemplateRequest { items: vec![item("Walls", 40, "W1"), item("Floors", 50, "F1")], ..t.clone() }).is_err());
        assert!(check_template(&SaveTemplateRequest { items: vec![item("Walls", 40, "W1"), item("Floors", 60, "w1")], ..t.clone() }).is_err(), "codes are unique, ignoring case");
        assert!(check_template(&SaveTemplateRequest { slug: "Bad Slug".into(), ..t }).is_err());
    }
}
