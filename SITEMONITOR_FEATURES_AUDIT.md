# SiteMonitor: Features Audit

**Date:** 5 December 2026. **Branch:** `feature/user-accounts` at `65ce1a5`, plus uncommitted work in the working tree (marked **[working tree]** below).

**Purpose:** a complete, code-verified inventory of what SiteMonitor does today, so another app can be merged into it.

**How this was done:**
- The code was read area by area: Construction, Workforce (Service 5), Maintenance, and the platform underneath them.
- Every feature below cites the file that implements it.
- The serious risks in section 9 were re-checked by hand; those carry a ✔.
- The docs (README, `docs/FEATURES.md`) were used only as a starting point. Where they disagree with the code, the code wins (see section 10).

---

## 1. At a glance

| | |
|---|---|
| **What it is** | One installable web app (PWA) for running a private estate. It has three areas: **Construction** (projects on a live estate map, plus an owner portal), **Maintenance** (paper-form inspections, then concerns, work orders and verification, plus preventive care, incidents and alerts) and **Workforce** (the legacy *Service 5* app, merged in: personnel, assignments, duty, overtime, visitations, clinic, printing, job orders). |
| **Name on screen** | "Service 5 Management", renamed 5 Dec 2026. The repository and code still say SiteMonitor. |
| **Stack** | Rust everywhere. Backend: Axum 0.8, SeaORM 1.1, PostgreSQL. Frontend: Dioxus 0.7.10 compiled to WebAssembly, with Tailwind. `shared` crate for types and permissions. |
| **Size** | About 48,000 lines of Rust (backend 17.5k, frontend 25.3k, shared 5.3k). About 16,600 lines of embedded legacy Service 5 JS/HTML (`frontend/public/print/`). About 6,900 lines of end-to-end tests. |
| **Roles** | 3: Owner (`VipClient`), Office Admin, Site Monitor. |
| **Permissions** | 44, in 10 groups. Role defaults plus per-person overrides. |
| **Workspaces** | 2: Construction and Maintenance. Each can be switched on or off, and each has its own entry permission. |
| **Pages** | 28 front-end routes. |
| **API** | About 160 routes under `/api`, plus a WebSocket at `/ws`. |
| **Database** | 21 migrations and 56 tables. |
| **Designs** | 2, chosen per person: *SiteMonitor Classic* and *macOS Golden Gate* (light/dark/auto). |
| **Tests** | 37 Playwright specs with about 217 tests, plus Rust unit tests in the backend, shared and frontend. |
| **Deployment** | Docker on a NAS (Postgres 16 + app), a deploy wizard with rollback, and a CI smoke test. Locally, `scripts/start-windows.ps1`. |
| **History** | 37 commits from 7 Nov to 5 Dec 2026. |

**Milestones:**
1. Estate schema and owner portal.
2. Real logins and the access matrix (19 Nov).
3. Service 5 database merge (19–22 Nov).
4. Construction/Maintenance workspaces (1 Dec).
5. Maintenance phases 1–7 (1–2 Dec).
6. First-time setup and the two designs (4 Dec).
7. App renamed (5 Dec).

**Uncommitted [working tree]:**
- the Maintenance **Dashboard** page;
- **Job Orders** quick button, J shortcut and print approval (migration `000021`, the `ApproveJobOrders` permission);
- the Encoder's Today/Tomorrow tabs and zone quick-fill.

These compile and their tests pass (specs 10, 18, 24, 31, 34, 36 and 37 were run on 5 Dec 2026), but they are not on any branch yet. **Commit them before starting a merge.**

---

## 2. Roles and permissions

**Roles** (`shared/src/models.rs:21`):
- **Owner (VipClient):** sees the Showcase, answers decisions, signs off handovers, books Quiet Days. Can never get Maintenance permissions, whatever is ticked (`shared/src/access.rs:266`).
- **Site Monitor:** field staff, limited to the zones on their account and the zones inside them (`access.rs:326`, `backend/src/state.rs:46-78`).
- **Office Admin:** everything by default.

**How permissions combine** (`access.rs:262`): effective = role defaults − revoked + granted.
- Changes are made on the **Access** page, a matrix that saves all at once and asks for confirmation on sensitive grants (`frontend/src/views/access.rs`).
- The server enforces permissions with `require`, `require_zone`, `require_domain` and `require_job` (`backend/src/state.rs:34-78`).
- `ManageClinic` is removed from everyone while the Clinic module is off (`backend/src/convert.rs:40-50`).

Legend: V = Owner, S = Site Monitor, O = Office Admin. * = sensitive (confirmed before saving). † = Maintenance: off for everyone by default, never for the owner.

| Group | Permission (label) | Default |
|---|---|---|
| Projects | ManageProjects (Create & edit projects), UpdateProgress, SignOffProjects | O; S,O; V |
| Photos | UploadPhotos, ManagePhotoNotes (answer & resolve), CommentOnPhotos (pin notes) | S,O; S,O; V |
| Crew & equipment | ManageCrew, OperateEquipment (move & report), ManageEquipment (add/edit/retire) | S,O; S,O; O |
| Workforce (Service 5) | ManageWorkforce* (assignments, personnel, groups), ManageClinic* (clinic ledger), ViewWorkforceReports, ManageDuty, ManageOvertime, ManageVisitations, ManageSignatories, PrintWorkforce (print centre), ApproveJobOrders **[working tree]**, BackupWorkforce* | all O (Clinic only while the module is on) |
| Issues & decisions | RaiseIssues, PublishDecisions (send to owner), AnswerDecisions | S,O; O; V |
| Schedule | ManageSchedule, BookQuietDays | S,O; V |
| Map | ManageMap | O |
| Administration | ManagePeople* (add people, reset passwords), ManageAccess* (this matrix), ManageSettings* | O |
| Workspaces | AccessConstruction, AccessMaintenance | V,S,O |
| Maintenance † | ViewMaintenance, AssignMonitors, ManageInspectionTemplates, IssueForms, EncodeInspections, ReviewInspections, ManageIssues, AssignWork, LogWork, VerifyWork, ManagePlans, RecordReadings, ViewIncidents, ManageIncidents | none |

A unit test checks that every permission sits in exactly one group (`access.rs:381`).

---

## 3. Platform and app shell

### Accounts and sign-in (`backend/src/auth.rs`, `backend/src/setup.rs`, `backend/src/routes/users.rs`)
- **First-time setup:** a fresh install has no accounts.
  - A one-time code (16 characters, lasts 1 hour, single use) is written to `data/setup-code.txt`.
  - The setup screen creates the first administrator with it and signs them in.
  - In production it requires HTTPS.
  - The one-row `installation_setup` table and a lock make sure only one request wins.
- **Sign-in:** by username.
  - Passwords are hashed with Argon2. Unknown usernames take the same time, so usernames can't be probed.
  - Sessions use a random 32-byte token, stored only as a hash, in an HttpOnly cookie or a Bearer header. They last 14 days and slide forward hourly.
  - After 5 failures a username is locked for 15 minutes (held in memory).
- **Password rules:** 8–128 characters, not the username, not one repeated character (`access.rs:302`).
  - A forced password change blocks everything else until done.
  - Office resets issue a temporary password such as `kite-7342-amber` and sign the person out.
- **Safeguards:**
  - Someone with "Add people" but not "Change access" can't create or reset an admin.
  - The last full administrator can't be removed.
  - A role change resets that person's overrides; deactivating someone ends their sessions.
  - Every change is written to the `access_audit` table.
- **Command line:** `set-password` (recovery), `reset`, `reset-sample` (demo accounts; refused in production), `audit-data`, `parity-check` (`backend/src/main.rs:82-123`).

### Shell and navigation (`frontend/src/main.rs`)
- **Sidebar:**
  - Per-role menu (`nav_for`, `main.rs:380-497`): one for the owner, one for staff with workspaces on (current workspace, then "Shared services"), one for staff with workspaces off, then "System & admin".
  - It folds, and remembers that per device. Categories collapse.
- **Workspace switcher** under the brand. The choice is remembered per account (`PUT /auth/workspace`). Pages are pinned to their workspace (`MaintGate`, `use_construction_page`).
- **Phones:** top bar, drawer, a 4-tab bottom bar and a "More" sheet.
- **Ctrl/⌘+K quick search** over pages, tabs and people; embedded legacy pages can open it too.
- **J** opens job orders from any page **[working tree]**.
- **Banners:**
  - **Offline:** you're offline, or saves are waiting.
  - **Critical alerts:** Maintenance P1 and P2.
  - **Job orders waiting for approval** **[working tree]**.
- **Appearance** (Settings → Appearance; `services/appearance.rs`):
  - Design (Classic / Golden Gate), Colour (Light/Dark/Auto, Golden Gate only), Window (Full screen/Desktop).
  - Saved to the account and cached locally, so the first paint is already right.
  - Rule: colour only through design tokens. Golden Gate-specific rules live in one scoped block in `frontend/styles/input.css`.

### Pages (front-end routes, `main.rs:35-92`)
| Path | Who |
|---|---|
| `/`, `/zones/:id`, `/handover/:id`, `/agenda`, `/archive`, `/projects/:id` | anyone signed in (the server filters the data) |
| `/crew`, `/equipment`, `/decisions` | staff (role check) |
| `/map-studio` | ManageMap |
| `/people` | ManagePeople |
| `/access` | ManageAccess |
| `/assignments`, `/personnel` | ManageWorkforce or ManageCrew |
| `/workforce`, `/operations` | any of its tabs' permissions, in the Construction workspace |
| `/clinic` | ManageClinic |
| `/settings` | everyone (only Appearance without ManageSettings) |
| `/maintenance/{dashboard, monitors, forms, inspections, concerns, work-orders, equipment-care, emergency, alerts-reports}` | Maintenance workspace + AccessMaintenance + a Maintenance permission; Emergency also opens with only the incident permissions. `dashboard` is **[working tree]** |

### Live updates, offline and PWA
- **WebSocket hub** (`backend/src/ws.rs`, `shared/src/ws.rs`). Messages are routed by **role**.
  - Silent `DataChanged{scopes}` messages tell screens to reload. The 12 scopes are Map, WorkItems, Assets, Decisions, Agenda, Notifications, Photos, Users, Settings, Workforce, Maintenance (staff only) and JobOrders (staff only).
  - It reconnects with backoff, and a device ignores the echo of its own changes (`x-client-id`).
- **Offline writes** (`frontend/src/services/sync.rs`, `offline_queue.rs`):
  - Staff saves made through `sync::mutate` are queued in IndexedDB, encrypted with AES-GCM over HTTPS.
  - They are replayed in order, and only for the same user.
  - Maintenance pages don't use the queue.
- **PWA** (`frontend/public/sw.js`):
  - The app shell and uploads are cached; `/api` and `/ws` never are.
  - Cached uploads are cleared at sign-out.
  - Installable (standalone display).

### Notifications and automation (`backend/src/services/scheduler.rs`)
- Deduplicated notices (`create_notice`), and a timeline per project (`log_timeline`).
- **Construction jobs:**
  - midnight crew reset to zero, with a 07:30 crew prompt;
  - deadline warnings at 7 days and 48 hours;
  - owner "coming up" cards;
  - a 17:00 daily digest;
  - a daily workforce snapshot.
  - Settings can run any job on demand.
- **Maintenance jobs:** hourly preventive-task generation, an alert sweep every 5 minutes, and scheduled report snapshots.

---

## 4. Construction workspace (and the owner portal)

### Estate map and zones
- **Interactive map** for everyone:
  - Zoom, pan, full screen, drill-down breadcrumbs.
  - Zones coloured by live status, with the reason on hover.
  - A layer toggle: "Homes & gardens" or "Utilities & work areas".
  - Evidence: `components/estate_map.rs:80-390`.
- **Live zone status** (`services/status.rs:58-216`):
  - Rolls up from sub-zones.
  - Inputs: broken equipment, decisions waiting, open photo notes, sign-off pending, paused work, Quiet Day conflicts.
  - Utility and contractor zones also get an "In short" summary: equipment health, battery array, material delays.
- **Zone page:** sub-zones, projects, upkeep, crew and leaders, equipment, merged history, archived jobs. Staff also get Move equipment and Report buttons (`views/vip/project_document.rs:520-686`).
- **Map Studio** (ManageMap):
  - Draw zones and sub-zones with snapping and corner editing; rename, retype, archive.
  - Nesting is enforced (a sub-zone must sit inside its parent).
  - Base maps up to 60 MB / 120 MP; zoom tiles are cut automatically; version history and switching between versions.
  - Evidence: `views/admin_map_studio.rs`, `routes/estate.rs`, `services/media.rs`.
- **Site Monitor zone assignment** (ManagePeople): `views/people.rs:124-206`.

### Projects, phases and progress
- **Three work types:** Capital project (weighted phases), Routine maintenance (recurring, one tap), Reactive repair (`models.rs:303-311`).
- **Create and edit** (ManageProjects):
  - Zone, status, target date, personnel (free text, or Service 5 group leaders), and 1–30 phases totalling 100%.
  - Finished phases are locked.
  - The "target handover" schedule item stays in step with the deadline.
  - Cancel needs a reason; delete only works when there is no progress.
  - Evidence: `routes/work_items.rs:212-555`, `views/project_editor.rs`.
- **Log a delay** (UpdateProgress): 1–90 days with a category; moves the deadline and writes to the timeline.
- **Complete a phase** (UpdateProgress, in zone):
  - Optional proof photo; progress is weighted.
  - The last phase holds the project at **99% (waiting for sign-off)** and compiles the handover report (`services/progress.rs`).
- **Workspace assignment:** Capital goes to Construction and Routine to Maintenance. A Repair takes the open workspace, or goes to an admin review queue (`services/domains.rs`, Settings → Workspaces).

### Photos and owner notes
- **Upload** (UploadPhotos): the first photo becomes "before". The uploader can delete their own; ManageProjects can delete any.
- **Owner:** pins notes on photos (CommentOnPhotos) and acknowledges new photos.
- **Staff:** mark a note as checking, then reply and resolve (ManagePhotoNotes).
- Evidence: `routes/photos.rs`, `components/photo_annotator.rs`.

### Decisions (field report → office → owner)
- **Report** (RaiseIssues, in zone): a field report with a private photo. The reporter can edit it while it is a draft or "needs details".
- **Office inbox** (PublishDecisions):
  - Approve, decline, hold, ask for details, reopen.
  - Publish to the owner, optionally with Option A/B (required for design decisions).
  - Delete before the owner answers.
- **Owner answers** (AnswerDecisions): approve A or B, or acknowledge.
- **Who sees what:** the office sees everything, the owner only what was sent, the reporter only their own.
- Evidence: `routes/decisions.rs`, `views/staff/decision_pipeline.rs`.

### Schedule and Quiet Days
- **Staff scheduler** (ManageSchedule):
  - Week board with drag to reschedule.
  - Noise levels and machinery bookings.
  - A queue of Quiet Day conflicts, and a warning when one machine is booked in two zones.
- **Owner agenda:** 45 days ahead, plus "coming up" cards.
- **Quiet Day** (BookQuietDays): flags noisy or utility-cut work, pauses the linked projects and alerts staff.
- Evidence: `routes/agenda.rs`, `services/agenda.rs`, `views/agenda_view.rs`.

### Equipment and crew
- **Equipment** (`routes/assets.rs`, `views/staff/asset_ops.rs`):
  - Register, edit, retire (ManageEquipment).
  - Field actions (OperateEquipment): "where are you?" list; move with nested parts (logged); attach and detach parts; report a breakdown, which can delay or pause a project and alerts the owner on a full stoppage; mark repaired.
- **Crew** (ManageCrew; `routes/manpower.rs`, `views/staff/manpower_manager.rs`):
  - Morning roster with ±1/±5 buttons; the draft survives a reload.
  - "Use N" fills from the linked Service 5 group.
  - Mid-day transfers with quick reasons; every change goes in a ledger.

### Owner portal and handover
- **Owner home:** live strip, today card, **Action Center** (decisions, sign-offs, photo updates, notices; hidden when empty), map, live feed, photo strip, project cards (`views/home.rs`, `components/vip_action_center.rs`).
- **Handover report** (SignOffProjects): before/after slider, planned vs actual date, delay audit, built-in equipment. Accept is blocked while photo notes are open (`components/handover_report.rs`).
- **Staff home:** setup checklist, stat tiles, quick actions, Quiet Day alert, notes to answer, active jobs.
- **History:** completed and cancelled projects and archived zones, with search (`views/archive.rs`).

---

## 5. Maintenance workspace

Every Maintenance endpoint sits behind one gate: the Workspaces module must be on, the person needs AccessMaintenance, and the owner is always refused. Each handler then checks its own permission and the person's zones (`routes/maint/mod.rs:128-181`).

| Page | What it does | Permissions | Evidence |
|---|---|---|---|
| **Dashboard** **[working tree]** | Every zone with its sub-zones nested, worst first: open concerns by P1–P4, repairs by stage, overdue items, today's rounds, missing forms, encodings waiting for review, last inspection, today's monitor, open incidents. Each zone links to filtered Concerns or Work orders. | any Maintenance reader | `routes/maint/alerts.rs:641-723`, `views/maint/dashboard.rs` |
| **Monitors** | Dated monitor assignments for zones and sub-zones, with backups. Two primary monitors for one zone and time are refused. Ending one needs a reason. Daily coverage shows gaps and overlaps. | AssignMonitors (write), reader | `routes/maint/foundation.rs:75-187` |
| **Forms** (Inspections, Register, Zone consolidation, Checklists, Schedules) | Versioned checklist templates; daily/weekly schedules per zone; generate up to 31 days of inspections. Issue numbered **SM-F01** forms (`SM-F01-YYYY-n`, up to 200 per batch); print, reprint with a reason, return (keeps the real time), void (number never reused), mark missing, event log. **SM-F03** zone consolidation, frozen when recorded. | ManageInspectionTemplates, IssueForms, ReviewInspections | `foundation.rs:192-735`, `consolidation.rs` |
| **Inspections** | Encode a returned SM-F01: a blank line is never taken as OK; N/A and "not inspected" need a reason. On submit, each defect becomes or joins a concern, in one transaction. Review: accept, or return for correction (new revision). Nobody reviews their own encoding. | EncodeInspections, ReviewInspections | `routes/maint/inspections.rs` |
| **Concerns** (SM-F02) | Encode slips; duplicate suggestions (same zone, parent zone or equipment); triage (priority, owner, target date, with reason and history); send to the owner's decision queue, and the office can withdraw it; close with a disposition (blocked while work is live). | EncodeInspections, ManageIssues, PublishDecisions | `routes/maint/concerns.rs` |
| **Work orders** (SM-F04/05/06) | Numbered `WO-YYYY-n`, covering one or more concerns in a zone. Statuses, crew, reopen, cancel. Each person's contribution and materials are logged. Complete needs results and at least one contribution. **Verification** must come from someone who didn't do or lead the work. Printable packet; a person's work history feeds their personnel dossier. | AssignWork, LogWork, VerifyWork, ManageIssues | `routes/maint/work.rs` |
| **Equipment care** (SM-F08/09/10/11) | Profiles for pool, elevator, UPS, genset, water purification and others. Versioned reading limits approved by a named operator. Readings checked against the limits in force at the time, with retests. Service records: a breakdown takes equipment out of service; return needs a named authorizer. Preventive plans every N days, checked against Quiet Days; tasks Done, Deferred or Missed automatically. Printable log sheets. | ManagePlans, RecordReadings | `routes/maint/assets.rs` |
| **Emergency** (SM-F07/F12) | Incidents recorded against the duty night (which crosses midnight), with a snapshot of the Overnight Duty roster and a flag for anything outside rostered hours. Timeline steps in order; corrections need a note. Create a repair concern from an incident. Duty turnover lists open incidents; someone other than the writer acknowledges it. | ViewIncidents, ManageIncidents | `routes/maint/incidents.rs`, `shared/src/incidents.rs` |
| **Alerts & reports** | 14 alert rules swept every 5 minutes, one alert per rule, record and period. Escalation is counted from the first appearance; alerts resolve when the condition clears. Acknowledge, or snooze up to 7 days (not P1). Critical banner in both workspaces. Live 7-day figures. Report snapshots at 06:00, 18:00, Monday 07:00 and the 1st at 08:00, caught up after downtime; revisions need a reason; a second person approves; CSV export (formula-safe). | readers; snapshots office only | `routes/maint/alerts.rs`, `shared/src/maint_alerts.rs` |

**The main chain:** inspection defect or F02 slip → concern **Open** → **Assigned** (after triage) → work order **AwaitingAssessment** → **Assigned** → **InProgress** (or a waiting state, or **Mitigated**) → **AwaitingVerification** → **Closed**, or **FailedVerification** and back to work.
- A closed work order can be reopened; any open one can be cancelled.
- A concern's status follows its work orders (`shared/src/maintenance.rs:1064-1092`).
- Incidents go Open → Responding → Mitigated → Closed, and each step needs its time and notes.

**Paper forms:**
- **F01:** full serial register, print and encoding.
- **F02:** encoding only, with a hand-typed but unique serial and no print template.
- **F03, F04/05/06, F07, F08/09/10, F11, F12:** recorded and printable from the record.

**Maintenance has no overview page of its own.** It reuses Home/Today filtered to the Maintenance workspace, which shows routine-maintenance projects and schedule items. The file `views/maint/overview.rs` is actually the Alerts & reports page.

---

## 6. Workforce (Service 5, merged in)

**N** = a native Rust/Dioxus screen. **L** = an embedded legacy Service 5 page (iframe from `frontend/public/print/s5view-*.html`) or a legacy print template (`S5Print.*` in `frontend/public/print/s5print.js`). The tabs are listed in `frontend/src/views/mod.rs:39-74` and gated by `tab_permission`.

### Personnel (`/personnel`; ManageWorkforce or ManageCrew)
- **Directory (N):** filters, column choice, search, status buttons, bulk actions (status, reassign, archive, restore, delete), CSV/XLSX export.
- **Add/edit person (N):** includes "deployable to jobsites" and an assigned zone.
- **Profile (N, with L prints):** 5 tabs, previous/next, re-employ, children and medications. Prints the family info, attendance dossier and update form. Health fields need ManageClinic.
- **Start New Day (N):** tomorrow's staged plans become today's, after a snapshot.
- **Print & Export dialog:** field picker (N), layouts, CSV and Excel (L print).

### Workforce records (`/workforce`)
| Tab | Kind | Permission |
|---|---|---|
| Dashboard: counts, birthdays in the next 7 days, frequent absentees, tonight's duty, stale tasks, charts | N | ViewWorkforceReports |
| Assignments: 3 views, paging, read-only past days from the attendance log; "Encoder mode" button | N (+L reports) | ManageWorkforce |
| Departments | L | ViewWorkforceReports |
| ID Cards: tick people, print cards or a list | N + L print | PrintWorkforce |
| Project Groups: create, members, link to a project, change log | N (+L print) | ManageWorkforce |
| Visitations: schedule, history, coverage, groups and members, monthly sheets | N (+L sheets) | ManageVisitations |
| Reassign Volunteers, Archived Personnel (archive / re-employ) | N | ManageWorkforce |
| Attendance Gen, Update Forms | N dialogs + L print | PrintWorkforce |
| Areas & zones: live zone tree with headcounts; map imported area names to zones | N | ManageWorkforce |

### Operations (`/operations`)
| Tab | Kind | Permission |
|---|---|---|
| Overnight Duty (Gen Week) | L | ManageDuty |
| Duty History: month view, swaps | N | ManageDuty |
| **Encoder**: Today/Tomorrow tabs **[working tree]**; Group slip, Grid, Card; zone/sub-zone quick-fill (Alt+A) **[working tree]**; slip bar and shortcuts (Ctrl+Enter, Alt+←/→, ↑/↓, Ctrl+Shift+S); job-order printing | N | ManageWorkforce |
| Monthly Attendance | N | ManageWorkforce |
| OT Calculator, OT Entries (Load Yesterday) | L | ManageOvertime |
| Org Chart: edit trade group and role; print job orders | N | ViewWorkforceReports (edit: ManageWorkforce) |
| History Log, Dependability, project roster history | N (+L prints) | ViewWorkforceReports |
| Signatories | L | ManageSignatories |
| Bulk Update (paste names), Pick Lists | N | ManageWorkforce |
| Print: job orders 4 per folio page, by everyone, by project group or by signatory | N + L | PrintWorkforce |

### Job orders and print approval **[working tree]**
- **Job Orders button:** full width at the top of the sidebar while anyone gets job orders or a request is waiting, with a count.
  - **J** opens the Encoder (for people who encode) or the Print tab.
- **Who prints directly:** people with **ApproveJobOrders** (Office Admins by default).
- **Everyone else** sees **Ask to print** instead of Print.
  - Approvers get a pop-up notice, a banner on every page with one-click **Approve/Reject**, and the count.
  - Whoever asked is told the answer.
- **What an approval covers:** that exact batch (people, date, scope, signatory) **and what the job orders say** (a fingerprint). A mid-day task change needs a new approval.
- **Server side:** it enforces who may ask and who may decide. The printing itself happens in the browser.
- Evidence: `views/job_orders.rs`, `routes/job_orders.rs`, `shared/src/job_orders.rs`.

### Clinic (`/clinic`; ManageClinic; module off by default)
- Health episodes with day 8/10/14 checks, clearance, visits, vaccines with booster alerts, medications, contact tracing (can open an episode), and a read-only audit trail.
- Every clinic change is audited (`views/clinic.rs`, `routes/workforce.rs:706`).

### Importing and merging Service 5 data (BackupWorkforce; Settings → Backup DB / Restore DB / Daily Snapshot)
- **Accepted formats:** every legacy JSON generation (v1–v11), `.agwcz` encrypted packages, `service5.db` (SQLite), and SiteMonitor's own export (`services/workforce.rs`).
- **Merge review:** new people, newer sections, collisions within 60 seconds. Each one: keep local, accept incoming, or smart-merge (`services/sync_merge.rs`, `views/sync_review.rs`).
- **Safety:** Replace mode, "never wipe an empty part", selective backup, a snapshot before every change, and the `parity-check` command.

### Offline, live and sample data
- Status, reassign, profile, records and Tomorrow encoding go through the offline queue.
- Live refresh comes through the Workforce scope.
- Sample data: 16 made-up people plus every list, linked to the sample zones and projects (`services/workforce_sample.rs`).

---

## 7. Data protection, backup and restore

- **Encryption at rest** (`backend/src/services/vault.rs`):
  - Personnel data (workers, workforce lists, snapshots) is sealed with AES-256-GCM.
  - The key comes from `SITEMONITOR_DATA_KEY` or `DATA_KEY_FILE`, created on first start. Back it up.
  - Older plaintext is sealed at startup; `audit-data` counts any rows left.
- **Database package** (`backend/src/services/package.rs`; ManageSettings + BackupWorkforce):
  - An `.agwcz` file sealed with a passphrase (PBKDF2, 600k rounds, then AES-256-GCM).
  - Contents: 49 estate and maintenance tables plus `job_order_requests`, settings, the workforce export and every upload. Accounts are included as history only.
  - Restore checks the schema version against `RESTORABLE_OLDER` and takes a workforce snapshot first.
  - Accounts that are new to this install arrive deactivated with no password.
- **Workforce snapshots:** daily, and before risky changes. The newest 14 are kept.
- **Estate data in Settings:** Clear, or Load sample (both kept in production).
- **Privacy:** don't commit data, the database, keys, dumps, backups or uploads (`CLAUDE.md`, `.gitignore`).

---

## 8. Deployment, operations and tests

- **Container** (`Dockerfile`, `docker-compose.yml`, `docker/entrypoint.sh`):
  - The backend is built in Docker; the WebAssembly is built on the workstation.
  - Runs as a non-root user, with a read-only filesystem, no capabilities and no-new-privileges.
  - Health checks: `/api/ready` (`SELECT 1`) and `/api/health` (version).
  - The time zone is `Asia/Singapore`.
- **NAS deploy:** `deploy-to-nas.py` (with `.bat`/`.sh` wrappers), supporting prepare-only, SSH deploy and rollback.
- **CI:** `.github/workflows/nas-container.yml` runs backend binary tests and the deploy helper's tests, builds the image and runs `scripts/smoke-nas.py` (setup code, restart, database down).
- **Environment variables:**
  - App: `DATABASE_URL`, `PORT` (8737), `STATIC_DIR`, `UPLOAD_DIR`, `DATA_KEY_FILE`, `SITEMONITOR_DATA_KEY`, `SITEMONITOR_DEMO`, `SITEMONITOR_PRODUCTION`, `SITEMONITOR_SECURE_COOKIES`, `RUST_LOG`, `TZ`.
  - Compose: `POSTGRES_PASSWORD`, `SITEMONITOR_IMAGE/PORT/BIND_IP`.
- **Limits:**
  - Request bodies: 90 MB in general, 512 MB for workforce import, 1 GiB for restore.
  - Images: 60 MB; map tiles up to 120 MP.
  - Uploads are served only to signed-in users.
  - Same-origin only (no CORS).
- **Local tools:** `scripts/start-windows.ps1` (live), `scripts/scratch-windows.ps1` (an isolated instance on 8739).
  - The e2e suite resets its own database. **Never point it at a database you want to keep.**
- **Test map:**
  - 01 API rules · 02 owner portal · 03 staff engine · 04 PWA, WebSocket and offline · 05 every control for every role · 06 sign-in and access
  - 07 estate data · 08–10 workforce · 11 navigation · 12, 15, 17, 18, 20 Service 5 parity · 13 responsive · 14 encryption and backups
  - 16 modules · 19 print parity · 21 zones and deployment · 22 map zoom (also on Safari) · 23 duty areas · 24 workspaces
  - 25–30 Maintenance phases · 31 Maintenance access sweep · 32 Maintenance backup drill · 33 audit fixes · 34 every Maintenance page per role
  - 35 first-time setup · 36 both designs on all 28 routes · 37 job orders **[working tree]**

---

## 9. Gaps and risks

✔ = re-checked by hand in the code for this audit. Numbers are for reference only.

### Fix before a merge (a merge makes them worse)
1. ✔ **Commit the working tree first.** The Maintenance Dashboard, Job Orders and Encoder changes exist only uncommitted.
2. ✔ **Unknown values in the database crash pages.**
   - Status/type columns such as `stream`, `status`, `zone_class` and `health` are plain TEXT with no CHECK constraint; only `users.role` has one (`m20261107_000001_create_estate_schema.rs:37-147`).
   - `convert::dec` panics on an unknown value (`backend/src/convert.rs:24-28`), so one bad row (from a migration, a restore or an import) breaks every map and project read.
   - The code comment says "guarded by CHECKs"; it isn't.
3. ✔ **A breakdown report can pause or delay any project.** `report_issue` checks the equipment's zone but not the linked project (`routes/assets.rs:255-266`). Similar missing checks:
   - creating a decision doesn't check the workspace (`decisions.rs:57`);
   - editing a decision or a schedule item can move it to an unchecked project (`decisions.rs:115`, `agenda.rs:92-100`).
4. **Offline replay can save a change twice.** A 15-second timeout counts as "no network" (`frontend/src/api.rs:98-103`, ✔), so the write is queued and resent even if the server saved it.
5. ✔ **Table lists are kept by hand in three places and disagree:**
   - `TABLES` (`package.rs:31`), `ESTATE_TABLES` / `WORKFORCE_TABLES` (`seed.rs:70-81`).
   - `job_order_requests` counts as estate in one and workforce in the other.
   - `RESTORABLE_OLDER` has no test. Every new table from a merged app must be added to all of them.
6. ✔ **Some live updates are missed.**
   - After a reconnect, the app doesn't reload Workforce or Maintenance (`frontend/src/services/sync.rs:16-27`).
   - The refresh sent after a reset or restore leaves out Maintenance and JobOrders (`routes/settings.rs:112,180`).
7. ✔ **CI runs only `cargo test -p backend --bin backend`** (`nas-container.yml:53`). The shared invariants (e.g. "every permission in one group") and the 217 e2e tests never run in CI.

### Security hardening
8. ✔ **No security headers:** no CSP, X-Frame-Options, nosniff or HSTS. Only Cache-Control is set.
9. **The session cookie isn't `Secure` by default** (`SITEMONITOR_SECURE_COOKIES=1` turns it on). Setup's HTTPS check trusts `X-Forwarded-Proto` from any client (`setup.rs:125-131`).
10. **Weaker spots in sign-in:**
    - The throttle is per username and in memory: no per-IP limit, and a restart resets it.
    - Expired sessions are never deleted.
11. **The WebSocket:**
    - doesn't check the Origin;
    - routes messages by role, not by permission or zone;
    - skips the forced-password-change check.
    - The hub is in memory, so only one server instance can run.
12. **Uploaded images aren't decoded.** The type comes from the data-URL header (`services/media.rs:27-45`). CSV/Excel exports of personnel have no formula-injection guard (`views/personnel.rs:374`).
13. **Restore isn't atomic.** The estate commits before the workforce import and the uploads are rewritten (`package.rs:257-282`). A whole package is held in memory.
14. ✔ **"Clear data" also deletes the workforce snapshots** (`seed.rs`, `WORKFORCE_TABLES`), which are the safety net. It's available in production with no automatic backup first.

### Workforce (Service 5)
15. ✔ **Permissions don't line up when granted one at a time.** Admins have everything, so this only shows with individual grants.
    - The embedded legacy pages (Departments, Overnight Duty, OT, Signatories) and many prints load people from `/workforce/family-roster`, which needs ManageWorkforce or PrintWorkforce (`routes/workforce.rs:434`, `s5print.js:15356`). Someone with only ManageDuty, ManageOvertime or ViewWorkforceReports gets a broken page.
    - A clinic-only user sees A# numbers instead of names.
    - Adding visitation group members needs ManageWorkforce, though the tab only needs ManageVisitations.
16. **Site Monitor zone limits are partial.** They apply to the people list and to status/reassign only.
    - OT entries (pay rates), attendance, history and photos are readable by anyone with ManageCrew, which Site Monitors have by default.
    - The `Worker` payload carries phone, birthday, spouse and hourly rate; only medical details are hidden.
17. ✔ **History Log and Dependability show only imported data.** Nothing writes the `history` list or a person's `attendanceHistory` (`routes/workforce.rs:933,945`).
18. **Imported lists that are never shown:** `group_changes`, `duty_rosters` and `link_audit_log` are stored and exported but not readable. Some dead code also remains: `OtPaste`, `OtEncoder`, `Dossier`, `DutyAreaModal`. As a result, "OT by pasting names" can't be reached.
19. **The snapshot limit (14) is shared** by daily, Start New Day, delete and import snapshots, so a busy day pushes out the daily ones.
20. **Some workforce saves don't work offline:** today's Encoder edits and the embedded legacy pages. On plain HTTP, the offline queue stores personnel data unencrypted.
21. **Legacy JS dependence and scale:**
    - `s5print.js` (15.8k lines, generated) can only be rebuilt from `../01_Rust_WC_DB`.
    - Most requests decrypt every worker, photos included.
    - Lists are last-write-wins.
22. **Job-order approval guides the browser only.** The server doesn't check the fingerprint when printing, because the printing happens client-side.

### Construction
23. **Nobody can edit or cancel a Quiet Day.** Staff are refused and the owner has no endpoint (`routes/agenda.rs:139-147`, ✔). The projects it paused stay paused until each item is rescheduled.
24. **"Mark repaired" resumes every paused project in the zone**, including ones the office paused by hand (`routes/assets.rs:333-355`).
25. **Smaller leaks:**
    - The crew-save response returns projects from both workspaces (`manpower.rs:150`).
    - Quiet Day flags on the map ignore the workspace (`estate.rs:76-81`).
    - The sidebar shows Crew/Issues/Schedule/History to all staff, though the server still enforces permissions.
26. **Construction automations at a fixed minute** (e.g. 17:00) are skipped if the server is restarting at that minute (`scheduler.rs:43-62`).
27. **Project personnel are free text**, not linked to accounts or workers. The handover equipment list is every built-in machine in the zone, not what the project installed. No maintenance code reads it, despite what the report text says.

### Maintenance
28. ✔ **Inspections are never generated automatically.** Someone with IssueForms must press Generate, and missed-inspection alerts depend on it (`scheduler.rs:63-84`).
29. **Paper-form controls cover F01 only.** F02 has no print template and a hand-typed serial; the F11 checklist version and F08 restriction fields aren't modelled.
30. ✔ **Report snapshots: the screen and the server disagree.** The screen needs ViewMaintenance (`views/maint/overview.rs:75`); the server allows any non-Site-Monitor reader (`routes/maint/alerts.rs:819-825`).
31. **Alerts stay inside the app:** no phone or notification-centre delivery, no recipients, no delivery history, and no "backup failed" rule.
32. **Looser spots:**
    - Turnovers aren't filtered by zone.
    - Acknowledgement doesn't check it's the named incoming person.
    - Any reader, including a Site Monitor, can start an estate-wide sweep or acknowledge a P1.
33. **Maintenance pages need a connection**; they don't use the offline queue.
34. **Old and new maintenance run side by side:** routine-maintenance projects and the `/equipment` breakdown flow aren't linked to the new work orders or equipment profiles. Site Monitor zones come from the account, not from monitor assignments.
35. **Scale:**
    - The work-order, inspection and equipment lists query once per row.
    - The concerns list has no limit.
    - The 5-minute sweep reads whole tables.
    - Raw SQL is used with a `jsonb_populate_record` insert helper, so struct and columns must match exactly.

---

## 10. Docs that have drifted

| Doc | Says | Code |
|---|---|---|
| README.md:325, docs/FEATURES.md:23-31, docs/maintenance/FEATURES_BASELINE.md | 27 permissions | 44 (`access.rs:102`) |
| README.md:408 | "107 tests in 16 files" | about 217 tests in 37 files |
| docs/design-system/DESIGN_SYSTEM.md:74 | 27 routes | 28 (spec 36 asserts 28) |
| docs/FEATURES.md:86 | Crew "zone suggestions come from the map" | not in `manpower_manager.rs` |
| docs/FEATURES.md:132 | OT by pasting names | the component exists but isn't reachable |
| README.md:393 | "go back to any" snapshot | only the newest 14 are kept |
| docs/maintenance/WORKSPACE_ARCHITECTURE.md:8 | separate Pools, Elevators, Utilities and History pages | folded into Equipment care and the shared History |
| `components/handover_report.rs:135` | equipment "joins this zone's permanent maintenance schedule" | nothing reads it |

Also, `main.rs:783,828,945` use hex colours in the shell, against the token rule in CLAUDE.md.

---

## 11. Merging another app into SiteMonitor

### Patterns that already worked here
- **Service 5 (a legacy app with its own data):**
  - **One table per core entity holds the full legacy record, encrypted**, projected into a typed shared struct (`workers.profile` → `shared::Worker`). Every other list is one row per item in a generic `workforce_records(collection, id, data)`, with a per-list permission map.
  - **A normalizer first:** map every legacy key name to one, dedupe newest-wins, derive stable UUIDs, never wipe what the file leaves empty, snapshot before changing anything, and test each legacy version (plus a `parity-check` command).
  - **Merge review in Rust:** preview and resolve each conflict.
  - **Legacy UI embedded where rewriting didn't pay:** iframe pages and print templates copied verbatim, with storage mapped onto the records API.
  - **Locations mapped to the native model:** free-text areas become zone UUIDs through aliases, and labels follow map renames.
  - **One permission per legacy module**, plus a module switch that removes it on the server (as for Clinic).
- **Maintenance (a new area beside an existing one):**
  - A `Domain` column on shared tables (`work_items`, agenda, notifications, decisions) instead of a separate tenant, with an admin review queue for unclear legacy rows.
  - An entry permission per workspace plus action permissions, off by default.
  - One server gate for the whole area, then permission and zone checks in each handler.
  - Zones reused, not copied.
  - A staff-only DataScope for live updates, and new jobs hooked into the existing scheduler.

### Decide first
1. **Third workspace, or inside an existing one?** A third workspace means a new `Domain` variant, an `Access*` permission, the `domain` column on four tables, the sidebar branch in `nav_for`, and widening the 2-column workspace switcher (`views/workspaces.rs:79`). Otherwise add pages to an existing workspace's menu.
2. **Native or embedded?** Rewrite in Dioxus, or embed the other app's UI as Service 5's was.
3. **Its people and accounts:** map them onto `users` (roles: owner, office, site monitor) and/or `workers`. Decide which permissions they get.
4. **Its locations:** map them onto the estate map's zones.
5. **Which data is personal:** seal it with `vault`.

### Checklist for every merged feature
- [ ] **Permissions:**
  - new `Permission` variants (`shared/src/access.rs:15-74`);
  - bump `ALL: [Permission; N]` (line 102);
  - `label` and `description`;
  - exactly one `GROUPS` entry;
  - `role_defaults`, and `is_sensitive` if it applies;
  - an owner-exclusion list if the owner must never have it.
- [ ] **Pages:**
  - a `Route` variant with its gate (`frontend/src/main.rs:35-92`);
  - `page_tabs` keys for tabbed pages (`views/mod.rs:77`);
  - a sidebar entry in `nav_for`;
  - **add the route to `e2e/tests/36-design-system.spec.ts`** and update its count; probably also specs 05, 13 and 31.
- [ ] **API:**
  - mount in the private router (`backend/src/routes/mod.rs:47-140`);
  - `require*` checks in every handler;
  - a module gate if it can be switched off;
  - body limits.
- [ ] **Live updates:**
  - a `DataScope` plus its arm in `sync::load` (exhaustive match);
  - decide whether it goes in `ALL_SCOPES`;
  - `changed_staff` for internal data;
  - add it to the reset and restore broadcasts.
- [ ] **Database:**
  - migration files registered in `migrations/mod.rs`, additive only;
  - append the previous latest migration to `RESTORABLE_OLDER`;
  - new tables in `TABLES` (parents first) **and** in `ESTATE_TABLES`/`WORKFORCE_TABLES`;
  - CHECK constraints on status/type columns (see risk 2);
  - a backup drill like spec 32.
- [ ] **Settings:** new `EstateSettings` fields with `#[serde(default)]`; a module switch beside Clinic and Workspaces.
- [ ] **Offline and PWA:** staff writes through `sync::mutate`; new static paths in `sw.js`, and bump its `VERSION`.
- [ ] **Design:**
  - only the tokens and shared classes (`.btn-primary`, `.card`, `.field`, `.pill`, `PageTabs`, `Modal`, `EmptyState`);
  - Golden Gate rules only in the scoped block of `frontend/styles/input.css`;
  - never branch on the design in Rust.
- [ ] **Sample data and tests:**
  - demo data in `seed.rs` / a `*_sample.rs` so `reset-sample` and e2e keep working;
  - unit tests for new logic;
  - e2e against a scratch database only.
- [ ] **Branding:** "Service 5 Management" appears in `main.rs`, `setup.rs`, `index.html` and `manifest.json`.

---

## Appendix A. Database tables (21 migrations)

| Migration | Adds |
|---|---|
| 000001 estate schema | users, base_map_versions, spatial_areas, work_items, project_phases, manpower_ledger_entries, decision_alerts, assets, asset_transfer_logs, site_photos, photo_call_outs, timeline_event_records, estate_agenda_items, executive_handover_reports, notifications, equipment_reservations |
| 000002–000007 | user active flag; `estate_settings` and retired assets; passwords, sessions, `access_audit`, overrides; map tiles; decision photo, reporter, office note |
| 000008 workforce | workers, workforce_records, workforce_snapshots |
| 000009–000010 | usernames; worker deployment columns |
| 000011 workspaces | `domain` on work items, agenda, notifications; `users.last_workspace`; domain_reviews, domain_changes |
| 000012 maintenance foundation | maint_monitor_assignments, maint_templates, maint_schedules, maint_occurrences, maint_serials, maint_forms, maint_form_events |
| 000013 inspections & concerns | decision_alerts domain/origin; maint_concern_details, maint_concern_events, maint_inspections, maint_inspection_answers |
| 000014 work orders | maint_work_orders, maint_work_order_issues, maint_work_assignees, maint_work_logs, maint_work_materials, maint_verifications, maint_work_events |
| 000015 preventive & equipment | maint_asset_profiles, maint_reading_limits, maint_readings, maint_service_records, maint_pm_plans, maint_pm_occurrences |
| 000016 incidents | maint_incidents, maint_incident_responders, maint_incident_events, maint_turnovers |
| 000017 alerts & snapshots | maint_alerts, maint_report_snapshots |
| 000018 maintenance fixes | new columns; maint_consolidations |
| 000019 first-time setup | installation_setup |
| 000020 appearance | users.appearance |
| 000021 job order requests **[working tree]** | job_order_requests |

## Appendix B. API routes by area (all under `/api`, behind sign-in unless noted)

- **Public / sign-in:**
  - `/health`, `/ready`, `/setup`
  - `/auth/login|logout|me|password|workspace|appearance`
- **Accounts:** `/users` CRUD and reset (ManagePeople); `/access` GET/PUT (ManageAccess).
- **Settings:** `/settings` (ManageSettings); `/settings/sample-data`, `/settings/clear-data`; package backup/restore (ManageSettings + BackupWorkforce); `/admin/jobs/{job}/run`; `/workspaces/reviews|classify`.
- **Construction:**
  - `/estate/map`, `/estate/areas`, `/estate/base-maps`
  - `/work-items` (+ `/cancel`, `/sign-off`, `/complete-task`, `/delay`), `/phases/{id}/complete`
  - `/manpower/reallocate`
  - `/assets` (+ `/relocate`, `/link`, `/report-issue`, `/mark-repaired`)
  - `/decisions` (+ `/publish`, `/review`, `/respond`)
  - `/photos`, `/photos/updates`, `/photos/{id}/acknowledge|callouts`, `/callouts/{id}/review|resolve`
  - `/agenda` (+ `/reschedule`, `/quiet-day`)
  - `/activity`, `/notifications`
- **Workforce:**
  - `/workers` (+ `/status`, `/reassign`, `/photo`, `/profile`, `/assignment`, `/archive`, `/reemploy`, `/delete`)
  - `/workforce/start-day|groups|summary|family-roster|project-history|dependability`
  - `/workforce/records/{list}[/{id}]`
  - `/workforce/import[/preview]`, `/workforce/export`, `/workforce/snapshots[/{id}/restore]`
  - `/job-orders`, `/job-orders/requests[/{id}/approve|reject]` **[working tree]**
- **Maintenance** (`/maintenance/...`, about 80 routes):
  - monitors and coverage; templates and schedules; occurrences; forms (issue, reprint, return, void, missing, events, print); consolidations
  - inspections (encode, submit, review); concerns (triage, to-owner, close, suggest)
  - work orders (status, assignees, reopen, cancel, logs, materials, complete, verify) and work logs
  - assets (profile, limits, readings, services); pm plans and occurrences (generate, done, defer)
  - incidents, duty roster, turnovers
  - dashboard, zones **[working tree]**, alerts (sweep, ack, snooze, critical), snapshots (approve, csv)
- **WebSocket:** `/ws`.
