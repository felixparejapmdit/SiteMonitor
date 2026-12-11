# Phase 12 report: Residential equipment, access permissions and replacements

**Date:** 2026-12-07 (Asia/Singapore). **Status:** delivered in two parts:
- 12A: shared rules, backend, migration 32;
- 12B: pages and e2e.

Both were tested on the synthetic fixture (Verification below). D-74 awaits owner confirmation. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 08, proceed to phase 09 to phase 12" authorizes this phase.
No production restart, deployment or production migration was performed.

## Result (12A: rules and backend)

- **No new permissions (D-74).**
  - Reads need `ViewResidential`.
  - Day-to-day writes need `WorkResidential`: equipment records and events, asking for access, recording a guard's answer, replacement steps and follow-ups.
  - Decisions need `ManageResidential`: approving or rejecting a replacement, verifying an installation, revoking access and retiring equipment.
  - `ROUTE_INVENTORY.md` holds the mapping per route.
- **Equipment.**
  - Imported records may be retired or replaced, never edited.
  - Native records are editable, with a version check (409 when stale).
  - A record with a quantity above one is a batch, not one tracked device.
  - Retiring needs a reason. A replacement links the old record to the new one, and the old record keeps its history.
- **Asset events** (`res_asset_events`).
  - The import projects one event for each imported task that names equipment, inside the import's transaction. It is idempotent, and unmatched labels are kept.
  - Native events use the actions inspected, serviced, repaired, replaced, relocated, or other with a description.
- **Access permissions.**
  - A request covers one work order or a whole zone. A person records the guard's answer: the guard must be on the Residential roster, and the answer time can't be in the future.
  - States: Imported, Pending, Denied, Revoked, Expired, Scheduled (approved, window not yet open) and Current.
  - **Work start:** a native order moves to InProgress only under a Current approval for the order, or for its zone. Otherwise 409, "No current access permission for this work". There is no bypass; emergency entry waits for O-39.
  - An approval is permission to enter, not proof of entry.
  - Decisions and revocations write audit rows of their own, apart from work completion.
- **Replacements.**
  - Native pipeline: Submitted → Approved or Rejected → Forwarded → PO confirmed → Installed → Verified. Cancelled is allowed before Installed, with a reason.
  - Approved never implies a purchase, and PO confirmed never implies an installation.
  - The verifier must differ from the installer.
  - Installed may create the new equipment record and retire the old one in one transaction, with an asset event on both.
  - Imported requests show a read-only stage derived from their decision, forwarding and PO fields, labelled "Imported".
  - Follow-ups have a responsible person, a due date and a done state.
- **Alerts:** four new rules, with the Phase 11 dedup and reopen behaviour:
  - AssetRepair: equipment needing repair with no open linked work, or with an open finding;
  - Eol: end of life passed (High) or within 30 days (Routine); a missing date is not an alert;
  - PermissionBlocked: a native order scheduled within 3 days without a current approval;
  - Replacement: undecided for 7 days, approved without progress for 14 days, or a follow-up past its due date.
- **Overview.** The Blocked count keeps its Phase 10 meaning: imported requests not approved. Native requests show through PermissionBlocked alerts.
- **Migration** `m20261223_000032_residential_assets` (additive):
  - new columns on equipment, access requests, replacement requests and follow-ups;
  - one new table, `res_asset_events`;
  - the alert rule CHECK is widened; `down` restores the Phase 11 list and drops only what 32 adds;
  - the new table is in the package registry, and the new sealed columns are in `RES_SEALED`. Migration 31 is restorable.

### Lead review changes before merging 12A

- Migration 32's `down` now drops its tables from the same list it creates them from. The compiler had flagged that list as unused.

## Result (12B: pages)

- **Sub-navigation:** Equipment, Access and Replacements follow Monitoring. A link shows only to people who can open its page.
- **Equipment register** (`/maintenance/residential/equipment`):
  - filters for zone, category (with counts), status, end of life, tracked and search;
  - paged, with "Showing X of Y" from the server's total;
  - no room labels, because the list spans zones;
  - "New equipment" for `WorkResidential` holders.
- **Equipment record** (`/maintenance/residential/equipment/:id`):
  - the record, its parts and its room;
  - history newest first, with imported events marked "Imported"; linked tasks; replacement requests;
  - Edit for native records only, with a version check; Record event; Request replacement; Retire for `ManageResidential` holders, with a reason;
  - "Replaced by" links the new unit, and the new unit links back.
- **Access** (`/maintenance/residential/access`):
  - filters by state (current, scheduled, pending, denied, expired, revoked, imported) and zone;
  - a fixed line: "An approval is permission to enter, not proof that anyone entered.";
  - Ask for access, with a guard picker drawn from the roster's guards; Record answer, which needs the guard; Revoke for `ManageResidential` holders, with a reason;
  - `?zone=` and `?order=` pre-fill the request.
- **Replacements** (`/maintenance/residential/replacements` and `/:id`):
  - each stage on its own line: Submitted, Approved or Rejected, Forwarded, PO confirmed, Installed, Verified. "Not yet" until it happens;
  - only the moves the shared rule allows are offered. Verify is hidden for the installer, and the server refuses it too;
  - follow-ups read "Overdue" when past due and not done.
- **Zone page:** Equipment and Permissions tabs, pre-filled with the zone.
- **Work order page:** when Start is refused for lack of permission, the page says "No current access permission for this work" and links to Access for that order. Only version conflicts read "Someone else changed this; reload to see their change"; any other 409 shows the server's own words.
- **Action Center:** the four new rules read as words: "Equipment repair", "End of life", "Work waiting for access permission" and "Replacement request".
- **Backend, read-only additions:**
  - the roster gives each person's kind (Guard or Technician; not sensitive);
  - an equipment record gives the id of the record it replaced (`replaces`);
  - a replacement request gives the installer's id (`installed_by`).

### Lead review changes before merging 12B

- The first version linked a new unit back by parsing an event note, and hid Verify through the installer's browser storage. Both now use the server's `replaces` and `installed_by`.
- Spec 55 asserts the exact status code of every refusal. The first version accepted "400 or 409".
- **Found by spec 55's first run:** the equipment register's category filter answered 400, "Choose General or Residential Maintenance."
  - The Maintenance gate claims `?category=` on every `/api/maintenance` address (Phase 08's General or Residential choice).
  - The database tests call the list function directly, so they never passed through the gate.
  - The filter's query key is now `equipment_category`; the gate is unchanged.

### Found while closing Phase 12

- **A guard's answer in the same minute as the request was refused.**
  - The answer form records whole minutes, so an answer given right away read as earlier than the request: "The answer can't be earlier than the request."
  - The server now compares at minute precision.
  - The database test checks both sides: an answer a minute before the request is refused, and one in the request's own minute is accepted.
  - A sweep of the other Residential forms found no second case. The purchase-order and installation times both come from the same minute-precision field, so they compare like with like.
- **The Residential Monitoring page moved while loading** (spec 36, Golden Gate dark: layout shift 0.1116 against a budget of 0.1).
  - The checks and the findings load separately, so whichever arrived second pushed the other down.
  - The page now shows one placeholder until both have loaded, the same as the home page. Reloads keep the last lists on screen, so the placeholder appears only on the first load.

## Affected files

| File | Change |
|---|---|
| `backend/src/migrations/m20261223_000032_residential_assets.rs`, `migrations/mod.rs` | New migration 32 and its tests |
| `backend/src/routes/maint/residential_assets.rs` | New: equipment register, detail, create, edit, events, retire |
| `backend/src/routes/maint/residential_access.rs` | New: access requests, answers, revocation |
| `backend/src/routes/maint/residential_replace.rs` | New: the replacement pipeline and follow-ups |
| `backend/src/routes/maint/residential_work.rs` | The work-start gate; the four new alert rules |
| `backend/src/routes/maint/residential.rs`, `routes/maint/mod.rs` | The Blocked predicate; access joins the order's zone; route registration |
| `backend/src/services/residential_alerts.rs`, `residential_import.rs` | The sweep's new rules; the asset-event projection |
| `backend/src/services/vault.rs`, `package.rs`, `backend/src/tables.rs` | Sealed columns, package registry, restorable migrations |
| `shared/src/residential_assets.rs` | New: DTOs and pure rules |
| `shared/src/residential.rs`, `residential_work.rs`, `lib.rs` | Proposed timing constants; alert rules |
| `e2e/tests/54-residential-work.spec.ts` | Records a guard's approval before work starts; sets the design for the account that opens the page |
| `reports/ROUTE_INVENTORY.md` | Regenerated |
| `frontend/src/views/maint/residential_assets.rs`, `residential_access.rs`, `residential_replace.rs` | New (12B): the equipment, access and replacements pages |
| `frontend/src/views/maint/residential_work.rs`, `residential.rs`, `views/maint/mod.rs`, `frontend/src/main.rs` | Sub-navigation, error text, rule names, zone tabs, routes |
| `backend/src/routes/maint/residential_orders.rs` | The roster gives each person's kind |
| `backend/src/routes/maint/residential_assets.rs`, `residential_replace.rs`, `shared/src/residential_assets.rs` | `replaces` and `installed_by` (12B) |
| `e2e/tests/55-residential-assets.spec.ts` | New (12B) |
| `e2e/tests/36-design-system.spec.ts` | The five new routes in both designs (its route list grows from 39 to 44) |
| `frontend/src/views/maint/residential_watch.rs` | The Monitoring page shows one placeholder on its first load (found while closing) |

## Verification

- **Unit tests** at close (database tests on the scratch `sitemonitor_e2e`), all passing with no warnings: backend 190, shared 73, frontend 36. `cargo check` passes with and without tests, and for wasm. The route inventory `--check` passes.
- **End to end**, on isolated scratch data (port 8738, `sitemonitor_e2e`):
  - 12A: specs 53, 36 and 42 passed (`data/e2e/run-p12a-focused.log`). Spec 54 passed 11 of 11 after test-only corrections, listed in `PHASE_11_REPORT.md` (`run-p12a-54-pass.log`).
  - 12B, first run: spec 55 found the category-filter collision (`run-p12b-focused.log`).
  - 12B, second run: 38 passed and 1 failed, the access answer in the request's own minute; 3 did not run (`run-p12b-focused-2.log`).
  - Close, run 1: specs 55, 54, 53 and 42 passed in full, spec 55's access test included. Spec 36 failed only on the Monitoring page's layout shift in Golden Gate dark. Its 6 later tests did not run, because spec 36 runs in order (`run-p12-close-focused-1.log`). The same 0.1116 had shown once before and passed on a rerun, so it was first taken for a flake. The identical value the second time pointed to a race between the page's two lists.
  - Close, run 2: specs 36 and 54 passed 20 of 20. The Monitoring page's layout shift is 0 in all three looks (`run-p12-close-focused-2.log`).
  - **Full suite on the final build: 406 of 406 passed in 57 minutes** (`run-p12-close-full.log`).
- **Register:**
  - The 70 open Phase 11 and 12 rows now cite their tests.
  - Three Phase 09/10 rows (RES-109-17, RES-109-23, RES-109-24) cited the zone-status test by a name it no longer has. They now cite `zone_status_ranks_exceptions_and_is_verified_normal_only_with_real_coverage`, which still asserts their claims.
  - RES-109-23 also moves from Partly done to Done. Verified normal became reachable in Phase 11 (D-73), and a database test now asserts it.
  - `parity_check.py` reports 0 errors, and the matrix is refreshed.

## Rollback and compatibility

- **Code checkpoint:** `data/backups/close-phase1112-20261207-0426/` (shared with Phase 11; SHA256SUMS verified). The live dump used for the drill is in `data/backups/drill-phase1112-20261207-0305/`.
- **Migration 32** is additive. Its `down`:
  - deletes the native rows that need its columns: native equipment, access requests, replacement requests and follow-ups, and the alerts of the four new rules with their history. Findings and monitoring checks linked to native equipment are unlinked first;
  - drops `res_asset_events` and the new columns, restores the Phase 11 alert-rule list, and makes `source_id` (and a follow-up's `source_key`) NOT NULL again.
  
  Imported records stay. Native records entered after the upgrade are lost on rollback, so take a package first.
- Older packages restore: migration 31 is in `RESTORABLE_OLDER`, and the new table starts empty.
- No new permissions, so nothing to revoke.

### Restore drill (D-06), 2026-12-07 03:05, migrations 22–32

| Step | Result |
|---|---|
| Source | `data/backups/drill-phase1112-20261207-0305/sitemonitor.dump`, a read-only dump of the live database at `000021`. SHA256SUMS recorded |
| Restore into `sitemonitor_restore_drill` (recreated; never live or e2e) | 58 tables |
| `backend audit-data` with a debug build of the merged code | 000022–000032 applied in 1.6 s. 175 workers; every `_plain` count 0; no unreadable enum values |
| `backend verify-key`, read-only with the live key | 175 worker profiles opened, 0 failed. Every new sealed column is empty, with 0 failures |
| Row counts after migration | All 57 original tables unchanged (`seaql_migrations` 21 → 32). 31 new tables: `maintenance_classifications` has 4 rows, the 4 live report snapshots classified General ("Existing General Maintenance paper workflow"). Every other new table is empty: the live database has no Residential import |
| Server start on the migrated copy (port 8739, a scratch copy of the key, deleted afterwards) | `/api/health` ok and the app page answers 200. The scheduler started and removed 40 expired sessions in the copy. No errors in the log |

**Not covered:**
- `down()` for migrations 30–32 on a database. Their tests check the SQL text: every table is listed for `down`, and the Phase 11 rule list is restored.
- Residential data from the live installation: there is none yet, so the Residential migrations ran on empty tables. The synthetic fixture covers them in the unit and e2e tests.
- A signed-in session on the drill copy.
- The live database itself: it is still at `000021`, and the live server was not restarted.

## Open questions for the owner

- **O-39:** emergency entry when a guard can't be reached. Work start has no bypass today.
- **D-74:** the permission mapping, the timing defaults (3, 7 and 14 days) and the work-start gate.
- **O-11:** escalation delivery outside the office dashboard (still open from Phase 11).
