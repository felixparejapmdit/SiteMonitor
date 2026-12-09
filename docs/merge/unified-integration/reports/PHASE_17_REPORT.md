# Phase 17 report: approved links between workspaces

**Date:** 2026-12-07 to 2026-12-08 (Asia/Singapore). **Status:** **Phase 17 is closed.** 17A (the server) and 17B (the pages) are merged and verified; the full e2e suite passed 489 of 489. Decisions D-93 to D-98 stay proposed, awaiting owner confirmation.

D-93 to D-97 are logged as "Proposed, awaiting owner confirmation", after the Phase 16 checkpoint, with open question O-41. D-98, from the Phase 17 review, narrows D-93. Changes are in the working tree; nothing is committed.
The user's instruction "after phase 16 completed, proceed to 17–19 phases" authorizes this phase.

## Scope

Links that the register asks for between the operational workspaces and Financial:
- **HOST-182-02:** the Financial-link part of the Construction project editor.
- **RES-132-19 and RES-146-RR-10:** a Residential replacement request's link to a Financial purchase. Until now these held only typed text, `po_reference`.
- **HOST-434-07:** project personnel as free text. Deferred (D-97).

Two sub-phases:
- **17A, the server:** migration 34, the link service, four routes, the delete refusals, spec 42 rows and the inventory.
- **17B, the pages:** the editor field, the replacement link, the Financial lists, and e2e spec 62.

## Decisions (proposed, awaiting owner confirmation)

- **D-93, what a link is.** A reference only: it never moves, copies or changes a figure and is never made automatically.
  - A Construction project names at most one Financial project.
  - A replacement request names at most one purchase.
  - Linking a Construction project to a completed Financial project is refused, and so is linking a cancelled request; unlinking is always allowed. A purchase in a completed Financial project can still be linked (narrowed by D-98 in the Phase 17 review; see Kept as built under 17B).
  - A link is never shown in a Construction or Residential report, print, export or handover (the owner's rule on Construction report formats).
- **D-94, who links.** The rights of both sides.
  - Construction: `ManageProjects` in the project's workspace and zone.
  - Residential: `WorkResidential` in the request's zone scope.
  - Both also need `AccessFinancial` and `EditFinancial`.
  - A replacement's link and unlink go to the Residential audit record (ids only). A Construction unlink is not recorded yet (O-41).
- **D-95, who sees a link.** The operational side shows the Financial name only to someone with `AccessFinancial` and `ViewFinancial`; anyone else can't tell a link exists. The Financial side lists only the linked records the reader can open, never a count.
- **D-96, deleting a linked record.** A linked Financial project or purchase can't be deleted; the 409 doesn't name the work. The foreign key (`ON DELETE RESTRICT`) is the backstop. Deleting the operational record removes its link.
- **D-97, project personnel stays free text.** Linking people is a person link, kept manual (D-65, O-09).

## Result 17A

- **Migration `m20261225_000034_financial_links` (additive):**
  - `fin_work_links` (one row per Construction project) and `fin_replacement_links` (one row per replacement request).
  - The foreign keys to `bmp_projects` and `bmp_purchases` are RESTRICT; the operational side CASCADEs; `linked_by` is SET NULL.
  - `down` drops both tables.
- **Backups:** both tables are listed after the BMP tables in `tables.rs`, so export includes them and restore inserts them after both sides. `RESTORABLE_OLDER` gains migration 33, so a Phase 16 package still restores (with no links).
- **`services/financial_links.rs`:** link and unlink for each side, the per-caller fill of the link, the two "can open" filters, and the delete guards.
- **Routes:**
  - `PUT /api/work-items/{id}/financial-link` and `PUT /api/maintenance/residential/replacements/{id}/purchase-link` answer 204.
  - `GET /api/financial/projects/{id}/links` and `GET /api/financial/purchases/{id}/links` sit behind the Financial gate.
  - Both writes are covered by the idempotency layer.
- **Replies:**
  - `WorkItemDetail.financial` is filled only for a Financial viewer, and only while the Workspaces module is on.
  - Replacement rows fill `purchase_ref` ("item · project") and `purchase_id` the same way, in the list, the detail and every stage reply. The stored `purchase_ref` column is never read or written.
- **Delete refusals:** `delete_project` and the bulk `delete_purchases` refuse a linked record in words (the bulk delete refuses the whole set). A foreign-key violation in a race becomes the same 409, and on the link insert a 404, never a 500.
- **Reports untouched:** see Verification, Files changed.

### Lead review before merging 17A

- **The Workspaces switch:** the Construction side checked only permissions. Now `financial` is `None`, and the link `PUT` is 403 with the gate's words, while the Workspaces module is off, as on every Financial route. The Residential side already sits behind the Maintenance gate, which checks the switch.
- **Test fixes:**
  - Two DB tests used an Office Admin as "without Manage Projects" or "without Construction", which its defaults contradict. They now use Office Staff, which has no default rights.
  - **Deadlocks:** the link tables reference both the Financial and the Residential tables, so the two groups of DB tests, which used to touch separate tables, deadlocked when run side by side. Seven failures in the first run were deadlocks, including tests that existed before (closeout, income, readings, reports, the import dry run). These are regressions 17A introduced, not old flakes.
  - Reordering the TRUNCATEs didn't converge. Every Financial and Residential DB test now takes one transaction-scoped advisory lock first (`testdb::estate_lock`, key 917017).
- **Line endings:** `services/mod.rs` came back as CRLF in the worktree and was merged back as LF.

### Kept as built

- A completed project or a cancelled request is refused with 409; a non-Construction work item with 400.
- Relinking to the same purchase, or unlinking a request with no link, writes no audit row.
- An imported replacement request can be linked.
- The equipment detail's replacement list (`for_device`) doesn't fill the link.

## Result 17B

- **Who sees the new controls:** a person who can link: the Workspaces module on, plus `AccessFinancial` and `EditFinancial` (`financial::can_link`). Everyone else sees nothing new. The server checks every right again.
- **Project editor (`project_editor.rs`):**
  - The "Financial project" field (`proj-fin-link`) shows only when an existing Construction project is edited, and only to someone who also holds `ManageProjects`.
  - Its options are "None" and the active and audited Financial projects. A linked project that has since been completed stays in the list, selected, so opening and saving never unlinks it.
  - The link is sent after the main save, and only if the choice changed. A refused link shows the server's words and keeps the editor open.
- **Replacement detail (`maint/residential_replace.rs`):**
  - "Link purchase" (`res-rep-link`) shows to a Residential worker who can link, and never on a cancelled request.
  - It opens "Link a Financial purchase": a project, then one of that project's purchases, each labelled by item and stage. The buttons are Link, Cancel and, when a link exists, Unlink (`.btn-danger`).
  - The existing "Purchase reference" line shows the link, to Financial viewers only. The typed PO reference is unchanged.
- **Financial project dashboard (`financial.rs`):** a "Linked work" card (`fin-linked-work`) sits between the header and the badge. Each title opens the Construction project page. With nothing the reader can open, there is no card, heading or count.
- **Purchase form (`financial_purchases.rs`):** "Linked replacement requests" (`fin-pur-replacements`) shows for a saved purchase, each linking to the request's Residential page. With nothing to list, nothing shows.
- **Delete refusals:** the existing delete paths already show the server's words, so no new code was needed (spec 62, test 5).
- **Untouched:** the 17B merge changed four page files and added spec 62. See Verification, Files changed.

### Lead review before merging 17B

- **Save order:** the editor reloaded the project before sending the link, so the page could show the old link after a save. The link is now sent first, then one reload, and a refused link still shows its words.
- **Spec 62, test 6, checked nothing:** its work item had no phases, so the handover page said "The handover report isn't ready yet", and "the Financial name is absent" passed on an empty page.
  - The lead added a check that the report is visible, which made the test fail.
  - The test now creates a capital project with one phase, links it, finishes the phase through the API (which compiles the report), and then checks both pages.

### Kept as built

- **A purchase in a completed Financial project can still be linked** to a replacement request. The purchase already happened, so the link only records it.
  - Only a Construction project's link to a completed Financial project is refused, as the 17A spec set out.
  - D-98 narrows D-93's wording to say so, because it read as covering both sides.
- **The link modal lists every Financial project**, completed ones included, for the same reason.

## Verification

### Tests

| Check | Result |
|---|---|
| 17A worktree, `cargo test -p shared -p frontend`; `cargo test -p backend` without a database (implementer) | frontend 100 and shared 127 passed; backend 261 passed, DB tests skipped |
| 17A worktree, `cargo test -p backend` with the test database, first run (`db17a-1`) | 252 passed, 9 failed: 7 deadlocks and 2 test assumptions (see the lead review) |
| After the role fix and one-statement TRUNCATEs (`db17a-2`, `db17a-3`) | 258 and 257 passed; 3 and 4 deadlocks |
| After the advisory lock (`db17a-4`, `-5`, `-6`) | 261 of 261 each time, no deadlock; the 11 link tests passed in every run |
| Main tree after merging 17A: `cargo check` with `--tests`, the wasm check, `route_inventory.py --check` | Compile; the inventory matches the code |

| Main tree after merging 17B: `cargo test -p shared -p frontend`, `cargo check` with `--tests`, the wasm check, `route_inventory.py --check` | frontend 100 and shared 127 passed; both checks finish with no warning; the inventory matches the code |
| Focused e2e, run 1 (`run-p17-focused-1.log`): specs 62 and 42 | 12 passed |
| Focused e2e, run 2 (`run-p17-focused-2.log`): specs 09, 36, 55, 57, 58 and 62, after the lead added the report check to test 6 | 55 passed, 1 failed (spec 62, test 6: no handover report existed), 1 not run (test 7, serial) |
| Focused e2e, run 3 (`run-p17-focused-3.log`): spec 62 after the test 6 fix | 7 of 7 passed |
| **Full e2e suite on the merged code (`run-p17-full-1.log`)** | **489 of 489 passed (1.0 h)**: none failed, none skipped. Specs 14 and 32, which run Clear data and a package restore with migration 34's link tables in place, passed. Spec 61's test that failed in Phase 16's suite passed. |

All e2e runs used the isolated `sitemonitor_e2e` database on port 8738, never the live installation.

### Files changed

All 31 source files that are newer than the Phase 16 checkpoint (`find … -newer data/backups/close-phase16-20261207-2248/SHA256SUMS`) are named in this report.
- **No Construction file was edited:** no report, print, export or handover file, nor `handover_report.rs`, `handover_page.rs` or `project_document.rs`.
- **The only report file touched** is `routes/maint/residential_reports.rs`, and only inside its test module (the estate test lock and the link table in the test's TRUNCATE). Its output is unchanged.

### Register

Written by a script that refuses to write unless every test it cites exists in the code, and run only after those tests passed. Four rows changed, each ending "(Phase 17, 2026-12-08; report)":

| Row | Status |
|---|---|
| HOST-182-02 | Done: create and edit as before; the editor also links a Construction project to one Financial project (D-93 to D-95) |
| RES-132-19 | Done: the pipeline from Phase 12, plus a link to one Financial purchase by reference only (D-93 to D-96) |
| RES-146-RR-10 | Done: the typed PO reference stays as typed; the optional link sits beside it and never writes into it (D-93) |
| HOST-434-07 | Deferred: project personnel stay free text; linking people is a person link (D-97) |

- `parity_check.py`: 1377 rows, no errors. The section matrix was refreshed (`--rollup`), and the self-test passed.
- **Totals:** Done 563, Pending 319, Implemented-verified 258, Partly done 126, Fixed 99, Preserved 9, Deferred 2.

## Rollback and compatibility

- **Migration 34 is additive.** Its `down` drops both link tables, and the links with them.
- **Rolling the code back to Phase 16 needs the database rolled back first.** Phase 16 code would refuse to start on a Phase 17 database: SeaORM's migrator (1.1.20) stops when an applied migration's file is missing.
  - There is no migrate-down command in `backend`. On a backup of the database first, run:
    `BEGIN; DROP TABLE fin_replacement_links; DROP TABLE fin_work_links; DELETE FROM seaql_migrations WHERE version = 'm20261225_000034_financial_links'; COMMIT;`
  - That is migration 34's `down` plus its record. It deletes every link, and only the links.
- **Packages:** a package made after Phase 17 names migration 34, so Phase 16 code refuses it. A Phase 16 package restores into Phase 17 code, with no links.
- **Code before Phase 17:** the Phase 16 checkpoint `data/backups/close-phase16-20261207-2248/`. D-93 to D-97 and O-41 were logged after it was made.
- **Code after Phase 17:** the Phase 17 checkpoint `data/backups/close-phase17-20261208-0130/` (`git-state.txt`, `code-tracked.patch`, `code-untracked.tar`, `SHA256SUMS`; verified with `sha256sum -c` and `git apply --check --reverse`). D-99 to D-106 and O-42 were logged after it was made.
- The main tree's files just before the 17A merge are in the session scratchpad (`p17/pre17a-main/`), which a cleanup may remove.

## Open questions for the owner

- **O-41:** where should a Construction project's link and unlink be recorded? Its timeline is visible to everyone who sees the project, which D-95 forbids. Today only the current link's "who and when" is kept.
- **O-09** (person links) applies to D-97.
