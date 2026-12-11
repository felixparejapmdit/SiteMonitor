# SiteMonitor — Feature Inventory

Audit date: 2026-12-01. Built from the code (routes, sidebar, tabs, permissions, API) and the README, not from memory.

SiteMonitor is one Progressive Web App with three parts:

- **The Showcase**: the estate owner's portal.
- **The Engine**: the office and field team's tools.
- **Workforce**: Service 5 DB, merged in.

All of it is Rust: Axum + SeaORM + PostgreSQL on the backend, Dioxus WebAssembly on the frontend, and a shared crate of models between them.

---

## 1. Roles and access

| Role | Who | Sees |
|---|---|---|
| **VIP Client** | Estate owner | Overview, Agenda, History; Map Studio only if granted |
| **Office Admin** | Office | Everything, including People, Access and Settings |
| **Site Monitor** | Field staff | Today, Report, Schedule, Equipment, History, Crew, plus whatever Workforce tabs they're granted |

- **Access matrix:** 52 permissions × people.
  - Each role has defaults; the admin can add or remove single permissions per person, with a review step before saving and a change log.
  - The server checks the matrix on every action. Nobody can remove their own "Change access", and at least one active person always keeps it.
- **The 52 permissions** (`shared/src/access.rs`, `Permission::ALL`):
  - **Projects:** ManageProjects, UpdateProgress, SignOffProjects.
  - **Site photos:** UploadPhotos, ManagePhotoNotes, CommentOnPhotos.
  - **Crew and equipment:** ManageCrew, OperateEquipment, ManageEquipment.
  - **Workforce:** ManageWorkforce, ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations, ManageSignatories, PrintWorkforce, ApproveJobOrders, BackupWorkforce, ManageClinic.
  - **Issues and decisions:** RaiseIssues, PublishDecisions, AnswerDecisions.
  - **Schedule:** ManageSchedule, BookQuietDays.
  - **Estate map:** ManageMap.
  - **Administration:** ManagePeople, ManageAccess, ManageSettings.
  - **Workspaces:** AccessConstruction, AccessMaintenance, AccessFinancial.
  - **Maintenance:** ViewMaintenance, AssignMonitors, ManageInspectionTemplates, IssueForms, EncodeInspections, ReviewInspections, ManageIssues, AssignWork, LogWork, VerifyWork, ManagePlans, RecordReadings, ViewIncidents, ManageIncidents.
  - **Residential:** ViewResidential, ManageResidential, WorkResidential, ManageResidentialAlerts.
  - **Financial:** ViewFinancial, EditFinancial, ApproveFinancial.
- **Modules:** the Clinic module can be switched on or off for everyone (**off by default**). Switching it off hides it but keeps its data and each person's clinic permission.

## 2. Sign-in and accounts

- **First-time setup:** a new installation has no accounts. Its first screen creates the first Office Admin, authorized by a one-time setup code that the server writes to `setup-code.txt` beside the uploads folder. The code is never logged or stored in the database, lasts an hour and works once. Setup is atomic (exactly one administrator, even under concurrent requests), never reopens, and in production is accepted only over HTTPS. Each installation has its own accounts; none are in Git.
- Username and password sign-in. Passwords are hashed with Argon2 and are never trimmed silently: a leading or trailing space is refused.
- Server-side sessions last 14 days, using an HttpOnly cookie or a Bearer token.
- After 5 wrong passwords, that username is locked for 15 minutes.
- **People** page (admin): add people, other Office Admins included; edit, deactivate and reset passwords. A reset forces a new password at next sign-in and signs the person out everywhere.
- **Administrator boundary:** only "Change access" can add, promote, reset or switch off an administrator, or anyone with more access than the actor. "Add people" alone manages ordinary staff within its own access. The last active person holding all three administration permissions can't lose them, and concurrent account changes are serialized.
- The full team list (usernames, access, sign-in times) is only for people who manage people or access. Everyone else sees names, roles, phones and zones.
- Private photos and maps are never reused from the browser's HTTP cache without asking the server, and the offline copies are cleared at sign-out.
- Backup packages carry accounts as history only. Restoring one never grants sign-in: unknown accounts are added deactivated, with no password and no extra access.
- Command line: `set-password`, `reset` (a fresh install: no accounts), `reset-sample` (the sample estate with four demo accounts, refused in production), `audit-data`, `parity-check`.
- Demo mode (`SITEMONITOR_DEMO=1`) lists the demo accounts on the sign-in page. Normal start-up never creates accounts.
- `scripts\scratch-windows.ps1`: an isolated scratch installation (its own database, port 8739, uploads and key) for trying first-time setup without touching real data.

## 3. Estate side

### Owner portal (The Showcase)
- **Overview:** a calm briefing.
  - Interactive estate map with drill-down into zones and sub-zones.
  - Live pulse strip and activity feed (times update without reloading).
  - First-run setup guide.
- **VIP Action Center:** decisions, sign-offs and updates waiting for the owner. It disappears when there's nothing to do.
- **Zone and project documents:** document-style pages.
  - Executive header (title, status, progress, deadline).
  - Work streams: capital projects and maintenance.
- **Photo notes:** 16:9 photo viewer where you tap a spot to pin a note; staff are alerted instantly.
- **Executive Handover Report:** generated automatically.
  - Day-1 vs completion before/after slider.
  - Sign-off locked until 99%.
- **Agenda:** deadlines, disruptive work and special occasions, plus booking a **Quiet Day**.
- **History:** completed projects and archived (demolished or repurposed) locations, still searchable.

### Team tools (The Engine)
- **Today / Overview:** the team's control room.
- **Map Studio:**
  - Upload and version base maps, then activate one; large images are tiled.
  - Draw zones and sub-zones and archive them.
  - Wheel zoom, drag pan, reset view.
  - Images keep their real proportions.
- **Projects:** the admin creates and edits projects (details, deadline, status, weighted phases).
  - Cancel keeps a project in History; delete only works for projects made by mistake.
- **Progress:** complete phases with weighting; routine jobs are done in one tap ("Mark completed + proof photo"). Works offline.
- **Issues / Report (Draft-to-VIP):**
  - A Site Monitor flags an issue with a 16:9 photo, and it goes to the admin review queue.
  - The admin publishes it to the owner as a decision; the owner responds.
- **Equipment:**
  - The asset list is filtered to the zone you're standing in.
  - Move equipment, nest components, report breakdowns, mark repaired.
- **Crew:**
  - Morning roster with −5 / −1 / +1 / +5 steppers.
  - Mid-day reallocation of crew between jobs.
- **Schedule:** a staff view of the same calendar.
- **Notifications** and **real-time updates** over WebSocket: changes show on every open screen.

## 4. Workforce & crew (from Service 5 DB)

### Personnel
- Every worker and volunteer: directory, filters, columns, bulk status, CSV export.
- Archive with a reason, restore, delete, re-employ.
- **Profile** has tabs for personal, family, residence, trade, health and history, plus a photo.
  - **Deployable to jobsites** checkbox. When unchecked, an "assigned zone or sub-zone" picker appears.
  - **Current work area** picker backed by map zones. Assignments follow zone renames and moves.
- **Print & export:** family roster (cards or table), table, CV / biodata.

### Workforce records tabs
- **Dashboard** (its own page since 2026-12-08: "Dashboard" right after Overview in Construction's sidebar, opened from the other workspaces it switches to Construction, D-43):
  - Total active, present on site, absent and on pass.
  - Birthday Celebrants of the next 7 days, in one row with photos.
  - Frequent Absentees (with contacts and leaders) beside **Tonight's Duty Roster** (2 columns, previous / today / next night).
  - Stale Task Alerts on their own row.
  - Today's status, where people are, and absences over the last 14 days.
- **Assignments:** today's assignments with photos, Generate Forms (job orders), Print Reports.
- **Departments:** Service 5's own screen.
- **ID Cards:** print selected cards, generate list.
- **Project Groups:** create with members and a signatory; area taken from map zones; change log; print one or all.
- **Visitations:**
  - Metrics, schedule and history with photos, groups and ministers.
  - Mark visits done; coverage; monthly sheets.
- **Reassign Volunteers:** target project, area and task; reason kept in history.
- **Attendance Gen:** attendance, meeting and roster sheets, with photos.
- **Update Forms:** prefilled or blank forms, with photos.
- **Archived Personnel:** with photos.
- **Areas & zones:**
  - Live list of map zones and sub-zones, with headcount per zone.
  - Link imported area names to zones.

### Operations tabs
- **Overnight Duty:** Service 5's own screen. Gen Week fills Monday to Sunday.
- **Duty History:** every roster, newest first; swap people on today's or future rosters.
- **Encoder:** Service 5's daily assignment encoder.
  - **Today** and **Tomorrow** tabs with their dates: update and re-issue today's job orders mid-day, or encode tomorrow's ahead.
  - Encode by Group Slip, Grid or Card.
  - Group quick-fill: choose the map zone and sub-zone (or type an area), the project and the task once; Fill group (Alt+A).
  - Slip bar: Previous slip (Alt+←), Slip X of Y, Save & next slip (Ctrl+Enter). ↑/↓ move between people's tasks; Ctrl+Shift+S saves what's typed.
  - Job-order printing (this group, all groups, all by signatory), under the print approval rule below.
- **Monthly Attendance**
- **OT Calculator** and **OT Entries:** Service 5's own screens.
- **Org Chart:** rebuilt; edit trade group and role; print job orders.
- **History Log:** snapshots and the change history.
- **Dependability:** reliability and versatility ranking, reliability badges, worker dossier.
- **Signatories:** Service 5's own screen.
- **Bulk Update**, **Pick Lists** (choices offered in forms), **Print** (print centre).

### Clinic ledger (module switch, off by default)
- Health episodes, clearance, clinic visits, vaccines (booster reminders), medications, contact tracing (a contact can become an episode), audit trail.

## 5. Printing (Service 5 parity)

Every workforce printout uses Service 5's own templates and print CSS (`frontend/public/print/s5print.js`, generated by `scripts/s5print/build.py`):

- Job orders: 4 per folio page, by all, project group or signatory, editable before printing.
- **Job Orders button and print approval:** a full-width Job Orders button under the sidebar's header (also in the phone menu) while anyone gets job orders or a request is waiting; J opens job orders from any page, even when the button is hidden: the Encoder for people who encode, otherwise the Print tab. People with **Approve job orders** (every Office Admin by default; grant it on the Access page to office staff) print directly. Anyone else who prints job orders asks first (**Ask to print**): approvers get a toast, a banner on every page listing what's waiting with one-click **Approve** / **Reject**, and a count on the button. Whoever asked is told the answer, and **Print now** appears for that exact batch (people, date, scope and signatory) once approved; a changed batch needs its own approval, and so does any change to what the job orders say (a mid-day task change, a status) after approval. The server enforces who may ask and who may decide; the print itself happens in the browser, so the rule guides the print view rather than locking the data.
- Volunteer & family roster, list & attendance generator, records update forms.
- Personnel directory by trade, by group and by housing.
- ID cards, profile sheets (family, attendance dossier, update form, assignment history).
- Visitation sheets (no logo), group rosters, monthly attendance.
- Project group reports, OT schedule, timesheet matrix, daily breakdown.
- Night duty roster, dependability roster, worker and project dossiers, present-volunteers sheet.

Five Service 5 screens run inside SiteMonitor: Departments, Overnight Duty, OT Calculator, OT Entries and Signatories. They save through SiteMonitor's API; no personnel data stays in the browser.

## 6. Navigation and usability

- Sidebar with categories that fold to an icon strip. Tabs appear as sidebar sub-items.
- **Guide (added 2026-12-10):** a short walkthrough built from each person's own permissions, offered once on the overview (and the Maytungkulin portal) and replayed any time with the **User Guide** button beside "Change password" (labelled in the sidebar, the phone menu and the portal; the folded sidebar keeps its map icon with the same name). It spotlights the real controls with Next, Back, Skip, Close, a step count and dots; arrow keys move, Escape closes and focus returns to where it was. A control that isn't on screen (not granted, nothing waiting, hidden on a phone) is skipped. It only opens pages and tabs: it saves no records and decides nothing. The one thing that can change is the remembered workspace: a step on Workforce or Operations opens Construction, as opening those pages always does (D-43). Finished or set aside is remembered per account on that device.
- **Page guides and the User Guide library (added 2026-12-11):** every page has a **Page guide** button (above the account in the sidebar; an icon in the folded sidebar and the phone top bar) that runs a tour of that page's own controls and tabs, with the same spotlight, keys and rules as the Guide. **User Guide** opens a library: Getting started, then every page guide of the open workspace plus the shared and administration pages, grouped as in the sidebar, with a search, a Done mark for finished guides and Start (which opens the page first). Record pages (a project, a zone, a work order) say which page to open them from. Guides have an id and a version; a new version shows as not done. Print and report pages have no guide. The Maytungkulin portal keeps the Getting started tour only. One registry (`frontend/src/components/tutorials.rs`) maps every route, so a new route cannot build without a decision on its guide.
  - Encoders: workspaces, Job Orders (J), Create Job Order, Today/Tomorrow, Update Worker Info, print approval requests. Approvers: the waiting count, the approval queue, direct printing, personal information changes. Maytungkulin: their own job orders, requests and profile, and that sensitive changes wait for approval. VIP: their projects, published reports, Financial (read-only).
- **Encoder quick actions (ManageWorkforce):** "+ Create Job Order" opens the encoder's group slip with the cursor in its first field (the same slip, validation and print approval as before); "Update Worker Info" finds anyone by name, A#, trade or group and opens the Personnel editor. Each encoder row has Edit info, and its name opens the same editor; Personnel rows have Edit info and a clickable name and A#.
- **Quick search (Ctrl+K / ⌘K)** on every page, including the Service 5 screens: pages, tabs and people (by name, A#, trade or group).
- **Phones:** bottom bar with four pages plus More, and a slide-out menu. Desktop, tablet and phone layouts are all tested.
- **PWA:** install to the home screen and work offline. Saves made offline are queued and sent when the signal returns; the queue is encrypted on HTTPS or localhost.
- **Two interface designs (Settings → Appearance, everyone, per account):** SiteMonitor Classic, the default, or macOS Golden Gate (system colours and type, capsule controls, light, dark or auto, and an optional desktop-style window on wide screens). Switching only changes attributes on the page root, so it is instant: no reload, remount or data request, and nothing typed is lost. The stored look is painted before the app loads. All pages share one set of colour tokens and components; see `docs/design-system/DESIGN_SYSTEM.md`.

## 7. Data, privacy and backups

- **Encryption at rest:** all personnel and workforce data is encrypted with AES-256-GCM. The key is `data/keys/personnel.key` or `SITEMONITOR_DATA_KEY`.
- **Encrypted exports:** workforce backups and whole-database packages (`.smpkg`) use PBKDF2 (600k rounds) + AES-256-GCM.
- **Settings → Backup DB / Restore DB / Daily Snapshot:**
  - A snapshot is taken nightly and before every import, restore, Start New Day or delete; you can go back to any of them.
- **Service 5 import:**
  - Accepts every backup generation: v1, v2, v3, v4, v11, `service5.db`, daily snapshots and encrypted `.agwcz` files.
  - Differential merge review: keep local, accept incoming, or smart merge, with a pre-merge checkpoint.
  - `parity-check` verifies field by field that nothing was dropped.
- **Settings → Estate data:** load sample data, or clear data (you type a word to confirm).
- **Git:** data, keys, dumps, backups and `.env` files are git-ignored and never committed.

## 8. Automations (estate local time, editable in Settings → General)

| Time | Job |
|---|---|
| 00:00 | Clears yesterday's crew numbers, queues the morning roster prompt, takes the nightly snapshot |
| 07:00 | Deadline warnings at 7 days and 48 hours; a "coming up" card for the owner |
| 07:30 | "Allocate Today's Crew" prompt to the admin |
| 17:00 | Owner's daily digest |

The admin can run any job on demand through `POST /api/admin/jobs/{job}/run`.

## 9. Deployment and operations

- **Windows:** portable PostgreSQL on port 54329; `scripts/start-windows.ps1` starts PostgreSQL and the app. Production mode is `SITEMONITOR_PRODUCTION=1`.
- **Synology NAS:**
  - `deploy-to-nas.py` wizard with a Docker/Compose setup.
  - Builds the WASM frontend on the PC and the Linux backend on the NAS.
  - Keeps credentials and data across updates.
- **Build:** `node scripts/build.mjs` produces the `target/` folder. It's safe to delete; rebuilding takes about 3 minutes.

## 10. Size and tests

- **Backend:** about 80 API routes across auth, estate/map, projects (work items), photos/callouts, decisions, agenda, equipment (assets), manpower, workers, workforce records, settings and admin jobs.
- **Frontend pages:** Home, Zone, Project, Handover, Agenda, Crew, Equipment, Decisions, Map Studio, People, Assignments, Personnel, Workforce, Operations, Clinic, Access, Settings, History.
- **Tests:**
  - 141 Playwright end-to-end tests in 22 spec files, giving 159 runs because the print and map checks also run in WebKit.
  - 52 Rust unit tests.
  - Last full run: all green after the duty-swap test fix.

## 11. Construction and Maintenance workspaces (added 2026-12-02, branch `feature/workspaces`)

Switched on in **Access > Modules** (off by default; while off, everything above is unchanged). Each person sees the workspaces they're allowed and switches between them; Construction keeps every page, report and job listed above. Workforce records, Operations and the workforce dashboard belong to Construction (D-43): Maintenance's and Financial's sidebars and quick search leave them out, a link to one opens Construction, and switching away from one goes to the overview. Someone without the Construction workspace finds them under Shared services.

Financial's sidebar lists Overview, Ledger, BOQ, Purchases, Costing, Review and Audit, plus Encode receipts and Import for those who may record. Ledger, BOQ, Purchases and Costing open a project at that page: the only active project straight away, a choice (last-opened first) when there are several, and the overview's New project and Import a backup when there are none.

| Maintenance page | What it does |
|---|---|
| Dashboard | Its own page, right below the overview in Maintenance's sidebar (the overview is unchanged). Counts of open concerns (P1/P2 highlighted), repairs under way, repairs waiting, overdue work and open incidents; every zone the person may see, worst first, with its sub-zones folded under it: red for an open P1/P2, overdue work or a failed check, amber for anything else open, green when clear; its monitor and last inspection; and a link from each zone to its concerns or work orders. Also the repair pipeline by stage, and today's rounds with zones that have no monitor |
| Monitor assignments | Effective-dated zone and sub-zone monitors; daily coverage with gaps and overlaps |
| Paper forms | Numbered SM-F01 inspection forms: issue, print, return, void, missing; serials never reused. SM-F03 zone consolidation per period |
| Inspections | Encode returned checklists as written; review by someone else; corrections as new revisions |
| Concerns | Maintenance issues in the same registry as Construction issues, kept out of Construction and the owner's view unless sent to the owner's queue |
| Work orders | Assignment vs. actual contributions; independent verification; reopen and cancel with reasons |
| Equipment care | Pools, elevators, UPS, gensets, water purification on the shared equipment registry: approved limits, readings, service, preventive plans |
| Emergency response | Night incidents tied to the Overnight Duty roster; morning turnover (restricted) |
| Alerts & reports | Deduplicated, escalating alerts, with critical ones shown as a banner in both workspaces; 06:00, 18:00, weekly and monthly snapshots with revisions, second-person approval and CSV export |

- **Permissions:** 16 more (44 in all, with Approve job orders): AccessConstruction, AccessMaintenance, and 14 maintenance permissions that are off by default for every role and can never be given to the owner. Site Monitors see only their zones.
- **Automations:** while the module is on, an alert check every 5 minutes and maintenance snapshots at 06:00 and 18:00 (plus weekly on Mondays and monthly on the 1st). The jobs in section 8 are unchanged.
- **Tests:** specs 24 to 34 (workspaces, each maintenance phase, an authorization sweep over every maintenance endpoint, a backup and restore drill, the readiness audit fixes, and every Maintenance page and tab opened from the sidebar by the Office Admin, a Site Monitor and the owner); spec 35 for first-time setup, the administrator boundary, restore without sign-in and private-file caching; spec 36 for both interface designs on every route; 76 Rust unit tests.
- **Operating it:** [maintenance/RUNBOOK.md](maintenance/RUNBOOK.md) (grants, upgrade, rollback, backups, pilot, open decisions). Progress and verification: [maintenance/PROGRESS.md](maintenance/PROGRESS.md).

## 12. Infractions & discipline (added 2026-12-08)

"Infractions" in the sidebar (Shared services, every workspace) for anyone with View infractions. Online only; nothing is queued offline. No AI or OCR: statements are typed by people.

| Page | What it does |
|---|---|
| Cases | Search by reference, location or person; filter by status, category, severity, dates, archived; paged. New case: date of the incident and of the report, location, category, severity (Light, Less grave, Grave, Very grave), reporter, description, remarks; reference IDM-year-number |
| Case detail | Tag many people from Personnel with a role (Respondent, Witness, Reporter, Other). Each respondent has their own finding (Pending, Confirmed, Cleared, Dismissed, Overturned, reasons required) and their own disciplinary actions (proposed, approved or rejected by a second person, implemented, completed, with dates). Status moves follow the lifecycle Reported → Investigation → Findings → Action approval → Implementation → Closed, with dismissal and reopening by reason. Archive when closed. History of every change |
| Statements | Upload the handwritten original (PDF, JPEG, PNG or WebP, up to 25 MB, checked by its bytes); show it on demand beside the typed transcription, with zoom for pictures and the browser's page controls for PDFs. Insert [unreadable] marks; every save is a revision kept for good; a second person verifies; an edit makes it a draft again |
| Person history | Every case a person was tagged in, any role, with their finding and actions; with View repeat infractions, the 30/90/180/365-day counts and threshold alerts. Linked from the personnel profile |
| Repeat | People by confirmed cases in the chosen window, with a drill-down to exactly the counted cases |
| Settings | Categories (with a default severity), action types and repeat thresholds; deactivate rather than delete |
| Print | Case summary, person history and statement (marked NOT VERIFIED while a draft), each with Confidential, who printed and when |

- **Permissions:** 10 more (62 in all), group "Infractions & discipline", off for every role: View, Record, Decide findings, Approve discipline, Manage settings, View evidence, Transcribe, Verify, Print, View repeat infractions. The owner may hold only the four reading ones; a Maytungkulin none.
- **Privacy:** descriptions, reasons and transcriptions are sealed with the personnel key, and so is every uploaded original on disk; originals are served only through an authorized, logged route; threshold notifications carry no name or case detail.
- **Nightly:** at the roster reset time, repeat-threshold marks are re-checked so a count that ages out of its window clears.
- **Tests:** 18 Rust tests (permission matrix of 35 routes × 5 roles, independent findings, repeat counts against the shared rule, transcription revisions, file checks, the backup round trip); specs 70 (the whole journey, and the encrypted backup, Clear data and restore of cases, audit and original files) and 71 (access, and both designs at 375 px and desktop).
- **Progress and evidence:** [merge/infraction-management/PROGRESS.md](merge/infraction-management/PROGRESS.md).

---

## Audit notes (things to know)

1. **Not committed yet.** The latest batch is only in the working tree:
   - Deployable-to-jobsites and zone assignment, with the `m20261126_000010_worker_deployment` migration.
   - Map zoom, pan and aspect ratio.
   - Zone sync (`workforce_zones.rs`).
   - The 2-column duty roster.
   - Specs 21 and 22, and the duty-swap test fix.
2. **The README's test count is stale.** It says "107 end-to-end tests in 16 files"; there are now 141 tests (159 runs) in 22 files.
3. **Frontend unit tests don't build on the host.** This is pre-existing: `uuid::new_v4` isn't available off WASM. Frontend logic is covered by the e2e tests instead.
4. **The Clinic module ships switched off.** Turn it on in **Access → Modules** if it's needed.
5. **Two Service 5 quirks are kept on purpose:**
   - Departments cards show "/ 0 present", as in Service 5.
   - Monthly attendance sheets print without marks typed into Service 5's sheet screen.
6. **The NAS deployment** has been prepared but not yet verified on the actual NAS.
