# Phase 15 report: Financial purchases, payments and stages

**Date:** 2026-12-07 (Asia/Singapore). **Status:** 15A (shared rules, server-side stages, one audited write path, routes) and 15B (pages, e2e spec 58) are merged and verified: the full e2e suite passed (439 of 439) on the final code. **Phase 15 is closed.**

D-80 to D-83 are logged as "Proposed, awaiting owner confirmation", with D-75 to D-79. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 12 completed, please proceed to phase 13-16" authorizes this phase.

## Scope

Purchases with their charges, delivery batches and BOQ links: create, edit, stage moves, bulk stage, duplicate and delete, with duplicate warnings and the review queue deciding first. The register names 64 rows for Phase 15. Incomes, the ledger, receipts, closeout, undo and keyboard shortcuts are Phase 16.

**No migration.** Migration 33 already holds every column (`bmp_purchases`, `bmp_purchase_boq`, `bmp_charges`, `bmp_batches`), and its audit CHECKs already allow `purchase`, `charge` and `batch` entities and the CREATE, UPDATE and DELETE actions. A stage move is an UPDATE.

## Decisions (proposed, awaiting owner confirmation)

- **D-80, one purchase rule on every path.** Item, supplier, delivery date and a price above zero are required. The discount can't exceed the price. A bad charge or batch is refused in words that name its line, never dropped. The full-payment flag is always stated. Overpaying is allowed and shown (O-03). While a purchase has an open `AmbiguousFullPayment` or `MissingFlag` review item, every write to it is refused until an approver settles the item.
- **D-81, stages on the server.** Every write checks the gate of the stage it lands on, using the price with charges (H-02). A save advances the stage by itself, never backwards. Moving back needs "Approve Financial decisions" and a reason (O-18). Bulk moves go forward only and are all or nothing.
- **D-82, duplicate warnings.** On create only, across the project: a 409 names up to three matches, and the page asks before resending. Two rules: same day, and near (within three days). Both compare exact centavos.
- **D-83, duplicating and deleting.** A copy starts at Quote with no payments, its charges unpaid and its batches not received. Only native purchases without files are deleted, by an approver with a reason; the audit keeps a sealed copy for Phase 16's undo.

## Result 15A

- **`shared/src/money.rs`:** `Stage::rank`, `auto_stage`, `DupKey`, `DupRule`, `duplicate_rule`.
- **`shared/src/financial.rs`:**
  - inputs: `ChargeInput`, `BatchInput`, `PurchaseInput`, `PurchaseUpdate`, `StageRequest`, `VersionedId`, `BulkStageRequest`, `BulkDeleteRequest`;
  - validation: `ValidCharge`, `ValidBatch`, `ValidPurchase` and `validate_purchase`;
  - replies: `ChargeRow`, `BatchRow`, `PurchaseRow` (`money()` and `settle()` are the one place the derived figures, the next stage and its gate are computed), `ProcurementSummary`, `PurchaseBoard` and `summarize`.
- **`backend/src/services/financial_purchase.rs` (new):** `purchase_board`, `purchase_row`, `project_of_purchase`, `create_purchase`, `edit_purchase`, `set_stage`, `bulk_stage`, `duplicate_purchase`, `delete_purchases`. It reuses Phase 14's helpers, made `pub(crate)` in `financial_write.rs`. Each write locks the project row first, then the purchase.
- **Routes** (under `/api/financial`; read = See Financial records):

  | Method and path | Permission | Answers |
  |---|---|---|
  | GET `/projects/{id}/purchases` | ViewFinancial | `PurchaseBoard` |
  | POST `/projects/{id}/purchases` | EditFinancial | `PurchaseRow`; 409 for a likely duplicate until `duplicate_ok` |
  | POST `/projects/{id}/purchases/stage` | EditFinancial | `PurchaseBoard` |
  | POST `/projects/{id}/purchases/delete` | ApproveFinancial, with a reason | `PurchaseBoard` |
  | GET `/purchases/{id}` | ViewFinancial | `PurchaseRow` |
  | PUT `/purchases/{id}` | EditFinancial; moving back also needs ApproveFinancial and a reason | `PurchaseRow` |
  | POST `/purchases/{id}/stage` | as PUT | `PurchaseRow` |
  | POST `/purchases/{id}/duplicate` | EditFinancial | `PurchaseRow` |

- The idempotency layer covers these routes. A failed reply releases its request key, so a confirmed duplicate can be resent with the same key.
- `e2e/tests/42-role-matrix.spec.ts`: 8 new rows, 403 for every role by default. `ROUTE_INVENTORY.md` is regenerated, and `--check` passes.

### Lead review before merging 15A

- **The database tests ran on `sitemonitor_e2e` before the merge.** All 13 new ones passed, along with the 32 existing Financial tests (45 in all).
- **Create checked duplicates before the stage gate.** A purchase that was both a likely duplicate and blocked would ask "Save anyway?" first and then be refused anyway. The gate now comes first.
- **Bulk stage and bulk delete locked a purchase's project before checking it was the right project.** A stray id from another project would briefly lock that project. The project is now checked before the lock.
- **The implementer reported the route inventory as "already stale".** It wasn't: with row numbers and line references set aside, the only changes are the 8 new routes and the two counts. The existing file passed `--check` before 15A.

### Kept as built

- **Bulk status codes.** A bulk move answers 409 when any failure is a stale version or an open review item, and 400 when only gates fail. A bulk delete answers 409. The words start "Nothing was changed." and name up to five purchases.
- **A move back that the batches or a down payment would undo** is refused in words ("Every batch is received, so it stays Delivered: untick a batch first.") rather than silently kept.
- **Imported raw columns.** Editing an imported purchase leaves its `*_raw` text, such as an unreadable source date, beside the corrected value. That keeps what the import saw.
- **Imported children.** Charges and batches imported in one transaction have no stable order among themselves. They list by date, then creation, then id.

## Result 15B

- **A third project tab, Purchases** (`frontend/src/views/financial_purchases.rs`, new; `financial.rs` wires it in and shares `Fig`, `date`, `word_for`, `settle`, `DeleteDialog` and a few helpers as `pub(crate)`):
  - **summary:** Committed, Down payments, Full payments, Paid charges and Balance from the server's `ProcurementSummary`;
  - **Board or Table** (`Segmented`), remembered per project:
    - **Board:** four stage columns with counts, plus "No stage" only when an imported purchase has none. Cards show the figures. "Move to <next stage>" opens the form with the server's words when a gate refuses (BMP-258-04);
    - **Table:** select with Shift-click ranges and select-all; sort by item, price, supplier, stage (pipeline order) or date; search debounced 150 ms; an amount range on the effective price. Bulk Mark Delivered, Mark Paid and Delete (with a reason). Double-click inline edit of item, supplier and price;
  - **form** (`Modal`): every field, a BOQ checklist, charge and batch lines, errors as you type, and live figures from the engine with the stage it will save as. Earlier stages are offered only to approvers, with a required reason. The duplicate warning offers "Save anyway". Duplicate and Delete are in the footer. A viewer gets the form read-only;
  - the last supplier and stage are remembered per project (`fin-purchase-defaults-<id>`), and the view, search, sort and range under `fin-purchases-<id>`.
- **`PurchaseRow::input()`** in `shared` replaces the backend's private `input_of`, so the page and the server share one mapping for inline edits. This was the one backend change in 15B.
- **`DeleteDialog`** takes an optional list of purchases, so single and bulk purchase deletes use one dialog and one route.
- **e2e spec 58** (`58-financial-purchases.spec.ts`, new) has 10 tests; see Tests.

### Lead review before merging 15B

- **The table's price column.** The spec asked for an "Effective price" column, but inline edit changes the stored price, so a purchase with charges showed one figure and opened another for editing. BMP's table shows the stored price ("Actual Price"). The column is now "Price": it shows and sorts the stored price, and the amount range still reads the effective price (BMP-265-04). The spec was wrong here, not the implementer.
- **`cargo test -p frontend` alone did not compile.** The new unit tests used `Uuid::new_v4`, which needs uuid's `v4` feature. The frontend doesn't enable it; the combined `-p shared -p backend -p frontend` run passed only because the backend does. The tests now use a counter-based id helper.

### Lead changes after merging 15B

- **An unused import warning in the release build** (`BatchInput`, `ChargeInput` in `financial_purchase.rs`). Moving `input_of` into `shared` left them used only by the tests, and `cargo check --tests` doesn't report that. They moved into the test module. The close-out now also runs `cargo check` without `--tests`.
- **Spec 58's first run failed in its helper, not the page.** `openPurchases` waited for the board, but a project with no purchases correctly shows the empty state, which the same test checks a line later. The helper now accepts either. The 9 tests behind it hadn't run (serial mode); the rerun passed 10 of 10.

## Affected files

| File | Change |
|---|---|
| `shared/src/money.rs` | `Stage::rank`, `auto_stage`, `DupKey`, `DupRule`, `duplicate_rule`, and their tests |
| `shared/src/financial.rs` | Purchase inputs, validation, replies, `PurchaseRow::money`/`settle`/`input`, `summarize`, and their tests |
| `backend/src/services/financial_purchase.rs` | New: the purchase write path and 10 database tests |
| `backend/src/services/financial_write.rs` | Helpers and the test module made `pub(crate)` for reuse |
| `backend/src/services/mod.rs` | The new module |
| `backend/src/routes/financial.rs` | 8 purchase routes and 3 database tests (board and dashboard agree, the review queue decides first, a re-import keeps the edit) |
| `frontend/src/views/financial_purchases.rs` | New: the Purchases tab and 7 unit tests |
| `frontend/src/views/financial.rs` | The third tab and shared helpers; `DeleteDialog` takes a list |
| `frontend/src/views/mod.rs` | The new module |
| `e2e/tests/58-financial-purchases.spec.ts` | New: 10 tests |
| `e2e/tests/42-role-matrix.spec.ts` | 8 purchase routes, 403 for every role by default |
| `docs/merge/unified-integration/reports/ROUTE_INVENTORY.md` | Regenerated (283 method and path pairs) |
| `docs/merge/unified-integration/reports/DECISION_LOG.md` | D-80 to D-83 |
| `docs/merge/unified-integration/reports/PARITY_REGISTER.md`, `02_FEATURE_PARITY_MATRIX.md` | 66 rows; the matrix rollup |
| `docs/merge/unified-integration/reports/PHASE_15_REPORT.md` | This report |

## Verification

### Tests

| Check | Result |
|---|---|
| `cargo test -p backend financial` with the test database, in the 15A worktree before the lead's changes | 45 passed: the 13 new purchase tests and the 32 existing Financial tests |
| `cargo test -p shared -p backend -p frontend` with the test database, in the 15A worktree after the lead's changes | shared 117, backend 229, frontend 40; `cargo check --tests` on all three: no warnings |
| Main tree after merging 15A: `cargo check --tests` (shared, backend, frontend), `cargo check -p frontend --target wasm32-unknown-unknown`, `route_inventory.py --check` | No warnings; the inventory matches the code |
| Main tree after merging 15B, with the test database (`main-unit-15b`) | shared 117, backend 229, frontend 47; the release build then showed the unused-import warning above |
| e2e specs 36, 42, 56, 57, 58 (`run-p15-focused-1.log`) | 36, 42, 56 and 57 passed (37), with the Purchases tab inside spec 36's design sweep; spec 58 failed in its helper (above), so 9 of its tests did not run |
| e2e spec 58 after the helper fix (`run-p15-focused-2.log`) | 10 of 10 passed (1.5 min) |
| Final code: `cargo check` with and without `--tests` (shared, backend, frontend), the wasm check, `route_inventory.py --check`, and `cargo test -p shared -p backend -p frontend` with the test database | No warnings; the inventory matches; shared 117, backend 229, frontend 47 |
| Full e2e suite on the final code (`run-p15-close-full.log`, both designs, `sitemonitor_e2e` on port 8738) | 439 of 439 passed in 58.5 min; none flaky, none retried |

### Register

- **66 rows updated** by the session's `register_15.py`, which refuses to write unless every open row naming Phase 15 is covered:
  - **Done or Fixed:** the purchase rows (board, table, form, links, payments, charges, batches, stages, gates, auto-advance, duplicates, bulk, copy, delete, remembered view), H-2, H-3, M-7, and BMP-1164-03, 1164-04, 1164-11 and 189-03, which had waited for Phase 15;
  - **Partly done**, with the rest in Phase 16: the file badge (265-05), income defaults (589-07), the undo of deletes (928-H06), the attachment duplicate rule (1024-M08), the card menu (1054-L07), quick search (1093-06) and the income duplicate rule (1164-06);
  - **Pending:** BMP-706-02 (the attachment rule) moves to Phase 16 with receipts;
  - **The multi-phase rows** (13–16, 14–16) record Phase 15's share and stay Partly done.
- The register's Destination column named tables that don't exist (`bmp_payments`, `bmp_purchase_boq_links`, `bmp_delivery_batches`). Seven rows (BMP-265-07, 265-08, 265-10 and the field rows 505-PUR-03, -10, -15 and -21) now name the real ones: `bmp_purchase_boq`, the payment columns of `bmp_purchases`, and `bmp_batches`.
- `scripts/parity_check.py`: no errors; **775 done rows** (726 after Phase 14). `--rollup` refreshed `02_FEATURE_PARITY_MATRIX.md`.
- Line endings kept: CRLF throughout, 1,833 lines.

## Rollback and compatibility

- **No migration**, so the database needs no rollback. Old code ignores native purchases: they are ordinary migration-33 rows with `origin = 'native'`.
- **Code before Phase 15:** the Phase 14 checkpoint `data/backups/close-phase14-20261207-1258/`. D-80 to D-83 were logged after it was made.
- **Code after Phase 15:** `data/backups/close-phase15-20261207-1603/`, in the same format.
- The main tree's files just before each merge are also in the session scratchpad (`p15/pre-merge/`), which a cleanup may remove.

## Open questions for the owner

- **O-18:** may a purchase move back a stage? D-81 proposes yes, by an approver with a reason.
- **O-02:** does a full payment include the charges? A native purchase states it (D-75). Imported ones with an unclear answer wait in the review list, and D-80 keeps editors from settling them.
- **O-03:** pending and overpayment. Overpaying is allowed and shown, not refused (D-80).
- **O-22:** do Financial edits need an approval workflow? None is built. Only moving back and deleting need an approver.
- **O-10:** deleting with history. D-83 applies D-77's rule to purchases.
- **D-80 to D-83** await confirmation, with D-75 to D-79.
