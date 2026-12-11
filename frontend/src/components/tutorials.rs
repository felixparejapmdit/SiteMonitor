//! The tutorial registry: one page tour per functional page, run by the guide engine (`guide.rs`).
//!
//! `for_route` matches every `Route` without a catch-all arm, so a new route does not compile until it gets a
//! tutorial or is listed as having none (print sheets, the not-found page). Steps point at the page's own
//! stable anchors (`data-testid`s); a step whose control isn't on screen for this person is skipped, so each
//! tour follows the person's access without listing permissions here. Tours only open pages and tabs.

use chrono::NaiveDate;
use uuid::Uuid;

use crate::components::guide::{Go, Step, Tour};
use crate::state::AppState;
use crate::Route;

/// One library line: the tour, where to start it (`None`: a record's own page, opened from its list first).
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub tour: Tour,
    pub open: Option<Route>,
    pub note: &'static str,
}

const H1: &[&str] = &["#main-content h1", "#main-content h2"];
const TABS: &[&str] = &["#main-content [role='tablist']"];

fn st(targets: &'static [&'static str], title: &'static str, body: &'static str) -> Step {
    Step { go: Go::Stay, targets, title, body }
}

fn tab(page: &'static str, name: &'static str, targets: &'static [&'static str], title: &'static str, body: &'static str) -> Step {
    Step { go: Go::Tab(page, name), targets, title, body }
}

fn nav(to: Route, targets: &'static [&'static str], title: &'static str, body: &'static str) -> Step {
    Step { go: Go::Nav(to), targets, title, body }
}

fn intro(title: &'static str, body: &'static str) -> Step {
    st(H1, title, body)
}

fn tour(id: &'static str, title: &'static str, about: &'static str, steps: Vec<Step>) -> Option<Tour> {
    Some(Tour { id, version: 1, title, about, steps })
}

fn infractions(tab: &str) -> Route {
    Route::Infractions { tab: tab.to_string() }
}

/// The tutorial for a page, or `None` for pages that have none (print sheets, the not-found page).
pub fn for_route(r: &Route) -> Option<Tour> {
    match r {
        // ------------------------------------------------------------------ overview and estate
        Route::Home {} => tour("overview", "Overview", "Today's picture: jobs, notices and what needs you.", vec![
            intro("Your overview", "Today's picture of the estate, the first page after you sign in."),
            st(&["[data-testid='workspace-switcher']"], "Workspaces", "Switch between the workspaces open to you; each shows only its own pages."),
            st(&["[data-testid='setup-checklist']"], "Finish setting up", "The setup steps still open on this installation, with a link to each."),
            st(&["[data-testid='job-row']"], "Today's jobs", "Each line is a job on site today. Open one for its progress, crew and photos."),
            st(&["[data-testid='new-project']"], "Start a project", "Creates a new project on the estate map."),
            st(&["[data-testid='owner-notes']"], "Owner notes", "Notes the owner pinned on photos, waiting for an answer."),
            st(&["[data-testid='capital-card']"], "Your projects", "Each project with its progress. Open one for its timeline, photos and published reports."),
            st(&["[data-testid='fin-projects']", "[data-testid='fin-projects-empty']"], "Financial projects", "In the Financial workspace the overview lists the projects and their budgets."),
            st(&["[data-testid='notice-row']", "[data-testid='notices-title']"], "Notices", "Messages for you from the other workspaces, newest first."),
        ]),
        Route::Zone { .. } => tour("zone", "Zone", "One zone: the projects and maintenance inside it.", vec![
            intro("A zone", "Everything happening inside one zone of the estate, to read."),
            st(&["[data-testid='zone-projects']"], "Projects here", "The construction projects in this zone. Open one for its full page."),
            st(&["[data-testid='zone-maintenance']"], "Maintenance here", "Upkeep and repairs scheduled in this zone."),
            st(&["[data-testid='zone-team']"], "Team on site", "Today's crew here and the people accountable."),
        ]),
        Route::Project { .. } => tour("project", "Project", "One project: progress, timeline, delays, crew and equipment.", vec![
            intro("A project", "The project's own page: everything about it in one place."),
            st(&["[data-testid='progress-value']"], "Progress", "How far the project is, from the counted daily updates."),
            st(&["[data-testid='edit-project']"], "Edit the project", "Change its name, dates, zone and phases. Saving is up to you; the guide never saves."),
            st(&["[data-testid='log-delay']"], "Log a delay", "Records a delay with its days and reason, so the timeline and the owner see it."),
            st(&["[data-testid='timeline']"], "Timeline", "The project's history: updates, delays, decisions and photos in order."),
            st(&["[data-testid='manpower-block']"], "Crew", "Who is working on this project today."),
            st(&["[data-testid='asset-block']"], "Equipment", "The machines on this project and their state."),
            st(&["[data-testid='published-reports']"], "Published reports", "The progress reports published for this project."),
            st(&["[data-testid='view-handover']"], "Handover", "The handover report, once the project is finished."),
        ]),
        Route::Handover { .. } => tour("handover", "Handover report", "A finished project's handover, with before-and-after photos and sign-off.", vec![
            intro("Handover report", "The report handed over when a project is finished."),
            st(&["[data-testid='before-after']"], "Before and after", "Drag across the photo to compare before and after."),
            st(&["[data-testid='delay-audit']"], "Delays", "Every delay on the project, with its reason and days."),
            st(&["[data-testid='signoff-controls']"], "Sign-off", "Accepting the handover archives the project. Only you can press it; the guide never does."),
        ]),
        Route::Agenda {} => tour("agenda", "Agenda", "The estate calendar and the master schedule.", vec![
            intro("Agenda", "What is planned across the estate, day by day."),
            st(&["[data-testid='schedule-quiet-day']"], "Quiet days", "Ask for a day without noisy work; conflicting jobs are listed for the office to move."),
            st(&["[data-testid='anticipation-card']", "[data-testid='agenda-item']"], "Coming up", "The next things planned, with their dates and places."),
            st(&["[data-testid='add-schedule']"], "Add to the schedule", "Plans a job, a delivery or a visit on a day and an area."),
            st(&["[data-testid='conflict-queue']"], "Conflicts", "Work that clashes with a quiet day, with a one-click move to the next workday."),
            st(&["[data-testid='week-board']"], "The week", "The week's plan by day. Drag an item to move it, then save."),
        ]),
        Route::Crew {} => tour("crew", "Crew", "Today's workers per job, and moves during the day.", vec![
            intro("Crew", "Where the workers are today, job by job."),
            st(&["[data-testid='workforce-today']"], "Today's workforce", "How many workers are on site and how many are still free."),
            st(&["[data-testid='crew-row']"], "Each job", "One line per job, with its workers. Use plus and minus to change the count; a Save bar appears, and nothing changes until you save."),
            st(&["[data-testid='crew-use-roster']"], "Use the roster", "Fills the counts from today's roster."),
            st(&["[data-testid='open-move-workers']"], "Move workers", "Moves workers from one job to another during the day."),
        ]),
        Route::Equipment {} => tour("equipment", "Equipment", "Where the machines are, moves, breakdowns and repairs.", vec![
            intro("Equipment", "Every machine, where it is and whether it works."),
            st(&["[data-testid='zone-context']"], "Where you are", "Choose your zone so moves and reports start from it."),
            st(&["[data-testid='move-equipment']"], "Move equipment", "Records a machine moving to another zone or project."),
            st(&["[data-testid='report-breakdown']"], "Report a breakdown", "Marks a machine as broken, with the project it affects."),
            st(&["[data-testid='asset-search']"], "Find a machine", "Search by name or type."),
            st(&["[data-testid='asset-card']"], "A machine", "Its place, state and attachments; mark it repaired here when it is fixed."),
            st(&["[data-testid='add-equipment']"], "Add equipment", "Adds a new machine to the list."),
        ]),
        Route::Decisions {} => tour("issues", "Issues", "Site reports and the office's decisions on them.", vec![
            intro("Issues", "Reports from the site and what the office decides about them."),
            st(&["[data-testid='inbox-tab']"], "Queues", "To review, on hold, waiting for details, with the owner and done."),
            st(&["[data-testid='issue-row']", "[data-testid='issue-list']"], "A report", "Open one to read it, see its photos and decide."),
            st(&["[data-testid='office-new-report']"], "Report for someone", "Files a report on behalf of the site team."),
            st(&["[data-testid='field-report']"], "Report an issue", "Choose the project, describe the problem and add photos."),
            st(&["[data-testid='submit-report']"], "Send it", "Sends the report to the office. The guide never sends anything."),
            st(&["[data-testid='my-reports']"], "Your reports", "What you reported and what the office answered."),
        ]),
        Route::Archive {} => tour("history", "History", "Search every project, past and present.", vec![
            intro("History", "Every project the estate has had, finished ones included."),
            st(&["[data-testid='history-search']"], "Search", "Type a name, zone or year to find a project."),
            st(&["[data-testid='history-results']"], "Results", "Open a result for its project page and handover."),
        ]),

        // ------------------------------------------------------------------ construction
        Route::ConstructionProjects {} => tour("construction-projects", "Projects", "The construction portfolio, with filters and saved views.", vec![
            intro("Projects", "Every construction project with its progress."),
            st(TABS, "Project types", "Show all projects, or only construction, renovation or remediation."),
            st(&["[data-testid='project-search']"], "Search", "Find a project by name, zone or phase."),
            st(&["[data-testid='project-show']"], "Show and sort", "Choose which projects to show and their order."),
            st(&["[data-testid='project-favourites-only']"], "Favourites", "Show only the projects you starred."),
            st(&["[data-testid='save-view']"], "Saved views", "Keep this set of filters under a name and reopen it later."),
            st(&["[data-testid='project-row']"], "A project", "Its progress and phases; open it for its schedule and daily updates."),
            st(&["[data-testid='project-favourite']"], "Star a project", "Adds the project to your favourites."),
        ]),
        Route::ConstructionDaily {} => tour("construction-daily", "Daily updates", "Days to write and days to verify.", vec![
            intro("Daily updates", "The daily progress updates waiting for someone."),
            st(&["[data-testid='queue-write']"], "To write", "Days that still need their update. Open one to fill it in."),
            st(&["[data-testid='queue-verify']"], "To verify", "Days written by the site and waiting for a check."),
            st(&["[data-testid='queue-line']"], "A day", "Opens that project's day."),
        ]),
        Route::ConstructionDay { .. } => tour("construction-day", "A day's update", "One project's progress for one day.", vec![
            intro("A day's update", "What was done on this project on this day."),
            st(&["[data-testid='day-kind']"], "Kind of day", "A working day, a holiday or a stoppage."),
            st(&["[data-testid='day-workers']", "[data-testid='day-hours']"], "Workers and hours", "How many worked and for how long."),
            st(&["[data-testid='entry-grid']"], "Progress by activity", "The quantity done for each activity today."),
            st(&["[data-testid='day-save']"], "Save or send", "Save keeps a draft; Send passes the day on for checking. Only you press them."),
            st(&["[data-testid='day-verify']"], "Verify", "Accept the day, or return it with a note."),
            st(&["[data-testid='publish-day']"], "Publish", "Publishes the counted progress in the owner's reports."),
            st(&["[data-testid='paper-form']"], "Paper form", "A printable form to fill in on site."),
        ]),
        Route::ConstructionSchedule { .. } => tour("construction-schedule", "Schedule", "A project's plan, baseline, quality checks and alerts.", vec![
            intro("Schedule", "The project's plan and how it is tracking."),
            st(&["[data-testid='plan-finish']", "[data-testid='forecast-finish']"], "Finish dates", "Planned, forecast and baseline finish side by side."),
            st(&["[data-testid='health']"], "Health", "Whether the project is on time, at risk or late."),
            tab("construction-schedule", "Plan", &["[data-testid='schedule-table']", "[data-testid='tab-Plan']"], "Plan", "Each activity with its dates and duration; links set what follows what."),
            tab("construction-schedule", "Baseline & changes", &["[data-testid='capture-baseline']", "[data-testid='request-variation']", "[data-testid='tab-Baseline & changes']"], "Baseline and changes", "Capture a baseline and request variations to the dates."),
            tab("construction-schedule", "Quality", &["[data-testid='request-inspection']", "[data-testid='tab-Quality']"], "Quality", "Inspections and deficiencies, with their fixes."),
            tab("construction-schedule", "Crew & equipment", &["[data-testid='tab-Crew & equipment']"], "Crew and equipment", "The people and machines the plan needs."),
            tab("construction-schedule", "Alerts", &["[data-testid='ack-alert']", "[data-testid='tab-Alerts']"], "Alerts", "Warnings about the schedule, to acknowledge."),
        ]),
        Route::ConstructionReports {} => tour("construction-reports", "Reports", "Published progress reports by period.", vec![
            intro("Reports", "The progress reports for each period, ready to print."),
            st(&["[data-testid='report-period']"], "Period", "A day, a week or a month."),
            st(&["[data-testid='report-day']"], "Date", "Which period to show."),
            st(&["[data-testid='report-line']"], "A report", "One project's published report; print it on its own."),
            st(&["[data-testid='print-all']"], "Print all", "Prints every published report of the period."),
            st(&["[data-testid='report-waiting']"], "Waiting", "Projects with no report for the period yet."),
            st(&["[data-testid='publish-period']"], "Publish", "Publishes the period's reports to the owner."),
        ]),
        Route::ConstructionMaterials {} => tour("construction-materials", "Materials", "Lookahead, requirements, stock and the catalogue.", vec![
            intro("Materials", "What the projects will need, what is in stock and what is coming."),
            tab("construction-materials", "Lookahead", &["[data-testid='lookahead-days']", "[data-testid='tab-Lookahead']"], "Lookahead", "Materials needed in the next days, against what is free in stock."),
            tab("construction-materials", "Requirements", &["[data-testid='materials-project']", "[data-testid='tab-Requirements']"], "Requirements", "What each project needs and by when."),
            tab("construction-materials", "Stock", &["[data-testid='stock-row']", "[data-testid='record-movement']", "[data-testid='tab-Stock']"], "Stock", "On hand, free and incoming; record deliveries and issues as movements."),
            tab("construction-materials", "Catalogue", &["[data-testid='save-item']", "[data-testid='tab-Catalogue']"], "Catalogue", "The list of items and storage places."),
        ]),

        // ------------------------------------------------------------------ shared services
        Route::Personnel {} => tour("personnel", "Personnel", "Every worker, with search, filters and exports.", vec![
            intro("Personnel", "Every worker on the estate's list."),
            st(&["[data-testid='workforce-counts']"], "Counts", "How many are present, absent and on leave."),
            st(&["[data-testid='worker-search']"], "Search", "Find someone by name, A#, trade or group."),
            st(&["[data-testid='personnel-filters']"], "Filters", "Narrow the list by department, status and more."),
            st(&["[data-testid='columns']"], "Columns", "Choose which details the list shows."),
            st(&["[data-testid='worker-row']"], "A worker", "Click the name to see or edit their details."),
            st(&["[data-testid='add-worker']"], "Add a worker", "Adds a new person to the list."),
            st(&["[data-testid='export-csv']"], "Export", "Downloads the list as CSV or Excel."),
            st(&["[data-testid='print-export-open']"], "Print", "Prints the list, ID cards and forms."),
        ]),
        Route::Assignments {} => tour("assignments", "Assignments", "Daily assignments of workers to areas and tasks.", vec![
            intro("Daily assignments", "Who works where today."),
            st(&["[data-testid='assign-search']"], "Search", "Find a worker or an assignment."),
            st(&["[data-testid='assign-status']"], "Status", "Show active, archived or all assignments."),
            st(&["[data-testid='assign-table']"], "The list", "Each worker's area, project and task. Tick rows to act on several."),
            st(&["[data-testid='assign-add']"], "Add a volunteer", "Adds someone who isn't on the list yet."),
            st(&["[data-testid='assign-start-day']"], "Start the day", "Opens today's assignments from yesterday's."),
        ]),
        Route::Workforce {} => tour("workforce", "Workforce records", "Assignments, groups, IDs, visitations and requests.", vec![
            intro("Workforce records", "The workforce's records, one tab per kind."),
            st(TABS, "Tabs", "Each tab is one kind of record. You see the tabs your access allows."),
            tab("workforce", "Assignments", &["[data-testid='assign-search']", "[data-testid='tab-Assignments']"], "Assignments", "Who works where; search and edit here."),
            tab("workforce", "Departments", &["[data-testid='tab-Departments']"], "Departments", "Workers grouped by department, with counts."),
            tab("workforce", "ID Cards", &["[data-testid='tab-ID Cards']"], "ID cards", "Print ID cards for the people you choose."),
            tab("workforce", "Project Groups", &["[data-testid='group-create']", "[data-testid='groups-grid']", "[data-testid='tab-Project Groups']"], "Project groups", "Teams by project, with their leaders and members."),
            tab("workforce", "Visitations", &["[data-testid='visit-add']", "[data-testid='tab-Visitations']"], "Visitations", "Visits by ministers and groups, planned and done."),
            tab("workforce", "Reassign Volunteers", &["[data-testid='realloc-search']", "[data-testid='tab-Reassign Volunteers']"], "Reassign volunteers", "Moves volunteers between areas, projects and tasks."),
            tab("workforce", "Attendance Gen", &["[data-testid='tab-Attendance Gen']"], "Attendance sheets", "Makes printable attendance sheets."),
            tab("workforce", "Archived Personnel", &["[data-testid='tab-Archived Personnel']"], "Archived personnel", "People no longer active, kept for the record."),
            tab("workforce", "Profile Requests", &["[data-testid='tab-Profile Requests']"], "Profile requests", "Workers' changes to their own details, waiting for approval."),
            tab("workforce", "Areas & zones", &["[data-testid='area-list']", "[data-testid='tab-Areas & zones']"], "Areas and zones", "Which work area belongs to which map zone."),
        ]),
        Route::WorkforceDashboard {} => tour("workforce-dashboard", "Workforce dashboard", "Counts, birthdays, stale tasks and charts.", vec![
            intro("Workforce dashboard", "The workforce at a glance."),
            st(&["[data-testid='wf-kpi']", "[data-testid='wf-dashboard']"], "Counts", "Present, absent and on leave today."),
            st(&["[data-testid='wf-birthdays']"], "Birthdays", "Birthdays this month."),
            st(&["[data-testid='stale-toggle']"], "Stale tasks", "Assignments that haven't changed in a long time."),
            st(&["[data-testid='wf-charts']", "[data-testid='wf-trend']"], "Charts", "Attendance and headcount over time."),
        ]),
        Route::Operations {} => tour("operations", "Operations", "Duty, the encoder, attendance, overtime and printing.", vec![
            intro("Operations", "Day-to-day workforce operations, one tab per task."),
            st(TABS, "Tabs", "You see the tabs your access allows."),
            tab("operations", "Overnight Duty", &["[data-testid='tab-Overnight Duty']"], "Overnight duty", "Who is on duty tonight, and swaps."),
            tab("operations", "Encoder", &["[data-testid='qa-create-jo']", "[data-testid='tab-Encoder']"], "Encoder", "Encode job orders by group; Create Job Order starts one."),
            tab("operations", "Encoder", &["[data-testid='qa-update-worker']"], "Update worker information", "Find anyone by name or A# and edit their details."),
            tab("operations", "Monthly Attendance", &["[data-testid='att-month']", "[data-testid='tab-Monthly Attendance']"], "Monthly attendance", "The month's attendance sheet."),
            tab("operations", "OT Calculator", &["[data-testid='ot-paste']", "[data-testid='tab-OT Calculator']"], "Overtime", "Work out overtime pay, and keep the entries."),
            tab("operations", "Org Chart", &["[data-testid='org-search']", "[data-testid='tab-Org Chart']"], "Org chart", "Who leads whom; search a name."),
            tab("operations", "History Log", &["[data-testid='history-list']", "[data-testid='tab-History Log']"], "History log", "Every change to workforce records, newest first."),
            tab("operations", "Dependability", &["[data-testid='dep-kpis']", "[data-testid='tab-Dependability']"], "Dependability", "Attendance reliability per person over a period."),
            tab("operations", "Signatories", &["[data-testid='tab-Signatories']"], "Signatories", "Who signs the printed forms."),
            tab("operations", "Bulk Update", &["[data-testid='bulk-action']", "[data-testid='tab-Bulk Update']"], "Bulk update", "Change one detail for many workers at once, after a preview."),
            tab("operations", "Pick Lists", &["[data-testid='tab-Pick Lists']"], "Pick lists", "The choices offered in the workforce forms."),
            tab("operations", "Print", &["[data-testid='jo-toolbar']", "[data-testid='tab-Print']"], "Print job orders", "Choose job orders and print them, or ask an approver to."),
        ]),
        Route::Clinic {} => tour("clinic", "Clinic ledger", "Health episodes, clearance, visits, vaccines and medications.", vec![
            intro("Clinic ledger", "The clinic's records for the workforce."),
            tab("clinic", "Health episodes", &["[data-testid='episode-add']", "[data-testid='tab-Health episodes']"], "Health episodes", "Illnesses and injuries, open until closed."),
            tab("clinic", "Clearance", &["[data-testid='clearance-summary']", "[data-testid='tab-Clearance']"], "Clearance", "Who is cleared to work."),
            tab("clinic", "Clinic visits", &["[data-testid='visit-log-add']", "[data-testid='tab-Clinic visits']"], "Clinic visits", "Each visit to the clinic, and the clinical report to print."),
            tab("clinic", "Vaccines", &["[data-testid='boosters']", "[data-testid='tab-Vaccines']"], "Vaccines", "Doses given and boosters due."),
            tab("clinic", "Medications", &["[data-testid='simple-add']", "[data-testid='tab-Medications']"], "Medications", "Medicines given out."),
            tab("clinic", "Contact tracing", &["[data-testid='tab-Contact tracing']"], "Contact tracing", "Who was near a case."),
            tab("clinic", "Audit trail", &["[data-testid='tab-Audit trail']"], "Audit trail", "Every change to clinic records."),
        ]),
        Route::Infractions { .. } => tour("infractions", "Infractions", "Cases, repeat infractions and their settings.", vec![
            intro("Infractions", "Disciplinary cases and their history."),
            nav(infractions("Cases"), &["[data-testid='case-search']"], "Find a case", "Search by name, reference or description."),
            nav(infractions("Cases"), &["[data-testid='case-filter-status']"], "Filters", "Narrow by status, severity, category and dates."),
            nav(infractions("Cases"), &["[data-testid='case-new']"], "New case", "Records a new infraction case."),
            nav(infractions("Cases"), &["[data-testid='case-table']"], "Cases", "Open a case for its statements, actions and history."),
            nav(infractions("Repeat"), &["[data-testid='repeat-window']", "[data-testid='repeat-tab']"], "Repeat infractions", "People with several cases within a period."),
            nav(infractions("Settings"), &["[data-testid='settings-thresholds']", "[data-testid='infractions-settings']"], "Settings", "Thresholds, categories and action types."),
        ]),
        Route::InfractionCase { .. } => tour("infraction-case", "Infraction case", "One case: status, actions, printing and history.", vec![
            st(&["[data-testid='case-reference']"], "A case", "One infraction case, by its reference."),
            st(&["[data-testid='case-status']"], "Status", "Where the case stands."),
            st(&["[data-testid^='case-transition-']"], "Next steps", "Moves the case on. Only you press these."),
            st(&["[data-testid='case-edit']"], "Edit", "Change the case's details."),
            st(&["[data-testid='print-case']"], "Print", "Prints the case."),
            st(&["[data-testid='audit-history']"], "History", "Every change to the case."),
        ]),
        Route::InfractionStatement { .. } => tour("infraction-statement", "Statement", "Transcribe a handwritten statement beside its scan.", vec![
            intro("A statement", "A handwritten statement and its typed transcription."),
            st(&["[data-testid='original-pane']", "[data-testid='show-original']"], "The original", "The scanned statement; zoom in to read it."),
            st(&["[data-testid='transcription-text']"], "Transcription", "Type the statement word for word."),
            st(&["[data-testid='insert-unreadable']"], "Unreadable words", "Marks a word you can't read instead of guessing."),
            st(&["[data-testid='transcription-save']"], "Save", "Keeps your transcription as a new revision."),
            st(&["[data-testid='verify-transcription']"], "Verify", "A second person confirms the transcription matches."),
            st(&["[data-testid='revision-history']"], "Revisions", "Every saved version."),
        ]),
        Route::InfractionPerson { .. } => tour("infraction-person", "Person's history", "One person's infractions over time.", vec![
            intro("A person's history", "Every infraction recorded for this person."),
            st(&["[data-testid='threshold-alert']"], "Threshold", "Shown when they reach a repeat threshold."),
            st(&["[data-testid='history-table']"], "Cases", "Their cases, newest first."),
            st(&["[data-testid='repeat-drill-open']"], "Repeats", "The cases that count towards a repeat."),
            st(&["[data-testid='print-person']"], "Print", "Prints their history."),
        ]),

        // ------------------------------------------------------------------ system and administration
        Route::Studio {} => tour("map-studio", "Map Studio", "The estate map: base map and zones.", vec![
            intro("Map Studio", "Where the estate map and its zones are drawn."),
            st(&["[data-testid='studio-canvas']"], "The map", "Drag to move, scroll to zoom, click a zone to edit it."),
            st(&["[data-testid='upload-base-map']"], "Base map", "Upload a new aerial or plan image."),
            st(&["[data-testid='draw-zone']"], "Draw a zone", "Click points on the map to outline a new zone."),
            st(&["[data-testid^='studio-zone-']"], "Zones", "Every zone; open one to rename, reshape or archive it."),
        ]),
        Route::People {} => tour("people", "People", "User accounts and their roles.", vec![
            intro("People", "Everyone who can sign in."),
            st(&["[data-testid='add-person']"], "Add a person", "Creates an account with a first password to hand over."),
            st(&["[data-testid='person-row']"], "An account", "Name, role and whether it's active."),
            st(&["[data-testid='edit-person']"], "Edit", "Change the role, link a worker, reset the password or deactivate."),
        ]),
        Route::Access {} => tour("access", "Access", "Who may do what: the access matrix and modules.", vec![
            intro("Access", "Each person's permissions, on top of their role."),
            st(&["[data-testid='access-search']"], "Find a person", "Search by name."),
            st(&["[data-testid='access-matrix']"], "Access matrix", "Tick or untick a permission for a person. Changes wait until you review them."),
            st(&["[data-testid='reset-defaults']"], "Back to the role", "Returns a person to their role's defaults."),
            st(&["[data-testid='access-modules']"], "Modules", "Switch whole modules on or off for the estate."),
            st(&["[data-testid='review-access']"], "Review and save", "Shows every pending change before anything is saved."),
            st(&["[data-testid='access-audit']"], "Recent changes", "Who changed whose access, and when."),
        ]),
        Route::Settings {} => tour("settings", "Settings", "Appearance, estate settings, backups and restore.", vec![
            intro("Settings", "Your appearance, and the estate's settings if you manage them."),
            tab("settings", "Appearance", &["[data-testid='appearance-settings']", "[data-testid='tab-Appearance']"], "Appearance", "Choose Classic or macOS Golden Gate, light or dark. It only changes how the app looks for you."),
            tab("settings", "General", &["[data-testid='reason-input']", "[data-testid='tab-General']"], "General", "Estate-wide choices, such as the reasons offered when crew move."),
            tab("settings", "Backup DB", &["[data-testid='backup-status']", "[data-testid='tab-Backup DB']"], "Backups", "The latest backup, free space and the next scheduled run."),
            tab("settings", "Daily Snapshot", &["[data-testid='backup-daily']", "[data-testid='tab-Daily Snapshot']"], "Daily snapshot", "An automatic copy every day, and how many to keep."),
            tab("settings", "Restore DB", &["[data-testid='backup-restore']", "[data-testid='tab-Restore DB']"], "Restore", "Restores a backup package after you confirm with its password and a typed word."),
            tab("settings", "Estate data", &["[data-testid='estate-data']", "[data-testid='tab-Estate data']"], "Estate data", "Sample data for demos, and clearing data. Both ask you to confirm."),
            tab("settings", "Workspaces", &["[data-testid='tab-Workspaces']"], "Workspaces", "Construction, Maintenance and Financial workspaces for the estate."),
        ]),

        // ------------------------------------------------------------------ financial
        Route::Financial {} => tour("financial", "Financial records", "Projects, budgets and procurement.", vec![
            intro("Financial records", "Budget monitoring and procurement, project by project."),
            st(&["[data-testid='fin-nav']"], "Sections", "Overview, Review, Audit, receipt encoding and import."),
            st(&["[data-testid='fin-filter-project-status']"], "Which projects", "Active, closed or all."),
            st(&["[data-testid='fin-new-project']", "[data-testid='fin-empty-new-project']"], "New project", "Starts a project with its budget."),
            st(&["[data-testid='fin-projects']", "[data-testid='fin-projects-empty']"], "Projects", "Each project's BOQ, purchases and incomes. Open one for its ledger."),
            st(&["[data-testid='fin-continue']"], "Continue", "Back to the project you had open."),
            st(&["[data-testid='fin-empty-import']"], "Import a backup", "Brings in projects from a BMP V3.3 backup."),
        ]),
        Route::FinancialOpen { .. } => tour("financial-open", "Open a section", "Ledger, BOQ, Purchases and Costing from the sidebar.", vec![
            intro("Choose a project", "Ledger, BOQ, Purchases and Costing belong to a project."),
            st(&["[data-testid='fin-open-list']"], "Projects", "Pick the project; it opens at this section."),
            st(&["[data-testid='fin-open-empty']"], "No projects yet", "Start one, or import a backup."),
        ]),
        Route::FinancialProject { .. } => tour("financial-project", "Financial project", "Dashboard, ledger, BOQ and purchases for one project.", vec![
            st(&["[data-testid='fin-project-title']"], "A project", "One project's finances, one tab per area."),
            st(&["[data-testid='fin-header-status']"], "Status", "Active, audited or closed."),
            tab("financial-project", "Dashboard", &["[data-testid^='fin-total-']", "[data-testid='fin-dashboard']"], "Totals", "Budget, committed, paid, pending, income and variance."),
            tab("financial-project", "Dashboard", &["[data-testid='fin-stages']"], "Purchase stages", "How many purchases are quoted, with deposit, delivered and paid."),
            tab("financial-project", "Dashboard", &["[data-testid='fin-sanity']", "[data-testid='fin-badge']"], "Checks", "Things that don't add up, to look at."),
            tab("financial-project", "Ledger", &["[data-testid='fin-led-filters']", "[data-testid='fin-ledger']"], "Ledger", "Incomes and purchases in one list; filter by text, dates and amounts."),
            tab("financial-project", "Ledger", &["[data-testid='fin-led-add-income']"], "Add income", "Records money received, with its receipts."),
            tab("financial-project", "BOQ", &["[data-testid='fin-boq-search']", "[data-testid='fin-boq']"], "Bill of quantities", "Every item to buy, its quantity and total; search or show what remains."),
            tab("financial-project", "BOQ", &["[data-testid='fin-boq-add']"], "Add an item", "Adds a BOQ line."),
            tab("financial-project", "Purchases", &["[data-testid='fin-pur-view']", "[data-testid='fin-purchases']"], "Purchases", "Procurement as a board by stage, or as a table."),
            tab("financial-project", "Purchases", &["[data-testid='fin-pur-add']"], "Add a purchase", "Records a quote or order, with deliveries, charges and BOQ links."),
            tab("financial-project", "Purchases", &["[data-testid='fin-pur-encode']"], "Encode receipts", "Type purchases from scanned receipts, one at a time."),
            st(&["[data-testid='fin-costing-link']"], "Costing", "A printable costing sheet for the project."),
            st(&["[data-testid='fin-co-open']"], "Audit and closeout", "Checks the project and closes it when everything is settled."),
        ]),
        Route::FinancialCosting { .. } => tour("financial-costing", "Costing", "A printable costing sheet: BOQ, purchases and incomes.", vec![
            st(&["[data-testid='fin-cost-title']"], "Costing sheet", "The project's costs on one page."),
            st(&["[data-testid='fin-cost-cards']"], "Totals", "The headline figures."),
            st(&["[data-testid='fin-cost-boq']"], "BOQ", "The bill of quantities with its total."),
            st(&["[data-testid='fin-cost-purchases']"], "Purchases", "What was bought."),
            st(&["[data-testid='fin-cost-incomes']"], "Incomes", "What was received."),
            st(&["[data-testid='fin-cost-print']"], "Print", "Prints the sheet."),
        ]),
        Route::FinancialEncode { .. } => tour("financial-encode", "Encode receipts", "Type purchases from scanned receipts.", vec![
            intro("Encode receipts", "Type the figures from scanned receipts, one image at a time."),
            st(&["[data-testid='fin-enc-project']", "[data-testid='fin-enc-no-projects']"], "Project", "Which project the receipts belong to."),
            st(&["[data-testid='fin-enc-image']"], "The receipt", "Zoom and rotate to read it."),
            st(&["[data-testid='fin-enc-queue']"], "Queue", "Move between receipts, or skip one."),
            st(&["[data-testid='fin-enc-form']"], "The figures", "Supplier, stage, amount, discount and delivery."),
            st(&["[data-testid='fin-enc-live']"], "Check", "The balance and stage the figures give, before you save."),
            st(&["[data-testid='fin-enc-tape']"], "Encoded so far", "What you typed this session, with its total."),
        ]),
        Route::FinancialReview { .. } => tour("financial-review", "Review", "Items flagged for a decision.", vec![
            intro("Review", "What the system flagged for a person to decide."),
            st(&["[data-testid='fin-filter-status']"], "Open or resolved", "Show what still needs a decision."),
            st(&["[data-testid='fin-filter-kind']"], "Kind", "Overpaid, ambiguous payments and other kinds."),
            st(&["[data-testid='fin-review']"], "Items", "Each item with its reason."),
            st(&["[data-testid='fin-resolve']"], "Resolve", "Records your decision with a reason."),
        ]),
        Route::FinancialAudit { .. } => tour("financial-audit", "Audit trail", "Every change, and restoring a record.", vec![
            intro("Audit trail", "Every change to Financial records: who, when and why."),
            st(&["[data-testid='fin-aud-project-filter']"], "Project", "Show one project's changes."),
            st(&["[data-testid='fin-aud-action-filter']"], "Kind of change", "Created, changed, deleted or restored."),
            st(&["[data-testid='fin-aud-table']", "[data-testid='fin-aud-empty']"], "Changes", "Newest first, with the reason given."),
            st(&["[data-testid='fin-aud-restore']"], "Restore", "Brings back a deleted or changed record, after you confirm."),
        ]),
        Route::FinancialImport {} => tour("financial-import", "Import", "Bring in a BMP V3.3 backup.", vec![
            intro("Import", "Adds projects from a BMP V3.3 backup; nothing existing is changed."),
            st(&["[data-testid='fin-file']"], "Choose the file", "The backup's .json file."),
            st(&["[data-testid='fin-check']"], "Check first", "Reads the file and shows what would be added. Checking writes nothing."),
            st(&["[data-testid='fin-import-commit']"], "Import", "Adds the records, after you confirm."),
        ]),

        // ------------------------------------------------------------------ general maintenance
        Route::MaintDashboard {} => tour("maint-dashboard", "Maintenance dashboard", "Open concerns, repairs and zone health.", vec![
            intro("Maintenance dashboard", "The state of maintenance across the estate."),
            st(&["[data-testid='mx-kpis']"], "Counts", "Open concerns, repairs under way, overdue work and open incidents."),
            st(&["[data-testid='mx-stage']"], "Repair pipeline", "Work orders by stage."),
            st(&["[data-testid='mx-zone']"], "Zones", "Worst first; open a zone's concerns or work orders."),
            st(&["[data-testid='mx-today']"], "Today", "Today's rounds, and zones without a monitor."),
        ]),
        Route::MaintMonitors {} => tour("maint-monitors", "Monitor assignments", "Who watches each zone, and coverage gaps.", vec![
            intro("Monitor assignments", "The people responsible for watching each zone."),
            st(&["[data-testid='monitor-add']"], "Assign a monitor", "Gives a zone a monitor from a date."),
            st(&["[data-testid='coverage-day']"], "Coverage day", "Check who covers each zone on a day."),
            st(&["[data-testid='coverage']"], "Coverage", "Zones with gaps or overlaps are marked."),
            st(&["[data-testid='monitor-history']"], "History", "Every assignment, current and ended."),
        ]),
        Route::MaintForms {} => tour("maint-forms", "Paper forms", "Numbered inspection forms, from issue to return.", vec![
            intro("Paper forms", "Numbered paper forms: issued, returned, voided or missing."),
            tab("maint-forms", "Inspections", &["[data-testid='mf-tab-Inspections']"], "Issue forms", "Issue numbered inspection forms to print."),
            tab("maint-forms", "Register", &["[data-testid='form-status-filter']", "[data-testid='mf-tab-Register']"], "Register", "Every form and where it is; late ones are marked."),
            tab("maint-forms", "Zone consolidation", &["[data-testid='f03-form']", "[data-testid='mf-tab-Zone consolidation']"], "Zone consolidation", "Totals a zone's forms for a period on SM-F03."),
            tab("maint-forms", "Checklists", &["[data-testid='checklists']", "[data-testid='mf-tab-Checklists']"], "Checklists", "The inspection checklists and their versions."),
            tab("maint-forms", "Schedules", &["[data-testid='sched-form']", "[data-testid='mf-tab-Schedules']"], "Schedules", "How often each zone is inspected."),
        ]),
        Route::MaintInspections {} => tour("maint-inspections", "Inspections", "Encode returned forms and review them.", vec![
            intro("Inspections", "Returned inspection forms, typed in and reviewed."),
            tab("maint-inspections", "To encode", &["[data-testid='to-encode']", "[data-testid='in-tab-To encode']"], "To encode", "Forms back from the field; open one to type its answers."),
            tab("maint-inspections", "Review", &["[data-testid='inspection-list']", "[data-testid='in-tab-Review']"], "Review", "Encoded inspections waiting for a reviewer."),
            tab("maint-inspections", "All encoded", &["[data-testid='in-tab-All encoded']"], "All encoded", "Every encoded inspection."),
        ]),
        Route::MaintConcerns {} => tour("maint-concerns", "Concerns", "Problems found in the zones, from report to close.", vec![
            intro("Concerns", "Problems found during inspections or reported."),
            st(&["[data-testid='concerns-active-only']"], "Active only", "Hide the closed ones."),
            st(&["[data-testid='zone-filter']"], "Zone", "Shows one zone; clear it to see all."),
            st(&["[data-testid='concern-add']"], "Encode SM-F02", "Records a concern from its paper form."),
            st(&["[data-testid='concerns']"], "Concerns", "Priority and status; open one to triage or close it."),
        ]),
        Route::MaintWorkOrders {} => tour("maint-work-orders", "Work orders", "Repairs from new to verified.", vec![
            intro("Work orders", "Repair work, from new to verified."),
            st(&["[data-testid='wo-filter-status']", "[data-testid='wo-filters']"], "Filters", "By status and zone."),
            st(&["[data-testid='wo-new']"], "New work order", "Starts a repair."),
            st(&["[data-testid='work-orders']"], "Work orders", "Open one to assign it, move it on, complete or verify it, or print it."),
        ]),
        Route::MaintEquipmentCare {} => tour("maint-equipment-care", "Equipment care", "Equipment health, readings and preventive plans.", vec![
            intro("Equipment care", "The estate's equipment and its upkeep."),
            tab("maint-equipment-care", "Equipment", &["[data-testid='ec-assets']", "[data-testid='ec-tab-Equipment']"], "Equipment", "Each item's health; open one for readings, limits and its log sheet."),
            tab("maint-equipment-care", "Preventive plans", &["[data-testid='pm-form']", "[data-testid='pm-plans']", "[data-testid='ec-tab-Preventive plans']"], "Preventive plans", "Regular upkeep that makes its own work orders."),
        ]),
        Route::MaintEmergency {} => tour("maint-emergency", "Emergency response", "Incidents and shift turnover.", vec![
            intro("Emergency response", "Incidents as they happen, and handing over between shifts."),
            tab("maint-emergency", "Incidents", &["[data-testid='inc-new']", "[data-testid='er-tab-Incidents']"], "Record an incident", "What happened, where and how urgent."),
            tab("maint-emergency", "Incidents", &["[data-testid='incidents']"], "Incidents", "Open one for its actions, its SM-F07 print and closing it."),
            tab("maint-emergency", "Turnover", &["[data-testid='to-form']", "[data-testid='turnovers']", "[data-testid='er-tab-Turnover']"], "Turnover", "The outgoing shift's handover; the incoming shift acknowledges it."),
        ]),
        Route::MaintAlertsReports {} => tour("maint-alerts-reports", "Alerts & reports", "Alerts to act on, and report snapshots.", vec![
            intro("Alerts and reports", "What needs attention, and reports for the office."),
            st(&["[data-testid='mx-critical']", "[data-testid='mx-stats']"], "At a glance", "Critical items and the headline numbers."),
            st(&["[data-testid='al-check']"], "Check now", "Runs the alert rules now instead of waiting."),
            st(&["[data-testid='alerts']"], "Alerts", "Acknowledge, snooze with a reason, or open what it's about."),
            st(&["[data-testid='snap-form']"], "Take a report", "Saves a dated report of the current state."),
            st(&["[data-testid='snapshots']"], "Reports", "Approve, download as CSV or print."),
        ]),

        // ------------------------------------------------------------------ residential maintenance
        Route::MaintResidential {} => tour("residential", "Residential overview", "Counts by zone, the briefing and the action center.", vec![
            intro("Residential maintenance", "The houses and gardens: what needs doing, zone by zone."),
            st(&["[data-testid='res-nav']"], "Sections", "Action center, work, plans, monitoring, equipment, access, replacements, reports and review."),
            st(&["[data-testid^='res-window-']"], "Time window", "The period every count covers."),
            st(&["[data-testid='res-kpi']"], "Counts", "Click a count for the records behind it."),
            st(&["[data-testid='res-matrix']"], "Zones", "Each zone's counts; open a zone for its rooms and work."),
            st(&["[data-testid='res-print']"], "Briefing", "Prints a one-page briefing."),
        ]),
        Route::MaintResidentialItems { .. } => tour("residential-items", "Residential records", "The records behind a count.", vec![
            st(&["[data-testid='res-items-title']"], "Records", "The records behind the count you clicked."),
            st(&["[data-testid='res-items-total']"], "How many", "The number of records."),
            st(&["[data-testid='res-items']"], "The list", "Each record with its zone and date."),
        ]),
        Route::MaintResidentialZone { .. } => tour("residential-zone", "Residential zone", "One zone: rooms, work, monitoring, equipment and permissions.", vec![
            st(&["[data-testid='res-zone-name']"], "A zone", "One residential zone."),
            tab("res-zone", "Overview", &["[data-testid='res-zone-kpi']", "[data-testid='tab-Overview']"], "Overview", "The zone's counts."),
            st(&["[data-testid='res-link']"], "Link to the map", "Ties this zone to its zone on the estate map."),
            tab("res-zone", "Rooms", &["[data-testid='tab-Rooms']"], "Rooms", "The rooms in this zone."),
            tab("res-zone", "Work", &["[data-testid='res-new-order']", "[data-testid='tab-Work']"], "Work", "The zone's work orders; start a new one here."),
            tab("res-zone", "Monitoring", &["[data-testid='tab-Monitoring']"], "Monitoring", "Checks and findings in this zone."),
            tab("res-zone", "Equipment", &["[data-testid='tab-Equipment']"], "Equipment", "The equipment in this zone."),
            tab("res-zone", "Permissions", &["[data-testid='tab-Permissions']"], "Permissions", "Access granted to enter this zone."),
            tab("res-zone", "History", &["[data-testid='tab-History']"], "History", "Everything recorded here, newest first."),
        ]),
        Route::MaintResidentialReview {} => tour("residential-review", "Import review", "Imported records that need a decision.", vec![
            intro("Import review", "Records from the import that need a person to decide."),
            st(&["[data-testid='res-filter-status']"], "Open or resolved", "Show what still needs a decision."),
            st(&["[data-testid='res-filter-rule']"], "Rule", "Which check flagged the record."),
            st(&["[data-testid='res-review']"], "Items", "Resolve each with a reason."),
        ]),
        Route::MaintResidentialAlerts {} => tour("residential-alerts", "Action center", "Alerts to acknowledge, assign, resolve and verify.", vec![
            intro("Action center", "Residential alerts, from new to verified."),
            st(&["[data-testid='res-alert-filter-lifecycle']"], "Needs action", "Filter by stage, severity and zone."),
            st(&["[data-testid='res-sweep']"], "Run a sweep", "Checks every rule now."),
            st(&["[data-testid='res-alerts']"], "Alerts", "Acknowledge, assign, resolve; someone else verifies."),
        ]),
        Route::MaintResidentialWork {} => tour("residential-work", "Residential work", "Work orders for the houses and gardens.", vec![
            intro("Residential work", "Every residential work order."),
            st(&["[data-testid='res-new-order']"], "New work order", "Zone, activity, date and tasks."),
            st(&["[data-testid='res-work-filter-zone']"], "Filters", "By zone, stage and origin."),
            st(&["[data-testid='res-work-list']"], "Work orders", "Open one for its tasks, people and next step."),
        ]),
        Route::MaintResidentialOrder { .. } => tour("residential-order", "Residential work order", "One work order: tasks, people and steps.", vec![
            st(&["[data-testid='res-order-title']"], "A work order", "One residential job."),
            st(&["[data-testid='res-order-status']"], "Stage", "Where the order stands."),
            st(&["[data-testid='res-order-facts']"], "Details", "Zone, date and time planned."),
            st(&["[data-testid='res-task']"], "Tasks", "Tick tasks off while the work is in progress."),
            st(&["[data-testid='res-order-steps']"], "Next steps", "Moves the order on. Only you press these."),
            st(&["[data-testid='res-assignee']"], "People", "Who does the work."),
        ]),
        Route::MaintResidentialPlans {} => tour("residential-plans", "Plans", "Planned work, and matching it to work done.", vec![
            intro("Plans", "Work planned ahead, and matching plans with work orders."),
            st(&["[data-testid='res-plans-list']"], "Plans", "Convert a plan into a work order when it's due."),
            st(&["[data-testid='res-find-matches']"], "Find matches", "Pairs plans with the work orders that did them."),
            st(&["[data-testid='res-matches']"], "Matches", "Confirm or reject each pair, with a reason."),
        ]),
        Route::MaintResidentialMonitoring {} => tour("residential-monitoring", "Monitoring", "Checks, observations and findings.", vec![
            intro("Monitoring", "Regular checks and what they found."),
            st(&["[data-testid='res-mon-zone']"], "Zone", "Show one zone."),
            st(&["[data-testid='res-new-check']"], "New check", "Adds a check to the round."),
            st(&["[data-testid='res-report-finding']"], "Report a finding", "Records a problem seen."),
            st(&["[data-testid='res-checks']"], "Checks", "Record an observation on each."),
            st(&["[data-testid='res-findings']"], "Findings", "Resolve them; someone else verifies."),
        ]),
        Route::MaintResidentialReports {} => tour("residential-reports", "Residential reports", "Daily, weekly and monthly reports.", vec![
            intro("Reports", "The residential figures for a day, week or month."),
            st(TABS, "Period", "Daily, weekly or monthly."),
            st(&["[data-testid='res-report-date']"], "Date", "Which period to show."),
            st(&["[data-testid='res-report-csv']"], "Download", "The figures as CSV."),
            st(&["[data-testid='res-report-section']"], "Sections", "Each area of work with its numbers."),
        ]),
        Route::MaintResidentialEquipment {} => tour("residential-equipment", "Residential equipment", "Appliances and fittings, their age and state.", vec![
            intro("Residential equipment", "Appliances and fittings in the houses."),
            st(&["[data-testid='res-eq-new']"], "New equipment", "Adds an item."),
            st(&["[data-testid='res-eq-search']"], "Search", "Find by name; filter by zone, category, status and age."),
            st(&["[data-testid='res-eq-list']"], "Equipment", "End-of-life items are marked; open one for its record."),
        ]),
        Route::MaintResidentialEquipmentItem { .. } => tour("residential-equipment-item", "Equipment item", "One item: events, replacement and retirement.", vec![
            st(&["[data-testid='res-eq-title']"], "An item", "One piece of equipment."),
            st(&["[data-testid='res-eq-facts']"], "Details", "Where it is, its age and its state."),
            st(&["[data-testid='res-eq-event']"], "Record an event", "A repair, service or inspection."),
            st(&["[data-testid='res-eq-replace']"], "Request replacement", "Starts a replacement request."),
            st(&["[data-testid='res-eq-retire']"], "Retire", "Takes it out of use, after you confirm."),
        ]),
        Route::MaintResidentialAccess { .. } => tour("residential-access", "Access permissions", "Permission to enter a zone or a home.", vec![
            intro("Access permissions", "Permission to enter, asked and answered."),
            st(&["[data-testid='res-access-ask']"], "Ask for access", "For a zone or a work order."),
            st(&["[data-testid='res-access-filter-state']"], "State", "Pending, current, scheduled or ended."),
            st(&["[data-testid='res-access-list']"], "Requests", "Record the answer, or revoke a permission."),
        ]),
        Route::MaintResidentialReplacements {} => tour("residential-replacements", "Replacements", "Replacement requests and their stages.", vec![
            intro("Replacements", "Equipment being replaced, stage by stage."),
            st(&["[data-testid='res-rep-filter-stage']"], "Stage", "Filter by stage and zone."),
            st(&["[data-testid='res-rep-list']"], "Requests", "How long each has been in its stage; open one for its steps."),
        ]),
        Route::MaintResidentialReplacement { .. } => tour("residential-replacement", "Replacement request", "One request: approval, purchase and installation.", vec![
            st(&["[data-testid='res-rep-title']"], "A replacement", "One replacement request."),
            st(&["[data-testid='res-rep-steps']"], "Next steps", "Approve, order, install and verify. Only you press these."),
            st(&["[data-testid='res-rep-stages']"], "Stages", "Every stage so far, with dates."),
            st(&["[data-testid='res-rep-link']"], "Link a purchase", "Ties the request to its Financial purchase."),
            st(&["[data-testid='res-followup-add']"], "Follow-ups", "Notes and follow-up actions."),
        ]),

        // ------------------------------------------------------------------ no tutorial
        // Print sheets: opened to print, from pages that have a tour. The not-found page likewise.
        Route::ProjectReport { .. }
        | Route::ConstructionPaperForm { .. }
        | Route::ConstructionReportsPrint { .. }
        | Route::ConstructionPublicationPrint { .. }
        | Route::InfractionPrintCase { .. }
        | Route::InfractionPrintPerson { .. }
        | Route::InfractionPrintStatement { .. }
        | Route::NotFound { .. } => None,
    }
}

/// Record pages under a sidebar page: listed in the library with how to open them (their tour runs from
/// the page's own Page guide).
fn details_under(r: &Route) -> Vec<(Route, &'static str)> {
    let id = Uuid::nil();
    let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap_or_default();
    match r {
        Route::Home {} => vec![
            (Route::Zone { id }, "Open a zone from the map, then press Page guide."),
            (Route::Project { id }, "Open a project, then press Page guide."),
            (Route::Handover { id }, "Open a finished project's handover, then press Page guide."),
        ],
        Route::ConstructionProjects {} => vec![(Route::ConstructionSchedule { id }, "Open a project's schedule, then press Page guide.")],
        Route::ConstructionDaily {} => vec![(Route::ConstructionDay { id, date: day }, "Open a day from the queue, then press Page guide.")],
        Route::Infractions { .. } => vec![
            (Route::InfractionCase { id }, "Open a case, then press Page guide."),
            (Route::InfractionStatement { id }, "Open a statement from its case, then press Page guide."),
            (Route::InfractionPerson { id }, "Open a person's history, then press Page guide."),
        ],
        Route::Financial {} => vec![
            (Route::FinancialProject { id }, "Open a project, then press Page guide."),
            (Route::FinancialCosting { id }, "Open a project's Costing, then press Page guide."),
        ],
        Route::MaintResidential {} => vec![
            (Route::MaintResidentialItems { kpi: String::new(), zone: String::new(), window: String::new() }, "Click a count, then press Page guide."),
            (Route::MaintResidentialZone { id }, "Open a zone, then press Page guide."),
        ],
        Route::MaintResidentialWork {} => vec![(Route::MaintResidentialOrder { id }, "Open a work order, then press Page guide.")],
        Route::MaintResidentialEquipment {} => vec![(Route::MaintResidentialEquipmentItem { id }, "Open an item, then press Page guide.")],
        Route::MaintResidentialReplacements {} => vec![(Route::MaintResidentialReplacement { id }, "Open a request, then press Page guide.")],
        _ => vec![],
    }
}

/// The library for this person: every page their sidebar offers (in the current workspace), grouped like the
/// sidebar, with each page's record pages after it. Each tour appears once.
pub fn library(app: AppState) -> Vec<(String, Vec<Entry>)> {
    let mut groups: Vec<(String, Vec<Entry>)> = Vec::new();
    let mut seen: Vec<&'static str> = Vec::new();
    let mut add = |group: &str, e: Entry, groups: &mut Vec<(String, Vec<Entry>)>| {
        if seen.contains(&e.tour.id) {
            return;
        }
        seen.push(e.tour.id);
        let name = if group.is_empty() { "General" } else { group };
        match groups.iter_mut().find(|(g, _)| g == name) {
            Some((_, list)) => list.push(e),
            None => groups.push((name.to_string(), vec![e])),
        }
    };
    for item in crate::nav_for(app) {
        let mut pages = vec![item.route.clone()];
        pages.extend(crate::views::route_sections(app, &item.route).into_iter().map(|(_, r)| r));
        for page in pages {
            if let Some(t) = for_route(&page) {
                add(item.group, Entry { tour: t, open: Some(page.clone()), note: "" }, &mut groups);
            }
            for (detail, note) in details_under(&page) {
                if let Some(t) = for_route(&detail) {
                    add(item.group, Entry { tour: t, open: None, note }, &mut groups);
                }
            }
        }
    }
    groups
}
