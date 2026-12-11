# Phase 05 report: role access architecture

**Date:** 2026-12-06 (Asia/Manila) · **Branch:** `feature/user-accounts` · **Base commit:** `790c80b` (changes below are uncommitted)
**Status:** built, waiting for owner review. Built together with Phase 06 (the portal is the first user of the new role); shared files are listed in both reports. The completion round (§10) closed the gaps in §8 that didn't need the owner. What is still open, mostly owner decisions and later phases, is in §10.7, and the final test results are in §10.4. (corrected in the completion round: this said "complete" while §4's results were missing and §8 was open)

## 1. Summary

- **Five roles (D-01).** `VipClient`, `OfficeAdmin` and `SiteMonitor` are unchanged. Two roles are new:
  - **`OfficeStaff`:** office work with least privilege. It starts with no permissions; an admin grants each one on the Access page. Its writes are limited to its assigned zones, like a Site Monitor's.
  - **`Maytungkulin`:** a worker's own account. It has no permissions and can never be granted any. It reaches only its own portal (Phase 06).
- **Account-to-worker link (D-02).** A nullable, unique `users.worker_id` that only an admin sets, on the People page. Only Maytungkulin accounts have one. Changing the link signs the person out everywhere.
- **Hard deny for Maytungkulin, on four layers:**
  1. The permission model clears every grant.
  2. The request guard allows only the portal's own routes, also for site photos and maps.
  3. The live connection sends a Maytungkulin only refresh signals, which carry no data: for notices, and for their own job orders, requests and worker record. (corrected in the completion round: this said "only the person's own notices")
  4. The browser loads nothing else.
- **Personal notices.** A notice can now go to one person (`notifications.recipient_id`). The portal uses them to tell a worker what the office decided.
- **Existing accounts are untouched.** The live database has 4 accounts (§6); all keep their role. Nothing is remapped.

## 2. What each role gets

| | VIP | Office Admin | Site Monitor | Office Staff (new) | Maytungkulin (new) |
|---|---|---|---|---|---|
| Starting permissions | unchanged | unchanged | unchanged | **none** | **none, ever** (grants are cleared on save and on every check) |
| Writes limited to assigned zones | — | no | yes | **yes** | — |
| Workforce list | as today | everyone | own zones | own zones, once a workforce permission is granted (everyone with "Manage workforce") | refused |
| Projects, issues, schedule | as today | as today | as today | only in workspaces granted (`AccessConstruction` / `AccessMaintenance`); none by default | refused |
| HTTP API | as today | as today | as today | as granted | 7 routes only (corrected in the completion round: this said 8): `GET /portal`, `GET /notifications`, `POST /portal/job-orders/requests`, `POST /portal/profile-requests`, `POST /notifications/{id}/dismiss`, `POST /auth/password`, `PUT /auth/appearance`, plus sign-in/out and `/auth/me` (outside the guard) |
| `/uploads` (site photos, maps) (corrected in the completion round: this said "as today" for the first four) | the files of records they can see (§10.1) | the files of records they can see | the files of records they can see | the files of records they can see; none without a workspace | refused |
| Live updates (corrected in the completion round) | as today | staff scopes | staff scopes; new photo notes and sign-offs only for its zones (D-24) | as Site Monitor; with no workspace, notice refreshes only | refresh signals only: notices, and their own job orders, requests and worker record |
| Interface | as today | as today | as today | the staff sidebar, filtered by grants | the portal only: no sidebar, workspace switcher, quick search or directory |

What "Maytungkulin refused" covers: reads, writes, exports, attachments, search and aggregates all go through the one guard; a role check in `auth::guard` runs after the forced-password check and before any handler. Offline replay goes through the same HTTP routes and only replays the signed-in person's own queue, and the portal never queues writes (C-22).

## 3. What changed

**Shared**
- `models.rs`: the two `UserRole` values; `User.worker_id`.
- `labels.rs`: `UserRole::ALL` (5), labels, `is_staff()` (Office Admin, Site Monitor, Office Staff) and `zone_scoped()` (Site Monitor, Office Staff). Every check that used to say "is a Site Monitor" for zone scoping now says `zone_scoped()`.
- `access.rs`: empty defaults for both new roles; `normalized()` and `effective()` return nothing for a Maytungkulin.
- `api.rs`: `SaveUserRequest.worker_id`.

**Server**
- `migrations/m20261215_000024_roles_worker_link.rs` (§5).
- `enum_checks.rs`: `users.role` and `notifications.audience` list five roles.
- `auth.rs`: `portal_route()` allowlist and the Maytungkulin branch in the guard.
- `state.rs`, `routes/workforce.rs`, `routes/maint/alerts.rs`, `routes/maint/mod.rs`: zone scoping through `zone_scoped()`.
- `ws.rs`:
  - `hears()` gives a Maytungkulin notices only.
  - The old fixed staff list is replaced by `is_staff()`.
  - New `changed_for(user, scopes)` reaches one person's connections.
- `routes/users.rs`:
  - `worker_link()` checks the link: Maytungkulin only, the worker must exist, one account per worker.
  - Create and update audit the link.
  - A new link, or a change to or from Maytungkulin, ends the account's sessions. (corrected in the completion round: every role change now ends them, §10.1)
  - Zones are kept only for zone-scoped roles.
- `routes/mod.rs`: notices addressed to someone else are neither listed nor dismissable.
- `services/mod.rs`: `personal_notice()`.
- `convert.rs`, `entities/*`, `seed.rs`, `setup.rs`: the new columns.
- `services/package.rs`: packages from migration 23 and 24 still restore.

**Browser**
- `views/people.rs`: role descriptions for the new roles; the worker picker for Maytungkulin (shown to people with "Manage workforce"); the zone picker for both zone-scoped roles.
- `views/access.rs`: Maytungkulin accounts are left out of the matrix and its role filter, with a note saying why.
- `services/sync.rs` (`scopes_for`), `services/live.rs`, `main.rs`: a Maytungkulin session loads and reloads notices, and refetches its own portal when a signal says its records changed; the browser never calls a refused route. (corrected in the completion round: this said "notices only")

## 4. Tests

| Test | Result |
|---|---|
| `shared` unit tests (incl. `new_roles_start_with_nothing_and_a_maytungkulin_can_never_be_granted_anything`) | 38 passed |
| `backend` unit tests (incl. `a_maytungkulin_reaches_only_the_portal`, the extended WebSocket scope test, 16 enum CHECKs) | Not recorded at delivery; see §10.4 (corrected in the completion round) |
| `frontend` unit tests; `cargo check --target wasm32-unknown-unknown` | 24 passed; clean |
| e2e `39-roles-portal.spec.ts`, Phase 05 tests: Office Staff least privilege and zones; Maytungkulin grants cleared and 11 estate reads plus `/uploads` refused; session end on a new link and on deactivation | Not recorded at delivery; see §10.4 (corrected in the completion round) |
| Full e2e suite | Not recorded at delivery; see §10.4 (corrected in the completion round) |

## 5. Migration impact

`m20261215_000024_roles_worker_link` is additive:
- the five-role CHECKs from `enum_checks` go in, then the old three-role `users_role_check` goes;
- `users.worker_id UUID` (nullable) with a unique partial index;
- `notifications.recipient_id UUID REFERENCES users ON DELETE CASCADE` (nullable) with an index.

- **No rewrite.** Nullable columns with no default; existing rows keep `NULL`, which means "everyone in the audience" for notices and "not linked" for accounts.
- **Live data.** Read-only check on the live database: 4 accounts, all with one of the three existing roles, so the new CHECK accepts them; schema at migration 21 (Phases 02 to 06 not applied there yet).
- **Packages.** `notifications` travels in packages and `users` does not (`Kept`). Every package also carries the account list, and restore adds a missing account deactivated with no password, so a personal notice's recipient always exists after a restore. Packages from migrations 23 and 24 are accepted.
- **Deviation from D-02's consequences column (proposed as D-15):** `users.worker_id` has **no foreign key** to `workers`. Restores and Replace imports delete and re-insert workers under the same ids, and Clear data truncates them. A foreign key would either unlink every Maytungkulin each time (`ON DELETE SET NULL`) or make those actions fail (`TRUNCATE` refuses a referenced table). The portal checks on every request that the linked worker exists and shows an empty portal if not.

## 6. Account mapping preview (03_ROLE_ACCESS_MATRIX.md)

Read-only count on the live database (`default_transaction_read_only`), no names or credentials:

| Role today | Accounts | Active | After this phase |
|---|---:|---:|---|
| Office Admin | 1 | 1 | Office Admin |
| Site Monitor | 2 | 2 | Site Monitor |
| VIP | 1 | 1 | VIP |
| Office Staff, Maytungkulin | 0 | 0 | created only by an admin |

No account is moved to Office Staff or Maytungkulin automatically, and no Site Monitor becomes a Maytungkulin. Last-admin protection, first-time setup, Argon2 hashing, forced password change, session revocation and the access log are unchanged and apply to the new roles.

## 7. Decisions for the owner

| ID | Proposal |
|---|---|
| D-15 | `users.worker_id` without a foreign key, for the reason in §5 (amends D-02's consequences column). |
| D-16 | **Office Staff scope, first step.** Scoped by workspace (the existing workspace permissions), zone (assigned zones) and action (permissions). Scoping by category and project, which `03_ROLE_ACCESS_MATRIX.md` also lists, needs categories that arrive with General/Residential maintenance and Financial (Phases 09–13). Proposed: add them there, one per module. |
| D-17 | **Office notices for Office Staff.** Role-wide office notices (roster prompt, deadline warnings, "a profile change to review") go to Office Admin and Site Monitor as today, not to Office Staff. Proposed: keep it that way until Office Staff accounts exist, then decide per notice. |
| O-30 (open) | New permissions stay off for Office Admin unless granted. No new permission was added in this phase. |
| D-23 | **Who may manage Maytungkulin accounts:** "Add people & reset passwords" plus "Change access" or "Assignments, personnel & project groups". The worker link is checked only when it changes. The People page hides and locks the same. Extends D-02. |
| D-26 | **Workspace gate details:** 403 on creates and schedule event-type checks for staff without the workspace; `/ws` still connects for a Maytungkulin and for staff with no workspace, and every refetch it causes is filtered or refused; the full `GET /api/users` directory needs ManagePeople or ManageAccess. |
| D-27 | **Zone-limited editing details:** bookings already on a schedule item stay, new ones are zone-checked; base-map pictures and top-level zones are office-only; project-group links need the project's workspace and zones on both sides; the machine picker offers only machines in the person's zones. |
| D-31 | **Whole-estate workforce operations stay with the office** (export, import, import preview, snapshots refuse zone-limited roles), and a clinic-only account can't mark attendance or reassign. The owner is asked to confirm both intents. |
| D-32 (not built) | **Per-grant roster fields:** health fields for the clinic grant, the hourly rate for overtime, and department, daily status and deployability for reports. Until decided, single-grant pages have the gaps listed in §10.7. |
| D-38 | **A 401 to a signed-in tab reloads the app to `/`**, so nothing of the person stays in memory; unsaved typing on that tab is lost. |
| D-39 | **The setup checklist counts only Site Monitors placed in zones**, not Office Staff. |
| O-34 (open) | D-16 item 7: do workforce record writes and job-order requests stay estate-wide for zone-limited staff (Office Staff, Site Monitor), or get zone checks? |

The rows from D-23 down were added in the completion round (§10.6). The full entries are in `DECISION_LOG.md`, and O-34 is in the register's owner questions.

## 8. Not done, and why

- **VIP financial writes hard-denied even with overrides:** no financial permission exists yet; added with the Financial module (Phase 13) as a check in `effective()`, like the Maytungkulin one.
- **Workforce single-grant fixes and crew-save scope:** not done in this pass. The parity register assigns these rows to Phase 05. (corrected in the completion round: HOST-416-01 to -03 and HOST-434-03 are now done, §10.1; HOST-416-04 still waits on O-07)
  - **HOST-416-01 to -03:** a person with only one workforce grant gets broken pages, numbers instead of names, or a tab they can't use.
  - **HOST-434-03:** the crew-save reply lists projects from both workspaces.
  - **HOST-416-04 (how much of a worker record each role sees)** waits on O-07.
  - These rows change what existing Site Monitor and clinic or visitation grants see. Proposed: fix them as one follow-up before Office Staff accounts are created, with a test per grant.
- **Ungranted Office Staff reads.** Spec 39 checks what an Office Staff account with no grants gets. (corrected in the completion round: at delivery the map, the equipment list, the schedule's equipment bookings, the photo feeds and the directory were still readable; the list below is what the code does now, with spec 39 asserting each line)
  - **Refused (403):** the workforce list and summary, job orders, the Access page, the estate map, the equipment list, and every `/uploads` file, map pictures and tiles included.
  - **Empty:** projects, issues and schedule items, with no equipment bookings; `/photos/updates`, `/callouts/open`, `/activity` and `/notifications`.
  - **Still readable:** `/users`, which holds only their own record, and `/settings` (D-12).
  - **Live updates:** notice refreshes only.
  - With their default grants, Site Monitor and VIP accounts have both workspaces, so this changes nothing for them (D-07).

## 9. Rollback

1. Stop the server and run the previous build. The new columns are nullable and unused by the old code, and the old code never writes the two new roles.
2. If accounts with a new role were created, first change each to one of the three old roles (for example Site Monitor with no zones) and deactivate it. The old build can't read the new role values at all; any list of accounts would fail.
3. Optional schema rollback (no data loss for existing roles):
   - drop the two indexes and the two columns;
   - restore the three-role CHECK;
   - delete the `seaql_migrations` row for migration 24.
4. Phase 00's checkpoint and restore drill still apply for a full return.

## 10. Completion round (2026-12-06)

The owner asked: "please continue, make sure phase 00 to phase 06 are 100% complete". Nine work packages were merged, in this order: WP8, WP6, WP5, WP2, WP1, WP3A, WP3B, WP4, WP7. The lead then made 15 further changes. This section covers Phase 05's part. `PHASE_02_REPORT.md`'s completion round describes some of the same code from the security side.

### 10.1 What changed

**Office Staff in the browser (WP7)**

| Item | Closes | Change |
|---|---|---|
| Sidebar by grant | p05#13; XC-10 (browser part) | Crew is listed only with a workforce grant (`views::reads_workforce`, the browser's copy of the server's list, the clinic included). Staff with no workspace don't get Map Studio, Report or Issues, Schedule, Equipment or History. Opened by link, those pages say "You don't have a workspace yet", and Crew says "You don't have access to Crew". Today shows a no-workspace state. The checks that said "is a Site Monitor" for zones now use `zone_scoped()`: Today's no-zones banner, the People warning and the Equipment page. |
| Only what the server gives | p05#4 (browser part) | `sync::scopes_for` gives each account only the data the server gives it: a Maytungkulin gets notices and its own portal; staff with no workspace get everything except the map and the equipment. Live updates, page loads, reconnects and coming back online never ask for anything else. |
| Quick search | p03#11 (quick search part) | Results follow typing after a 150 ms pause. People without a workforce grant never request `/api/workers`. |
| No reload for the clinic switch | p03#10 | Switching the Clinic module on or off on the Access page updates the sidebar and the Access page in place instead of reloading the page. |
| Signed out elsewhere | p06#5 (browser part); D-38 | Any 401 to a signed-in tab forgets the offline photo copies and reloads the app to `/`, so nothing of the person stays in memory. When the live connection closes, the tab first asks `GET /api/auth/me`: a session ended elsewhere shows the sign-in page at once, and a person still signed in gets their new access in place. |
| Setup checklist | D-39 | Still counts only Site Monitors placed in zones, not Office Staff; the reason is now a comment in the code. |

**Workspace and zone checks on the server (WP2; lead rows 2, 3, 9, 13)**

| Item | Closes | Change |
|---|---|---|
| No workspace, no access | p05#4, p02#7: AUTH-175-15 | Deny by default (`CurrentUser::require_workspace`). Staff with no workspace get 403 on the estate map, the equipment list and every `/uploads` file, and can't create a project or schedule item (D-26). Their lists were already empty. `GET /api/users` gives them only their own record, and live updates give them only notice refreshes. |
| Zone checks on writes | p05#2: AUTH-175-15, RES-171-13 | For zone-limited roles (Site Monitor, Office Staff), whatever they are granted: a project's zone on create and on a move; equipment's current and new zone; a new or moved zone needs a parent in their zones. Top-level zones and base-map pictures are office-only. New machine bookings must be kept in their zones; bookings already on an item stay. Linking a project group needs the project's workspace and zones on the project it joins and on the one it leaves (lead row 9). The schedule's machine picker offers only machines kept in the person's zones, plus any already booked (lead row 13). See D-27. The audit item's point 7, workforce record writes and job-order requests, is O-34. |
| Files under `/uploads` | p05#5: AUTH-175-15 (attachments) | New `routes/uploads.rs` finds the record each file belongs to. Project photos open for the project's workspace in every zone, like the lists that show them (lead row 2, D-25). Field-report photos also need `can_see_report`, and maintenance-concern photos keep their zone check. Base maps and tiles need any workspace. Any other file answers 404. Two indexes in migration 000027 serve the lookup (lead row 3, §10.3). |
| Map counts | p05#6 (map part) | The map's per-zone counts include only the items the person may see (`retain_visible`). |
| Crew-save reply | p05#7: HOST-434-03 | `POST /manpower/reallocate` answers with only the projects in the person's workspaces. |
| Clinic never for VIP | p05#11: HOST-317-01 | `effective()` strips "Clinic ledger" from a VIP, whatever is ticked. |
| Worker accounts in the directory | p05#12: AUTH-160-07 | `GET /api/users` lists Maytungkulin accounts only to people with "Add people & reset passwords" or "Change access" (D-26). |
| Role matrix | p05#14; XC-10 (server part) | New spec 42: 25 calls against records in another zone or workspace, for six accounts (VIP, Office Admin, Site Monitor, Office Staff with grants, Office Staff with none, Maytungkulin); the lists; the live-updates socket; zone-limited writes; the VIP clinic strip. |

**Maytungkulin accounts and sessions (WP1; lead row 12)**

| Item | Closes | Change |
|---|---|---|
| Who manages worker accounts | p05#0: HOST-085-12; XC-11 | Adding, editing, (de)activating, relinking or resetting a Maytungkulin account needs "Add people & reset passwords" plus "Change access" or "Assignments, personnel & project groups"; otherwise 403 (D-23). The worker link is checked only when it changes, so an account whose worker record was removed can still be edited and deactivated. The People page hides the Maytungkulin role and locks such an account's role, Save and Reset password for anyone else, with a hint naming the two permissions (lead row 12). |
| Sessions end | p05#3: HOST-085-14, AUTH-100-11; p04#14 | Every role change now ends the person's sessions (before: only a change to or from Maytungkulin), as do a new or changed link, deactivation and a password reset. The access log's role line ends "; signed out". The person's next request gets 401, and the browser clears their data (D-38). |
| Live connections close | p05#1; XC-05 | `Hub::drop_user` sends a last data-free notice refresh, then closes the person's live connections: after a change of role, active state, link or zones, after an access save, after a password reset, and after a change of their own password. A tab still signed in reconnects with the new access. |
| Own account | — | An Office Staff account can't deactivate itself or change its own role. This was already so; it now has tests. |

**Workforce grants (WP3A)**

| Item | Closes | Change |
|---|---|---|
| Single grants | p05#8: HOST-416-01; p05#9: HOST-416-02; p05#10: HOST-416-03; XC-09 | The family roster opens for any workforce grant. Without "Assignments, personnel & project groups" or "Print centre", it holds names only (id, name, number, group, trade), and for zone-limited roles only their zones. "Clinic ledger" counts as a workforce grant, so a clinic-only account sees names. "Visitations" alone changes a person's visitation group and role, and nothing else. |
| The clinic doesn't move crews | HOST-416-02; D-31 | Marking attendance and reassigning use `can_update_crew`, which leaves out a clinic-only grant. |
| Zone-limited workforce reads | p05#6 (workforce part): AUTH-175-15 | For zone-limited roles, the workforce summary and the roster cover only the people in their zones, and without "Assignments, personnel & project groups" a worker photo outside them is refused. |
| Whole-estate files | p05#6; D-31 | Workforce export, import (both modes), import preview and snapshots refuse zone-limited roles, whatever they hold (`whole_estate`). |

### 10.2 Files

- **Server:** `backend/src/state.rs` (`require_workspace`); `routes/uploads.rs` (new) and `main.rs` (its layer); `routes/estate.rs`, `routes/assets.rs`, `routes/work_items.rs`, `routes/agenda.rs`, `routes/manpower.rs`, `services/status.rs`; `routes/mod.rs` (`GET /users`); `routes/users.rs`, `ws.rs`, `auth.rs` (a change of one's own password closes live connections); `routes/workforce.rs` (single grants, `whole_estate`, `can_update_crew`, `link_group`); `migrations/m20261218_000027_maint_indexes.rs` (the two photo indexes, §10.3).
- **Shared:** `shared/src/access.rs` (the VIP clinic strip).
- **Browser:** `frontend/src/main.rs` (sidebar, page guards, quick search, `signed_out`); `state.rs` (`lacks_workspace`); `views/mod.rs` (`WORKFORCE_MODULES`, `reads_workforce`); `views/home.rs`, `views/people.rs` (also lead row 12), `views/staff/asset_ops.rs`, `views/access.rs`, `views/workspaces.rs`, `views/agenda_view.rs` (lead row 13); `services/sync.rs`, `services/live.rs`.
- **Tests:** `e2e/tests/41-sessions-security.spec.ts`, `42-role-matrix.spec.ts`, `43-workforce-grants.spec.ts` and `45-office-staff-ui.spec.ts` (new); `16-access-modules.spec.ts` and `39-roles-portal.spec.ts` (changed).

### 10.3 Migration impact

- No new migration belongs to Phase 05. Migration 24 (§5) is unchanged.
- `m20261218_000027_maint_indexes`, which the Phase 03 report covers, also creates two indexes for this phase's `/uploads` check (lead row 3): `site_photos_image_url_idx`, and `decision_alerts_photo_url_idx` with `WHERE photo_url IS NOT NULL`. Both are `CREATE INDEX IF NOT EXISTS` and change no data.
- The live database is still at migration 000021. Migrations 000022 to 000027, this phase's 000024 among them, apply at the next restart on the new code, which waits for the owner. Restore drill part 2 applied them cleanly to a copy of the live data (`PHASE_00_REPORT.md` §9).
- Before that restart, the read-only account count in §6 is to be repeated (p05#29). Not done yet.

### 10.4 Tests

Unit tests for this phase's rules:
- `shared`: `access::tests::clinic_records_never_reach_the_owner_and_existing_roles_keep_their_workspaces`.
- `backend`: `state::tests::staff_need_a_workspace_and_new_records_need_theirs`; `routes::agenda::tests::schedule_items_need_their_workspace`; `routes::estate::tests::zone_limited_staff_keep_to_their_zones_on_the_map`; `routes::uploads::tests::each_path_maps_to_the_record_that_owns_the_file`; `services::status::tests::the_map_counts_only_flagged_tasks_this_person_may_see`; `routes::users::tests::worker_accounts_need_change_access_or_the_workforce_permission`; `routes::users::tests::nobody_deactivates_themselves_or_changes_their_own_role`; `ws::tests::refreshes_follow_permissions`; `ws::tests::staff_events_follow_workspaces_and_zones`; `ws::tests::dropping_a_person_closes_only_their_connections`; `routes::workforce::tests::single_grants_reach_only_their_part`.
- `frontend`: `services::sync::tests::each_account_loads_only_what_the_server_gives_it`.

End-to-end tests, with their titles as in the specs:
- **Spec 42 (new):** "each role gets exactly its answer for records in another zone or workspace"; "lists hold only what each role may see"; "the live-updates socket: signed-in accounts connect; no session or a pending password change doesn't"; "zone-limited staff write only in their zones and workspaces, whatever they are granted"; "a VIP granted the clinic ledger still can't open it (HOST-317-01)".
- **Spec 41 (new), its Phase 05 tests:** "deactivating someone closes their live connection and sends their open page to sign-in"; "a role change signs the person out and starts them from the new role's defaults"; "Add people alone can't create, relink, edit or reset a Maytungkulin account"; "an Office Staff account can't deactivate itself or change its own role"; "a Maytungkulin whose worker record was removed can still be edited and deactivated".
- **Spec 43 (new), its Phase 05 tests:** "each workforce grant on its own opens its pages without a refused request"; "the clinic alone: names on the clinic page and the shared lists, but no attendance or moves"; "visitations alone change a person's visitation group and role, and nothing else"; "Office Staff in some zones print and read only those zones; whole-estate files stay with the office".
- **Spec 45 (new):** "${design}: Office Staff with no grants sees Today and Settings, and every page it reaches opens cleanly" and "${design}: Office Staff with a workspace, a zone and the crew permission sees just those pages, and each opens cleanly", each run for Classic and GoldenGate; "a session ended elsewhere leaves nothing of that person on the tab for the next one".
- **Spec 39 (changed):** "Office Staff starts with nothing, gets only what is granted, and stays in its zones" now asserts the list in §8 instead of logging it. New: "worker accounts stay out of the directory, except for the people who manage accounts".
- **Spec 16 (changed):** "switching the clinic on from Access brings it back for admins; off again keeps the records" now also checks that the page isn't reloaded.

**No test of their own:** the People page lock (lead row 12); kept bookings and the machine picker (lead row 13, D-27); the setup checklist rule (D-39); import and import preview refusing zone-limited roles, which only the unit test covers (D-31).

**Results**
- The packages ran their own checks in separate worktrees whose builds could reuse each other's artifacts. Those claims are not this round's results and are not repeated here.
- The lead's first unit run after the merge: `shared` 41 passed, `frontend` 27 passed, `backend` 102 passed and 2 failed with "different data key". Neither is one of this phase's tests: one is a portal test (`PHASE_06_REPORT.md` §9.4), the other a package test. Lead row 15 fixed the test setup; the rerun is pending.
- The first end-to-end run refused to start because of the data key. The lead rebuilt the e2e database with `reset-sample` and started it again.
- Unit results: <!-- LEAD: unit results -->
- End-to-end results: <!-- LEAD: e2e results -->

### 10.5 What the owner will notice

- An Office Staff account with no grants sees Today, with a note that it has no workspace yet, and Settings. Nothing else opens, and no page shows a refused request.
- Granting a workspace, zones and a permission adds just the matching pages.
- Any role change now signs the person out; they sign in again with the new role's defaults. Saving someone's access on the Access page doesn't sign them out: their open page reconnects with the new access.
- A tab whose session ended elsewhere (deactivated, password reset, signed out) goes to the sign-in page at once and keeps nothing of that person. Unsaved typing on it is lost (D-38).
- Worker accounts can be managed only by people with "Add people & reset passwords" plus "Change access" or "Assignments, personnel & project groups". For anyone else they are locked on the People page and left out of the directory.
- Site Monitors and Office Staff can't add or move projects, equipment or zones outside their zones, add a top-level zone, change the map picture or book machinery kept outside their zones.
- A Site Monitor's workforce summary now counts only its zones. The family roster, refused to it before, now opens with names only for its zones.
- "Clinic ledger" alone shows names but can't mark attendance or move people. "Visitations" alone can set a person's visitation group and role.
- Zone-limited roles can't export, import or snapshot workforce data, even with "Backup, restore & snapshots".
- A VIP can't hold the clinic ledger, even if it is ticked.
- A photo under `/uploads` opens only for people who can see a record that shows it. A field-report photo stays hidden from the owner until the report is sent.
- Quick search waits for a short pause in typing, and switching the Clinic module no longer reloads the page.
- Otherwise nothing changes for Office Admin, Site Monitor or VIP with their default grants (D-07).

### 10.6 Decisions

Built, and waiting for the owner's confirmation (§7, `DECISION_LOG.md`): D-23, D-26, D-27, D-31, D-38 and D-39. Not built: D-32. Two more are described with Phase 02's part of the round: D-24 (live staff events by zone) and D-25 (photo files follow the lists that show them). New owner question: O-34.

### 10.7 Still open

**Waiting for the owner:**
- O-34 (D-16 point 7): do workforce record writes and job-order requests stay estate-wide for zone-limited staff, or get zone checks?
- D-16 (Office Staff scope, first step), D-17 (office notices not sent to Office Staff) and D-15 (no foreign key on `users.worker_id`) are still proposals.
- O-06 (staff phone numbers in `GET /api/users`, AUTH-160-07) and O-07 (which worker fields each role sees, HOST-416-04).
- O-30 (new permissions off for Office Admin unless granted).
- D-32 (not built). Until it is decided, single-grant accounts see gaps: the Clinic Clearance tab shows everyone as "Not set" and saving clearance is refused; OT pay is computed at a rate of 0; Departments infers departments and shows everyone "Present".
- p05#16: a checkpoint commit of Phases 05 and 06, and the owner's approval before the next phase. Nothing is committed; the base is still `790c80b`.

**Not done:**
- p05#29: repeat the read-only account count in §6 just before migration 24 reaches the live database.
- p05#28: the plan files still say four roles (`03_ROLE_ACCESS_MATRIX.md`, `12_TESTING_CHECKLIST.md`, `14_IMPLEMENTATION_PHASES.md`), though D-01 settled five.
- The People page shows the worker picker only to holders of "Assignments, personnel & project groups". Someone with "Change access" alone can't link a worker account in the browser, though the server accepts it (D-23).
- This phase's register rows are updated by this round's register pass, which was still running while this was written; not verified here. That includes HOST-497-03 (p05#27).

**Later phases:**
- VIP financial writes hard-denied even with overrides (AUTH-175-12): Phase 13, when the Financial permissions exist (§8).
- Category and project scope for Office Staff (AUTH-175-15, RES-141-05, RES-171-13): Phases 09–13 (D-16).
- Rows the audit found in Phase 05's column that belong later: HOST-504-01 (Phases 09 and 13), AUTH-116-08 (07), RES-141-04 and RES-141-07 (09–12), BMP-044-01, BMP-086-13, BMP-160-08, BMP-460-01, BMP-460-08 and BMP-1147-03 (13, and 14–16 for BMP-460-08's write checks), RES-059-03 and RES-179-06. Moving them is the register pass's job; not verified here.

### 10.8 Rollback

§9 still undoes Phase 05's first delivery. The round changed the same files for every phase, so its code comes back for the whole round, not for Phase 05 alone. Phase 05's part of the round writes no data, so a database restore isn't needed for it.

- **(1) Code only.** `git checkout -- .`, then `git apply data/backups/pre-completion-phases00-06-20261206-0335/code-tracked.patch`, extract `code-untracked.tar` from the same folder, and delete the files the round added: `.github/workflows/e2e.yml`, `backend/src/routes/uploads.rs`, `backend/src/seed_scale.rs`, the migrations `m20261217_000026_job_order_status.rs` and `m20261218_000027_maint_indexes.rs`, `docs/merge/unified-integration/sources/README.md`, `e2e/guard.ts`, `e2e/perf/maint-probe.cjs`, `e2e/tests/00-guard.spec.ts`, specs 41 to 48, `scripts/parity_check.py` and `scripts/schema_inventory.py`. This is enough for a database that never ran 000026 or 000027, such as the live one; otherwise also follow `PHASE_02_REPORT.md` §10.8.
- **(3) Targeted: the two photo indexes.** Phase 05 has no migration of its own in this round. To remove only its two indexes: `DROP INDEX IF EXISTS site_photos_image_url_idx, decision_alerts_photo_url_idx;`. Keep 000027's row in `seaql_migrations`, because the same migration holds Phase 03's maintenance indexes. The `/uploads` check still works without them, only slower. A forward corrective migration is better than changing the schema by hand.
