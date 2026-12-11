# Phase 07 report: three-workspace shell

**Date:** 2026-12-06 (Asia/Singapore) · **Branch:** `feature/user-accounts` · **Base commit:** `790c80b` (changes are uncommitted)
**Status:** implementation delivered and verified on isolated scratch data (§8.5). Decisions D-43 to D-51, D-61 and D-62 await owner confirmation. The owner authorized completing Phase 06 and continuing with Phases 07 and 08 on 2026-12-06. No commit, push, live migration, restart or deployment is part of this delivery.

## 1. Delivered behavior

Construction, Maintenance and Financial use the existing app shell, account, appearance settings and workspace switcher. Financial is a native route at `/financial`, with the same desktop and mobile navigation. Its entry page has an empty state; it exposes no financial projects, amounts, purchases or payment actions. Those remain in Phases 13–16.

`AccessFinancial` is a new workspace-entry permission. It starts **off for every role**, including Office Admin, and appears in the existing Access matrix as a sensitive grant. An authorized administrator may grant it explicitly. Maytungkulin still cannot receive permissions or leave the personal portal. VIP can receive Financial entry; this phase introduces no financial write endpoint.

Workforce, Operations and their existing granted tabs remain shared services in every workspace. Their permission and zone checks are unchanged. Existing Construction and Maintenance URLs and API contracts remain available.

## 2. Access and data boundaries

- `Domain::ALL` contains three workspaces. `Domain::OPERATIONAL` contains only Construction and Maintenance.
- Financial entry alone does not grant map, equipment, operational upload files, projects, agenda records, decisions or unclassified operational work. Shared/unclassified operational visibility still requires Construction or Maintenance.
- A Financial list view never inherits unclassified operational records. Existing shared-record behavior in Construction and Maintenance is preserved.
- Existing project forms and the operational classification endpoint reject `Financial` with 400. Financial projects will have separate records; this phase does not move estate work into Financial.
- `GET /api/financial` sits inside the existing session and forced-password guards and requires `AccessFinancial`. Its typed response is `FinancialWorkspace { domain: Financial }`; it contains no invented counts or money data.
- `DataScope::Financial` reaches only explicitly granted accounts. Financial-only accounts do not hear operational change scopes or operational VIP push payloads. Independently granted Workforce and Job Orders updates remain shared.
- On a change of role, permissions, assigned zones or worker link, the browser clears private uploaded-file caches and reloads the app with its still-valid session. This discards cached project details and page-local resources from the former access boundary.

## 3. Integration points and affected files

| Area | Files and change |
|---|---|
| Shared workspace/access model | `shared/src/models.rs`, `access.rs`: Financial domain, entry permission, operational-domain separation and unchanged role defaults |
| API and live contracts | `shared/src/api.rs`, `ws.rs`: typed Financial entry response, Financial data scope and reset/reconnect scope registry |
| Server entry and guards | `backend/src/routes/mod.rs`, `routes/workspaces.rs`, `state.rs`: private Financial entry and operational shared-record checks |
| Operational compatibility | `backend/src/routes/work_items.rs`, `services/domains.rs`: refuse Financial on operational work forms/classification |
| Live routing | `backend/src/ws.rs`: grant-filtered Financial scopes, operational payload isolation, shared Workforce scopes |
| Schema and packages | `backend/src/migrations/m20261219_000028_financial_workspace.rs`, `migrations/mod.rs`, `services/package.rs`: remembered workspace constraint and earlier-package compatibility |
| Native UI | `frontend/src/views/financial.rs`, `views/mod.rs`, `main.rs`, `views/workspaces.rs`, `state.rs`: route, empty state, workspace navigation and shared-service links |
| Refresh and access changes | `frontend/src/services/sync.rs`, `services/live.rs`, `main.rs`: Financial epoch, permitted data loading and clean reload after an access-boundary change |
| Browser coverage | `e2e/tests/49-three-workspaces.spec.ts`, `24-workspaces.spec.ts`, `36-design-system.spec.ts`: new access/shell scenarios and existing workspace/design regression coverage |

No Financial table, scheduler job or settings field is needed for the shell. The existing `workspaces_enabled` module switch controls navigation. The centralized table registry is unchanged by Phase 07. Reset and restore already broadcast `DataScope::ALL`, which now includes Financial. The existing service worker is retained; `/api` remains uncached and no second worker or font source is added.

## 4. Migration and compatibility

Migration `m20261219_000028_financial_workspace` changes only `users.last_workspace`'s CHECK to accept `Financial`. It does not assign permissions, change roles, remap accounts or move records. The five CHECKs on operational record domains and domain-review decisions continue accepting only Construction and Maintenance.

The schema remains compatible with packages made at migration 27; that version is added to `RESTORABLE_OLDER`. Package account history still carries no sign-in grants. No new table needs backup/reset registration in this phase.

Phase 08 follows with migration 29. Its table and restore changes are described separately in `PHASE_08_REPORT.md`.

## 5. Decisions applied

| Decision | Basis and consequence |
|---|---|
| Proceed through Phases 07 and 08 | Owner instruction on 2026-12-06 after asking for Phase 06 completion; implementation remains local and uncommitted |
| New Financial entry off by default | Least privilege and preservation of existing defaults; the Access matrix enables an explicit grant |
| Workforce remains shared | `00_MASTER_PLAN.md` names Workforce and administration as shared; no Construction-only frontend pin remains on Workforce/Operations |
| Explicitly granted VIP uses the common remembered preference | An existing VIP without Financial retains the Showcase behavior. Once granted entry, a chosen Financial workspace may be remembered like other workspace choices |
| Financial records and money engine remain in their planned phases | Phase 07 provides the shell and entry boundary; it does not introduce a second engine, BMP shell or premature financial CRUD |
| Access changes invalidate browser caches | A clean reload prevents previously allowed project/map data from surviving a narrower set of grants; unsaved input in that tab is discarded |

## 6. Verification

Verification ran against isolated scratch data; the results are in §8.5.

Added Rust coverage checks explicit entry grants for every role, Financial-only operational isolation, remembered-workspace fallback after revocation, shared Workforce live scopes, unauthorized Financial hints, operational VIP payload exclusion and the database constraint boundary. Existing package compatibility tests cover the newly listed previous schema.

Spec 49 covers default denial, explicit grants, Maytungkulin hard denial, operational API/upload isolation, invalid Financial classification/creation, workspace switching, shared Workforce, both designs, unauthorized direct links and access changes with cache clearing. Existing specs 24 and 36 cover the two operational workspaces and design behavior across all routes, including `/financial`.

The lead will record actual build and test results after the running checks finish. NAS/device measurements, production migrations and deployment are not performed by this phase.

## 7. Rollback

Use the code checkpoint taken before Phase 07, or reverse only the Phase 07 patch. Do not discard the entire working tree: it also contains the earlier phases and Phase 08.

Before running an older build, remove **only** `AccessFinancial` entries from each account's `permission_overrides.granted` and `permission_overrides.revoked` arrays, preserving every other grant and revocation. Clear `last_workspace` only where it equals `Financial`. Older code cannot deserialize the new permission; its fallback to role defaults could otherwise discard unrelated overrides.

Migration 28's `down` clears remembered Financial selections and restores the old `last_workspace` CHECK. It deletes no operational or financial business records. If migration 29 has also run, account for Phase 08 first; alternatively keep the widened account CHECK unused while reversing only Phase 07 code. A full database-level checkpoint restore remains the recovery option for preserving exact account metadata.

No rollback command has been executed. Future financial schema, real-data import and deployment decisions remain outside Phase 07.

## 8. Fix round (2026-12-06, evening)

A second session reviewed this phase's code, which had not been verified. It mapped every Phase 07 register row, critiqued two designs, and ran an adversarial review and a full e2e run (338 passed, 4 failed, 11 did not run). The fixes were made in isolated worktrees, merged, tested, and audited again. Every decision below is **proposed, awaiting owner confirmation** (`DECISION_LOG.md` D-43 to D-51, D-61).

### 8.1 Corrections to sections 1–6

- **§2, last bullet; §5, last row (D-47).** An access change no longer reloads the tab every time. It reloads only when access narrows: another account, role or worker link, a lost zone, or a lost permission. A module switch never reloads (this broke spec 16). A gain updates the signed-in person in place. A stale reply after sign-out never signs anyone in or reloads (`User::access_narrowed`, `refresh_identity`).
- **§5, VIP row (D-46).** A VIP keeps the Showcase even with a Financial grant: lists stay unfiltered, there is no switcher, and one "Financial" menu entry shows while the Workspaces switch is on. The earlier build gave a granted VIP the switcher and workspace-filtered lists, against D-07.
- **§2, `GET /api/financial` (D-45).** It also answers 403 while the Workspaces switch is off, as Maintenance's gate does.
- **§2, Financial-only accounts (D-48).** `GET /api/users` lists only themselves. Estate-work notices are hidden: Quiet Day bookings and equipment reports without a work item, which earlier showed to Financial-only Office Admins and Site Monitors, are now marked as estate work (O-38).
- **The project editor** no longer sends `Financial` (which the server refuses): a new project opened from Financial is filed in the first operational workspace the person may enter.
- **Leaving Financial** from a shared page (Workforce, Operations, Crew, Personnel, Clinic) keeps the page and its unsaved input; only record pages navigate away.
- **Labels (D-50).** The Access group reads "Workforce".

### 8.2 Other fixes in the same round

Phase 00–06 review findings R01–R29, fixed alongside this phase where they touched the same files:
- **Server:** sign-in and password-change throttling; WebSocket scoping; own-zone changes (R02); and D-61, which limits "Add people" to the zones its holder works in, for other accounts too. The audit found that last gap; it predates Phase 07.
- **Zone-aware dialogs:** Map Studio, the agenda types, equipment zones and the attach-host list.
- **Crew and Project Groups** read the unscoped job list, so jobs linked from another workspace don't vanish.

The lead's fix ledger lists each item with its files and tests; the register rows cite the tests.

### 8.3 Verification

| Check | Result |
|---|---|
| `cargo check` backend (with tests) and frontend (wasm) | No errors, no warnings |
| Unit tests: shared / frontend | 44 / 36 passed |
| Backend unit tests with the database (`sitemonitor_e2e`, `--show-output`, 0 "skipped" lines) | 133 passed on the final code |
| Full e2e suite (isolated: port 8738, `sitemonitor_e2e`, `target/e2e-backend`) | 362 of 378 passed, 8 failed, 8 did not run; every failure fixed and rerun (§8.5) |
| Route inventory, parity register | `route_inventory.py --check` matches the code (200 API pairs); `parity_check.py`: 1377 rows, 0 errors |
| Restore drill (D-06) | See `PHASE_08_REPORT.md`, Fix round. Migration 28 applied to a copy of live data; `users_last_workspace_check` now accepts Financial |

### 8.4 Rollback

- **Before the fix round:** `data/backups/pre-fixround-phase07-08-20261206-1607/` holds the code patch, the untracked files, and a dump of the live database (`sitemonitor.dump`, 58 tables). Its SHA256SUMS were verified on 2026-12-06.
- **Before the merge:** `data/backups/pre-merge-fixround-0708-20261206-2118/` holds the code only.

Both are git-ignored. Section 7 still applies to the database.

### 8.5 Results

**Full run** (2026-12-06, 57 minutes; the build before the last three code changes below): 362 of 378 passed, 8 failed and 8 did not run (later tests in serial files). The log is `data/e2e/run-fixround-full.log` (git-ignored).

| Failure | Cause | Fix |
|---|---|---|
| 00 "letter case matters on Linux only" | The test's upload folder sat directly under `data/`, which the new guard rule refuses | The test uses `Data/uploads` |
| 31 "[plan-03:15] Office Staff … and a Maytungkulin, are refused" | The helper adds `/api`, so the password change went to `/api/api/auth/password` (405) | Test path |
| 32 "maintenance records travel in the encrypted package…" | The helper parsed JSON from classify's 204 | The helper accepts an empty body |
| 33 "critical alerts show in every workspace…" | `/api/access` replaces grants: adding `AccessFinancial` dropped the maintenance grants | The test keeps them |
| 35 "private photos don't outlive the session…" | **App bug from this round:** after logout the closed live connection started a second reload, so sign-out reloaded twice | `sign_out` marks the tab; `signed_out` doesn't reload it again (`frontend/src/main.rs`) |
| 49 "P07-labels: …" | The default Office Admin has no maintenance permission (O-30), so the page showed "no access" without the signpost | The test grants `ViewMaintenance` for the visit |
| 50 "P1 actions need management grants…" | `/api/access` replaces grants: adding `ManageIssues` dropped `ManageIncidents` | The test keeps them |
| 51 "SM-F12: a turnover prints…" | The turnovers are on the Turnover tab | The test opens it |

**Rerun 1** (fresh build with every change except D-62; specs 00, 06, 16, 31, 32, 33, 35, 36, 39, 41, 42, 45, 49, 50, 51, 52): 130 passed, 1 failed. Spec 51 "SM-F02: … no print route" got 200: an unknown `/api` GET fell through to the web app's `index.html`. **D-62** adds a JSON 404 fallback to the API router. A static check of the 163 path literals the frontend uses found none without a backend route.

**Rerun 2** (final build; specs 24, 31, 39, 49, 51): 48 passed. Log: `data/e2e/run-fixround-rerun2.log`.

**Full run on the final build** (2026-12-06, 23:03–23:56): 378 of 378 passed in 52.5 minutes. Log: `data/e2e/run-final-build.log`. The backend and bundle were built at the start of the run, before any Phase 09 code was merged.
