# Phase 13 report: Financial money engine, records schema, V3.3 import and pages

**Date:** 2026-12-07 (Asia/Singapore). **Status:** 13A (shared rules, backend, migration 33) and 13B (pages, e2e) are merged and verified (see Verification).

D-75 and D-76 await owner confirmation. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 12 completed, please proceed to phase 13-16" authorizes this phase.
No production restart, deployment or production migration was performed.

## Result (13A: money engine, permissions, schema, import)

- **Money engine (D-75, `shared/src/money.rs`)**, used by the server and the browser:
  - **Types:** amounts are whole centavos (`Cents`); quantities are ten-thousandths (`Qty`).
  - **Rounding:** half away from zero, only at input, at quantity × unit price and at division. Sums and balances are exact. An overflow is an error.
  - **Refused:** negative amounts.
  - **No floats:** a number from a legacy file becomes its decimal text first.
  - **Expressions:** typed expressions (`+ - * / ( )`) are evaluated as exact fractions, with no eval.
  - **Money as text:** one function, `₱1,234.56`.
- **Totals follow BMP V3.3:**
  - effective price = max(0, max(0, price − discount) + charges);
  - paid = down + full + paid charges, without double counting;
  - committed includes quotes;
  - pending = max(0, committed − paid) over the project;
  - cash = income − paid.

  Beside them, "pending by purchase" and "overpaid" are shown, so one overpaid purchase can't hide another's balance. A stage never implies a payment.
- **Permissions (D-76).**
  - Three new permissions, off for every role, Office Admin included:
    - "See Financial records" (`ViewFinancial`);
    - "Record Financial work" (`EditFinancial`);
    - "Approve Financial decisions" (`ApproveFinancial`).
  - All three need the Financial workspace (`AccessFinancial`). A VIP may hold only the first. A Maytungkulin gets none. The total is 52.
- **Schema** (migration `m20261224_000033_financial`, additive): 12 `bmp_*` tables.
  - **Columns:** money is `BIGINT` centavos with CHECKs; quantities are ten-thousandths, with CHECK > 0.
  - **Rows:** each has an origin (import or native) and a version.
  - **Audit:** an append-only `bmp_audit_events` table.
  - **Import tables:** import batches, a sealed raw archive of every source record, and review items.
  - **`down`:** drops only what 33 adds.
  - **Registration:** the tables are in `tables.rs`, the package registry and `BMP_SEALED`. Migration 32 is restorable.
- **V3.3 import** (`backend import-financial <file> [--commit]` and `POST /api/financial/import`):
  - **Dry run by default.** A dry run needs "Record Financial work". A commit needs "Approve Financial decisions" plus the file's own SHA-256, because no file is registered yet (D-04).
  - **Version:** V3.3 only. V3.1 and the legacy V1/V2 formats are refused before anything is written.
  - **Safety:** additive and transactional; it never deletes. Importing the same file again changes nothing. A different file reusing an id raises a review item instead of overwriting.
  - **Review items:** anything unclear, such as an unknown key, an unreadable amount or date, a broken link, an ambiguous full payment, a missing flag or a rounded value, becomes one of 20 review-item kinds. Unknown values stay empty; nothing is invented.
  - **Sealed (O-08, proposed):** client, income source, notes, audit details and the raw archive. Supplier, item names, amounts and dates stay readable for search and reports.
- **API:**
  - `GET /api/financial/projects` and `GET /api/financial/projects/{id}/totals` ("See Financial records");
  - `GET /api/financial/review` ("See Financial records"), and resolving a review item ("Approve Financial decisions", with a reason);
  - the import.

  `GET /api/financial` is unchanged. No project, BOQ, purchase or income edits yet: those are Phases 14–16.
- **Sample data:** `reset-sample` imports a synthetic V3.3 fixture, which holds the BMP demo project and edge cases. The demo project's totals reproduce V3.3's: budget ₱267,200, committed ₱247,000, paid ₱96,000, pending ₱151,000, income ₱300,000, cash ₱204,000.

### Lead review before merging 13A

- **Rounding, checked against BMP's code.**
  - BMP JS `Math.round((num + Number.EPSILON) * 100)` (`src/js/app.js:14`) and Rust `((val + epsilon) * 100.0).round()` (`rust/bmp_core/src/money.rs:18`) agree on every non-negative half. They differ only on negative halves, which are now refused.
  - Both work on binary floats. A rerun of the comparison found that for 18,334 of the 300,100 half-centavo amounts from 0.005 to 3,001.005, BMP gives one centavo less than exact rounding. The first is 2.135: BMP gives 2.13, the engine 2.14.
  - An imported amount with more than two decimals raises a "rounded amount" review item that keeps its original text.
- **The paid rule for an unknown flag** matches V3.3's `getPurchasePaymentBreakdown` (`app.js:2821–2841`) term for term. V3.3 counts a charge without a paid flag as paid (`paid !== false`, `app.js:2748`). The engine does the same, keeps the flag empty and raises a review item.
- **Found in BMP's own demo data:** one purchase (LED strips) is overpaid by ₱1,000. V3.3's pending, ₱151,000, absorbs it; the per-purchase pending is ₱152,000. The import raises an "overpaid" review item instead of hiding the difference.
- **The implementer ran no database tests.** The lead ran them in the worktree: 208 of 208 backend tests passed, including the 24 Financial tests, with none skipped.

### Lead changes after merging 13A (found while mapping the register)

- **"Committed balance" meant something else.**
  - The engine computed committed − paid. BMP V3.3's dashboard "Committed" balance is income − committed (`committedBalance = Money.sub(totalIncome, purchaseTotal)`, `app.js:896`), ₱53,000 for the demo.
  - It now follows V3.3. Pending is unchanged.
  - The totals also give V3.3's "% used", committed ÷ budget (`app.js:872`; 92.4% for the demo), in tenths of a percent, and nothing when there is no budget.
  - The demo test asserts both.
- **Imported attachments are checked like photos.**
  - The importer stored any bytes under whatever type the file claimed.
  - It now stores only JPEG, PNG or WebP pictures whose bytes match their label, or PDFs, as `media::save_data_url` checks photos.
  - Anything else stays in the sealed raw archive only and raises a "bad attachment" review item.
  - A test covers a script labelled as a PNG, a mismatched label, SVG and HTML.

## Result (13B: pages)

Four read-only Financial pages. Nothing on them edits a project, BOQ item, purchase or income: that is Phases 14–16.

- **Who sees what** (the server decides; the pages show its answer):
  - **No `AccessFinancial`, or Workspaces off:** the two existing empty states.
  - **`AccessFinancial` without "See Financial records":** `/financial` says "Financial records aren't open to you" (`financial-empty`, which spec 49 relies on). The other three pages say the same and show no sub-navigation.
  - **"See Financial records":** Overview and Review.
  - **"Record Financial work":** adds Import, where a file can be checked (a dry run).
  - **"Approve Financial decisions":** adds Resolve on the review queue and the Import button after a check.
  - **The owner:** reads Overview, totals and Review. Record and Approve stay refused even when ticked (D-76).
- **`/financial` (Overview):** the project list from the server. Each row shows:
  - the name, status, start date and an "Imported" marker;
  - the counts of BOQ items, purchases and incomes;
  - the open review items, linked to the queue.

  An empty list says "No Financial projects yet", with a link to Import for those who may record.
- **`/financial/projects/:id` (project totals):**
  - **The six figures:** budget, committed, paid, pending, income and cash.
  - **Beneath them:** variance, pending by purchase, overpaid and the committed balance (income − committed), then "% of the budget committed" and the sentence on what pending means.
  - **The checks:** "All checks pass", or each warning in words.
  - **Ambiguous purchases:** when the server reports any, a note links to the queue filtered to them.
  - **A missing project:** "This project doesn't exist or isn't open to you."
  - **Every amount:** the server's own text, with its integer centavos in `data-cents`.
- **`/financial/review` (review queue):**
  - **Filters:** status (Open by default, Resolved, All) and kind, with "Showing X of Y". "All" asks for Open and Resolved and puts the two lists together.
  - **Words for every kind:** `review_kind_words` in `shared`, with a test that none of the 20 is missing.
  - **Resolve:** opens a dialog whose Save stays off until there is a reason. A 409 shows the server's words: "Somebody already settled this item. Reload the list."
  - **Resolved rows:** show the reason and when.
- **`/financial/import` (import):**
  - **Check file:** a `.json` up to 256 MB (the route's own limit), posted as a dry run.
  - **The report:** the SHA-256; per collection, what is in the file, what would be added, what is already there, and what has the same id but different details (kept as it was); and the review items it would raise, by kind in words.
  - **A refused file:** shows the server's message.
  - **Import (approvers only):** asks "This adds N records. Nothing existing is changed or deleted." It then commits with the checked hash and links to the projects the file holds. N counts the typed records; the sealed raw copies are not counted.
  - **Wording:** the page never says "restore" or "replace".
- **Live updates:** a resolve and a committed import send the Financial live-update hint (`DataScope::Financial`), which reaches only `AccessFinancial` holders, so open Financial pages refresh. A dry run sends nothing.
- **Workspace switch:** the three new pages count as record pages, so switching workspace from them goes to the new workspace's overview.
- **Routes:** spec 36 checks all three in both designs (47 routes). The route inventory is regenerated.

**Lead review before merging 13B.**
- The diff was read in full: design tokens only; shared components (`EmptyState`, `Modal`, `Pill`, `SkeletonPage`); no raw HTML; and every hook comes before the early returns.
- 13B's totals edit was identical to the lead's 13A fix, so the three-way merge of `shared/src/money.rs` left main's file unchanged. `shared/src/financial.rs` merged without conflict.
- The lead added one check to spec 56: the copied V3.3 file's project name now holds an `<img onerror>` tag. The pages must show it as text and never run it (BMP C-4).

## Affected files

| File | Change |
|---|---|
| `shared/src/money.rs` | New: the money engine, expressions, totals, sanity checks |
| `shared/src/financial.rs` | New: field map, review kinds, API shapes |
| `shared/src/access.rs`, `shared/src/lib.rs` | Three permissions (D-76); module registration |
| `backend/src/migrations/m20261224_000033_financial.rs`, `migrations/mod.rs` | New migration 33 and its tests |
| `backend/src/services/financial_import.rs`, `services/mod.rs` | New: the V3.3 importer |
| `backend/src/routes/financial.rs`, `routes/mod.rs` | New: projects, totals, review, import |
| `backend/src/main.rs` | `import-financial` command |
| `backend/src/seed.rs` | `reset-sample` imports the synthetic fixture |
| `backend/src/tables.rs`, `services/package.rs`, `services/vault.rs` | Registry, restorable migration 32, `BMP_SEALED` |
| `backend/tests/fixtures/bmp_v33_synthetic.json`, `bmp_v31_synthetic.json` | New synthetic fixtures |
| `e2e/tests/42-role-matrix.spec.ts` | Six Financial routes: 403 for every role by default |
| `README.md` | 52 permissions; a Financial paragraph |
| `reports/ROUTE_INVENTORY.md` | Regenerated (13A, then 13B) |
| `frontend/src/views/financial.rs` | 13B: the four Financial pages |
| `frontend/src/main.rs`, `frontend/src/views/workspaces.rs` | 13B: three routes; they count as record pages for the workspace switch |
| `shared/src/financial.rs` | 13B: `review_kind_words` and its test; `TotalsReply.used_permille` |
| `backend/src/routes/financial.rs` | 13B: the Financial live-update hint after a resolve and a committed import |
| `e2e/tests/56-financial-records.spec.ts` | 13B: new, 11 tests |
| `e2e/tests/36-design-system.spec.ts` | 13B: the account also holds the three Financial permissions; three new routes (47) |

## Verification

### Found while closing

- **The review queue's kind filter showed "All kinds" when the page opened filtered** (from the project page's ambiguous-purchases link). The list itself was filtered correctly.
  - **Cause:** the `<select>`'s value was set before its looped options existed.
  - **Fix:** each option now carries `selected`, as the Access and Map Studio pages already do.
  - **Found by:** spec 56's totals test.
- **The kind filter didn't follow a link that changed only `?kind=`** (for example "Review" in the section bar while the queue was open filtered). The page stays mounted, and the filter was read only once.
  - **Fix:** the page now follows the `kind` it is given (`use_reactive`), and spec 56 checks that "Review" clears the filter and shows every open item.
  - **Found by:** the advisor's review, after the full suite had started, so the full suite ran the code before this fix. Spec 56 was rerun alone afterwards (Tests below).
- **The lead added tests for rows the draft left open:**
  - every table with a project has an index that starts with `project_id`;
  - records without an id stay apart for review and never overwrite each other (BMP C-1);
  - a date-only value is the Manila day, across the 16:00 UTC boundary (H-13);
  - a BOQ mismatch message names the item (V3.3's JS);
  - an expression may start with `.5` (bmp_core's `evalMath`);
  - spec 56's markup check (C-4).

### Tests

| Check | Result |
|---|---|
| `cargo test -p shared -p backend -p frontend` with the test database (`sitemonitor_e2e`) | shared 102, backend 212 (the database tests ran; none skipped), frontend 36. No warnings |
| `cargo check -p frontend --target wasm32-unknown-unknown` | No warnings |
| e2e specs 56, 49, 36, 42 (`run-p13b-focused-1.log`) | 33 passed; spec 56's totals test failed on the kind filter above, so 7 later spec 56 tests did not run |
| e2e spec 56 after the fix (`run-p13b-focused-2.log`) | 11 of 11 passed |
| e2e full suite (`run-p13-close-full.log`) | 417 of 417 passed in 1.0 h; none flaky. It ran the code before the kind-filter sync fix |
| e2e spec 56 after the kind-filter sync fix (`run-p13-close-56.log`) | 11 of 11 passed (1.3 min), including the new "Review clears the filter" check |
| `scripts/route_inventory.py --check` | Matches the code (47 front-end routes, as spec 36 checks) |
| `scripts/parity_check.py`, then `--rollup` | No errors; 680 rows done across the register. Matrix refreshed |

### Register

- 223 Phase 13 rows were rewritten.
- Of the 228 rows whose phase names 13:
  - 159 are Done;
  - 53 are Partly done;
  - 10 are Pending;
  - 1 is Preserved;
  - 5 were already Implemented-verified.
- **Partly done:** mostly the forms, ledger, closeout and stage moves of Phases 14–16, and the real V3.3 file (D-04).
- **The 10 still Pending:**
  - owner actions: the real V3.3 backup, BMP-071-03 and 1156-02 (D-04);
  - two import modes that are not built (BMP-760-03 merge into another project, 760-08 copy as new);
  - the save and blur behaviour of the forms (BMP-160-02, 741-02; Phases 14–16);
  - host work for Phases 09 and 20 that Phase 13 doesn't change (AUTH-116-12, AUTH-149-01, HOST-333-10, HOST-444-14).
- **Rows decided against the draft:**
  - BMP-729-05 is Done: the closeout check follows V3.3 exactly, since V3.3 takes a missing returned amount as the leftover returned (`app.js:178`, `sanity.rs:157`).
  - BMP-1024-M02 stays Partly done until closeout records a returned amount (Phase 16, O-19).

## Rollback and compatibility

- **Code checkpoint:** `data/backups/close-phase13-20261207-0934/`. The live dump used for the drill is in `data/backups/drill-phase13-20261207-0750/`.
- **Migration 33** is additive. Its `down` drops the 12 `bmp_*` tables and nothing else. Every Financial record, import batch, review decision and Financial audit row is lost on rollback, so take a package first.
- **Older packages restore:** migration 32 is in `RESTORABLE_OLDER`, and the new tables start empty.
- **Permissions:** the three new Financial permissions are off for every role. Older code ignores a stored grant of an unknown permission, as with earlier permissions.
- **No change** to the host's existing tables, routes or reports.

### Restore drill (D-06), 2026-12-07 07:50, migrations 22–33

| Step | Result |
|---|---|
| Source | `data/backups/drill-phase13-20261207-0750/sitemonitor.dump`, a read-only dump of the live database at `000021`. SHA256SUMS recorded |
| Restore into `sitemonitor_restore_drill` (recreated; never live or e2e) | 58 tables |
| `backend audit-data` with a debug build of the merged code | 000022–000033 applied in 5.1 s. 175 workers; every `_plain` count 0, including the new `financial_sealed`; no unreadable enum values |
| `backend verify-key`, read-only with the live key | 175 worker profiles opened, 0 failed. Every sealed column, the 13 new Financial ones included, is empty with 0 failures |
| Row counts after migration | All 57 original tables unchanged (`seaql_migrations` 21 → 33). Of the 42 new tables, only `maintenance_classifications` has rows: the 6 live report snapshots, classified General (two more than at the Phase 12 drill, from use since then). The 12 `bmp_*` tables are empty: the live database has no Financial import |
| Server start on the migrated copy (port 8739, a scratch copy of the key, deleted afterwards) | `/api/health` ok and the app page answers 200. `/api/financial/projects` answers 401 without sign-in. The scheduler started and removed 40 expired sessions in the copy. No errors in the log |

**Not covered:**
- `down()` for migration 33 on a database. Its test checks the SQL text: every table is listed for `down` and in the registry.
- A V3.3 import into the drill copy: the real file awaits D-04. The synthetic fixture covers the import in the unit and e2e tests.
- A signed-in session on the drill copy.
- The live database itself: it is still at `000021`, and the live server was not restarted.

## Open questions for the owner

- **O-16:** the rounding rule (D-75 proposes half away from zero, applied on exact decimals).
- **O-02:** whether a legacy full payment includes paid charges (unknown imports keep V3.3's rule, with a review item).
- **O-01:** whether "committed" keeps including quotes (kept, as in V3.3).
- **O-03:** pending and overpayment (V3.3's figure kept; per-purchase pending and overpaid shown beside it).
- **O-08:** which Financial fields are sealed.
- **D-04:** the real V3.3 backup file. Until it is supplied, everything is tested on synthetic data.
