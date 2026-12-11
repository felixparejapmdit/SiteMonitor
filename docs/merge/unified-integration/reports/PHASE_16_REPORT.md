# Phase 16 report: Financial incomes, receipts, ledger, closeout, audit trail, undo, encoding, costing and keys

**Date:** 2026-12-07 (Asia/Singapore). **Status:** 16A (shared rules and server routes), 16B (pages), 16C (receipt encoding, costing, printing, CSV export) and 16D (keys, quick search, row menus, unsaved-change prompts, first-visit help) are merged and verified. The full e2e suite ran once on the merged code: 464 passed, 1 failed, 16 not run. The failure was a real race in the BOQ tab. The fix is one closure; after it, spec 61 (23 of 23, including a test that fails every time on the old code) and spec 57 (12 of 12) passed. The full suite was not repeated. **Phase 16 is closed.**

D-84 to D-92 are logged as "Proposed, awaiting owner confirmation", after the Phase 15 checkpoint. Changes are in the working tree; nothing is committed.
The user's instructions "after the phase 12 completed, please proceed to phase 13-16" and "after phase 16 completed, proceed to 17–19 phases" authorize this phase.

## Scope

The rest of BMP's project work: incomes, receipt files, the ledger, closeout and reopen, the audit trail, undo of deletes, the receipt-encoding workspace, the costing view, printing and export, and the keyboard shortcuts, quick search, row menus and unsaved-change prompts. The register names 167 rows for Phase 16 (159 open).

Four sub-phases: **16A** the server side (incomes, files, closeout, ledger, audit read, restore), **16B** the pages for those, **16C** encoding, costing, print and export, **16D** keys, quick search, menus, prompts and the first-visit banner.

**No migration.** Migration 33 already holds `bmp_incomes`, `bmp_attachments`, the closeout columns of `bmp_projects` and the audit CHECKs (`income`, `attachment`; `CLOSEOUT`, `REOPEN`). A restore is audited as `CREATE` with the reason "Undo of a delete", because the action CHECK has no `RESTORE`.

## Decisions (proposed, awaiting owner confirmation)

- **D-84, incomes.** Editors create and edit; the date is required and the amount is above zero, read exactly. A likely duplicate (same centavos, date and source) is a warning on create only. Approvers delete native incomes without files, with a reason.
- **D-85, receipt files.** JPEG, WebP or PNG, shrunk in the browser to 1400 px; the server re-checks type, size (10 MB) and pixels (40 MP). Stored once by SHA-256 beside the imported files and read only through the Financial route. Editors attach; approvers remove, with a reason; the stored file is never deleted. The same picture on another record is a warning.
- **D-86, closeout and reopen.** Approvers only. Audited, or Completed with the return (amount up to the surplus, default the surplus; the return date in Manila, not in the future). Completed goes back to Audited only through Reopen. Reopen needs a reason and keeps the auditor and notes. Both are audited. The returned amount is never a ledger outflow (O-19).
- **D-87, the ledger.** One shared builder; payments from the money engine, so the closing balance equals the dashboard's cash. A payment is dated by its own date, else the delivery date; with neither it is undated and listed after the dated ones (O-17). Same date: incomes first, then creation order (fixes M-3).
- **D-88, the audit trail.** Read by anyone who can see Financial records; time, person, record, action and reason; sealed copies stay sealed (O-25).
- **D-89, undo is a restore through the server.** Deletes only; same ids, children, links and creation time; approvers; at most 10 steps on the page; a bulk delete is one step; redo deletes again with the first reason.
- **D-90, encoding**, **D-91, costing, print and export**, **D-92, keys, palette and menus:** see the decision log; they apply to 16C and 16D.

## Result 16A

- **`shared/src/financial.rs`:** `IncomeInput`, `IncomeUpdate`, `ValidIncome`, `validate_income`, `IncomeRow`, `AttachmentRow` (with `version`, always 1, for the remove request), `AttachRequest`, `CloseoutStatus`, `CloseoutRequest`, `ReopenRequest`, `MAX_SOURCE`, `MAX_CATEGORY`, `MAX_NOTES`. `PurchaseRow` gains `files`; `ProjectRow` gains the closeout fields and `surplus` (filled on the project's own reply, 0 in the list).
- **`shared/src/money.rs`:** `IncomeKey`, `income_duplicate`.
- **`shared/src/financial_ledger.rs` (new):** `ledger()` with `Ledger`, `LedgerGroup`, `LedgerChild`, `LedgerSummary`; `AuditQuery`, `AuditRow`, `AuditPage`; `RestoreRequest { events, records }`, `RestoreReply`, `RestoredRow`.
- **`backend/src/services/media.rs`:** the picture checks moved out of `save_data_url` into `decode_data_url`, which both use.
- **New services:** `financial_income.rs` (incomes and receipt files), `financial_closeout.rs` (closeout, reopen, surplus, the ledger read), `financial_restore.rs` (the audit read and restore). The project and BOQ snapshots in `financial_write.rs` are widened (creation time and creator; closeout fields), and purchases seal their creator, so a restore rebuilds every column.
- **Routes** (under `/api/financial`, behind the Financial gate):

  | Method and path | Permission | Answers |
  |---|---|---|
  | GET `/projects/{id}/incomes` | ViewFinancial | `Vec<IncomeRow>` |
  | POST `/projects/{id}/incomes` | EditFinancial | `IncomeRow`; 409 for a likely duplicate until `duplicate_ok` |
  | GET `/incomes/{id}` | ViewFinancial | `IncomeRow` |
  | PUT `/incomes/{id}` | EditFinancial | `IncomeRow` |
  | POST `/incomes/{id}/delete` | ApproveFinancial, with a reason | 204 |
  | POST `/purchases/{id}/attachments`, `/incomes/{id}/attachments` | EditFinancial (16 MB body) | `AttachmentRow`; 409 when the picture is on another record until `duplicate_ok` |
  | GET `/attachments/{id}` | ViewFinancial | the picture (`nosniff`, private cache, inline file name) |
  | POST `/attachments/{id}/delete` | ApproveFinancial, with a reason | 204 |
  | POST `/projects/{id}/closeout` | ApproveFinancial | `ProjectRow` |
  | POST `/projects/{id}/reopen` | ApproveFinancial, with a reason | `ProjectRow` |
  | GET `/projects/{id}/ledger` | ViewFinancial | `Ledger` |
  | GET `/audit?project=&action=&before=` | ViewFinancial | `AuditPage` (50 a page) |
  | POST `/audit/restore` | ApproveFinancial | `RestoreReply` |

- The idempotency layer covers every new write (`routes/mod.rs`: `financial::routes()` is merged before `idempotency::layer` is added as a route layer; GET and HEAD are skipped).
- `e2e/tests/42-role-matrix.spec.ts`: 14 new rows. `ROUTE_INVENTORY.md` regenerated; `--check` passes.

### Lead review before merging 16A

- **The database tests ran on `sitemonitor_e2e` in the worktree before the merge** (the implementer may not run them): backend 249, frontend 47, shared 125, all passed, none skipped.
- **A spec gap, fixed while 16A was being built.** The delete routes don't return their audit event ids, so the page couldn't name what to undo. Restore also takes record ids (each record's latest native delete) and answers the restored versions, so redo can delete again.
- **Checked by reading:** receipts lock the project, then the owner; only a 64-character hex hash ever becomes a path; the stored file is never deleted; the download needs "See Financial records" and only names the three picture types. Closeout's returned amount goes through the engine, which refuses negatives. Restore refuses everything that needs no write before writing anything, locks each project once in id order, restores a project before what is in it, and answers "It's already back." when an insert loses a race.
- **Line endings:** the four new files follow the LF of the other Financial services; changed files keep their own.

### Kept as built

- Undated ledger groups are listed last in the newest-first display (the spec placed undated entries last only in the running balance).
- The audit cursor is `<time>|<id>`; `restorable` is false when a later native delete of the same record exists.
- Extra guards: closeout limits the auditor and reference to 200 characters and the notes to 2,000; reopening a project that isn't closed is a 409.

## Result 16B

The pages for 16A's routes. No server change.

- **New views:** `financial_ledger.rs` (the Ledger tab and the income form), `financial_receipts.rs` (attach, thumbnails, the gallery), `financial_closeout.rs` (the closeout and reopen dialogs and the dashboard's closeout card), `financial_audit.rs` (the audit page), `financial_undo.rs` (the undo and redo stacks and Ctrl/Command+Z and +Y).
- **The project page** (`financial.rs`): tabs Dashboard, Ledger, BOQ, Purchases; the header has the closeout button (approvers) and an "Audit trail" link; the Financial section links gain "Audit". The delete dialog records an undo step.
- **Purchases** (`financial_purchases.rs`): receipts on each purchase, a file-count badge, and no Delete on a purchase that has files (the server refuses that delete too).
- **New route** `/financial/audit?:project` (`FinancialAudit`), added to spec 36's route list (47 → 48). `ROUTE_INVENTORY.md` regenerated; its "In design spec 36" column shows NO for this route and for Phase 15's `/financial/review?:kind`, because the script doesn't match routes with a query part. Spec 36 does list both.
- **Shared pieces:** a toast can carry one action button (`toast_with_action`, `ToastAction`, the `toast-action` button); `media_canvas::shrink_image` shrinks a picture to 1400 px in the browser before upload; the undo stacks are cleared on sign-out.
- **Storage:** remembered Ledger filters and income defaults (source, category) per project in `localStorage`; the undo stacks live in memory only.
- **Test ids:** `fin-led-*`, `fin-inc-*`, `fin-gal-*`, `fin-audit-*`, plus the closeout and receipt ids; listed in spec 59.
- **Unit tests (frontend, 68 in all, 21 new):** the Ledger filters (inclusive dates, amount range, text, filters never change a balance, one purchase open at a time, remembered keys), the income form round trip, gallery zoom and wrap, closeout refusals placed beside the field, the closeout limits, the audit time in Manila, the audit query, action words and tones, and the undo stacks (ten steps, redo cleared by a new delete, a bulk delete as one step, redo sends the restored versions, a toast undoes its own delete, the shortcuts).
- **e2e `59-financial-ledger.spec.ts`, 10 tests:** an income and the Ledger summary against the dashboard; a duplicate income; ledger order, balances and filters; attaching receipts and the gallery; removing a receipt; closeout and reopen; undo by toast and by Ctrl+Z/Ctrl+Y; the audit page and Restore; a viewer's read-only Ledger and a 403; both designs and a 390 px phone.

### Lead review before merging 16B

- **A bug, fixed before the merge.** An older delete's Undo toast restored the *newest* delete, because undo always took the top of the stack. Now the toast undoes its own step wherever it sits (`Stacks::take` with the step's ids); the keyboard still undoes the latest; a step already undone does nothing. A unit test covers it.
- **CSS rebuilt by the lead** with the repository's Tailwind (the implementer may not run it); the new classes (`h-[60vh]`, `max-h-full`) are in `frontend/assets/tailwind.css`.
- **Checked:** colours only through the tokens; `.glass` not used; dialogs use `Modal`; no design branching in Rust.

### Kept as built

- The Ledger offers Delete on an imported income (the Ledger group doesn't carry the origin); the server refuses it with words, which the page shows.
- The gallery is a modal beside the purchase or income modal, not inside it.
- The keyboard listeners use `document::eval`, like the rest of the app.
- A closeout refusal is placed beside its field by matching the server's words.
- A date filter hides undated groups.

### Risks

- Drag-and-drop of a receipt has no e2e test (Playwright's file picker is tested instead).
- The receipt test relies on the browser's WebP re-encoding giving the same bytes twice for the duplicate warning.

## Result 16C

Receipt encoding, the costing view, printing and the CSV export (D-90, D-91). No server change.

- **Encode receipts** (`financial_encode.rs`, route `/financial/encode?:project`, for "Record Financial work"; linked from the Financial section links and the Purchases tab). Three panes on a wide screen (queue, picture, form), stacked on a phone. Pictures come in by picker, drop or paste (only while the page is open and no dialog is), are shrunk to 1400 px, can be zoomed and turned a quarter at a time; a turned picture is redrawn before upload (JPEG 0.75, at most 1400 px). The form is the purchase form's own pieces (`BoqPicker`, `ChargesList` and `Field`, split out of `PurchaseModal`, which uses them too). Paid defaults the payment to the engine's effective price; Deposit needs the down payment typed; Delivered and Quote pay nothing. Lock toggles keep the project, supplier and date.
  - **Save & Next** (button or Ctrl+Enter) makes the purchase through the normal route (a duplicate asks "Go back" or "Save anyway"), then attaches the picture. The picture leaves the queue only after the attach succeeds; if the attach fails, the purchase stays, the picture is marked with the server's words, and the next save only attaches it ("Attach anyway" for a picture already on another record).
  - **Keys** in one table (`KEYS`, for 16D): Ctrl+Enter, Alt+S skip, Alt+R rotate, Alt+← / Alt+→. Never behind a dialog; Ctrl+Z and Ctrl+Y are left to 16B's undo.
  - **The session tape:** total, count, a line per project, recent saves (view the picture, open the purchase), "Copy summary" ("Copied" only when the copy worked). Kept in `sessionStorage` (`fin-encode-tape`), cleared on sign-out. Queue pictures are never stored; leaving or reloading with pictures in the queue asks first.
- **Costing** (`financial_costing.rs`, route `/financial/projects/:id/costing`, for "See Financial records"; a "Costing" link in the project header): the four cards read straight from the totals (BOQ total, purchases, variance, cash), the purchases, BOQ and income tables with the server's totals, and every receipt as a thumbnail that opens the gallery. One printable sheet whose header repeats on every page.
- **Print any tab:** "Print this tab" on the project page; printing shows only the open tab, titled "<project> — <tab>", tables at 9 pt with their headers repeated, and no navigation, tab bar, buttons or fields (rules in `frontend/styles/input.css`'s first `@media print` block).
- **Export CSV** in the Purchases bulk bar: the selected purchases as `<project>-purchases-<Manila date>.csv`, with a byte order mark, RFC 4180 quoting, plain amounts, ISO dates and the formula guard; built on the page from the rows already loaded and downloaded through a Blob link that is released after the click.
- Both routes added to spec 36 (48 → 50); `ROUTE_INVENTORY.md` regenerated (its NO for `/financial/encode?:project` is the same query-part limit as above).
- **Unit tests (frontend 86, 18 new):** the CSV (quoting, the guard on each trigger character, BOM, amounts and dates, an empty selection and a safe file name); the queue (add and wrap, skip, remove, a failed attach that is retried as attach-only, rotation); the payment by stage from the engine; the tape (totals, per project, summary text, storage round trip); the key table; the costing cards; the turned-picture size.
- **e2e `60-financial-encode-costing.spec.ts`, 9 tests:** encoding the first receipt; keys, tape and copy; the duplicate and "attach anyway"; leaving with a queue, the tape after reload and sign-out; a viewer's denied card; the costing page against the dashboard; print emulation of the Purchases tab; the CSV with a guarded formula; both designs and a 390 px phone.

### Lead review before merging 16C

- **Removed: Delete on the session tape.** Every receipt on the tape has its file, and a purchase with files is never deleted (D-85; the server refuses it), so the button could only ever fail. An approver opens the purchase from the tape, removes the receipt with a reason, then deletes it, as on the Purchases tab.
- **Checked by reading:** a failed create reuses its request key only when the server never answered, so a retry can't make a second purchase; the page's listeners (keys, paste, the leave guard) remove themselves when the page goes; the costing cards add nothing up; the CSV guard runs before quoting.
- **CSS rebuilt by the lead**; the new classes and the four print class names are in `frontend/assets/tailwind.css`.

### Kept as built

- The browser's Back button is not stopped by the leave prompt (a link inside the app, a reload and closing the tab are).
- The encoder offers active and audited projects (the list's `status=active`); a completed project isn't offered there, though the server accepts its purchases and the Purchases tab still adds them.
- The form resets as soon as the purchase exists; a picture whose attach failed shows "saved, still to attach".
- Board view prints as cards; only the table prints at 9 pt.

### Risks

- Removing a picture whose attach failed leaves its purchase saved without a receipt (it is on the Purchases tab, not on the tape).
- Spec 60 relies on the same generated picture shrinking to the same bytes twice (for "already attached").

## Result 16D

Keys, quick search, row menus, unsaved-change prompts and first-visit help (D-92). One server route.

- **One shortcut table** (`frontend/src/shortcuts.rs`): every key the app handles, by scope: Everywhere (Ctrl/⌘+K, J), Financial (`?`, Ctrl/⌘+/, `/`, `\`, Ctrl/⌘+E, N then J, 16B's undo keys), Project (G then D/L/B/P/U, N then P/I/B), Purchases, BOQ and Ledger row keys, Encode (16C's keys), Gallery and Dialog (Ctrl/⌘+S, Enter in a text field, Esc). `?` or Ctrl/⌘+/ opens the help, grouped by scope. A unit test refuses a key listed twice where scopes overlap, a Financial key that shadows an Everywhere key, and any browser key (Ctrl+P, B, F, 1–9, T, W, N, L).
- **The Financial listener** (`financial_keys.rs`), mounted by the Financial pages only: never while typing or behind a dialog (except the Dialog keys), never on auto-repeat; chords wait one second and any other key cancels them; "N then …" works only on a project page for those who record Financial work. While a chord waits, `document.body.dataset.finChord` is set and the host's J ignores it, so N then J opens a new project, not job orders. 16B's undo listener and 16C's encode listener keep their own code; their keys are in the table, and a unit test fails if the encode table and the shortcut table drift apart.
- **Row keys** on the Purchases table, BOQ and Ledger: arrows, Home, End, PgUp, PgDn move a highlight (a token ring); Shift extends the Purchases selection; Space ticks a purchase or opens a Ledger row's files; Ctrl/⌘+A, E or Enter, P (the server's stage route; a refusal shows its words), Ctrl/⌘+D, Delete (approvers). **Dialog keys:** Ctrl/⌘+S presses the topmost modal's main button, never in a delete or discard question; Enter only from a text field; Esc closes one layer at a time (inline edit, question, gallery, help, form, selection, then the field).
- **Quick search** (host `QuickSearchBox`): for those holding the Financial workspace and "See Financial records", the server's Materials, Sellers (with spend), BOQ and Projects follow the pages and people; choosing one opens its project on the right tab with the row highlighted (or Purchases filtered by the seller). `>` lists the actions the person may take here (Financial tabs, new records on a project page, encode, review, audit, import, keys, replay the first-visit help, Backup and restore for those who may open Settings).
- **Server:** `GET /api/financial/search?q=&project=` (`services/financial_search.rs`, types in `shared/src/financial_search.rs`), "See Financial records". At most ten of each, best first (starts with, a word starts with, contains; `%`, `_` and `\` are themselves); `@material`, `@seller`, `@boq` limit it to one group; with a project, only its newest 40 purchases are searched; sealed fields are never searched. Spec 42 has its row; `ROUTE_INVENTORY.md` regenerated (row 80).
- **Row menus** (`financial_menu.rs`): right-click, or a 450 ms long-press on touch (a ring while pressing; a vibration where the device has one); arrows (the first ↑ lands on the last item), Enter, Esc; kept on screen at the edges. Project, BOQ row, Ledger row, purchase row or card, the selection, column headers, an empty area of a tab and a gallery picture each have their menu, with only the permitted items. "Copied" shows only when the copy worked.
- **Unsaved changes** (`financial_guard.rs`): the project, BOQ, purchase, income and closeout forms compare against what they opened with; closing a changed form asks "Discard changes?" (Keep editing is the default); an unchanged one closes at once. One `beforeunload` rule now covers a changed Financial form and 16C's non-empty encode queue.
- **First-visit help** (`financial_onboarding.rs`): a banner on the Financial overview (Appearance settings, Dismiss; no sample data), a hint bar on the project page naming the keys of the open tab, and a "Press ? for keyboard shortcuts" tip once per browser. Keys `fin-onboarding-dismissed`, `fin-hints-dismissed`, `fin-tip-shown`; none of them prints.
- **Unit tests (frontend 100, 14 new; shared 127, 2 new; backend 250, 1 new with the database):** the collision and browser-key tests and the encode drift guard; chords (the one-second window, cancelling, the project-page rule); keys while typing, behind a dialog, with Alt or on repeat; row keys by table, role and focus; the highlight at the ends; the Esc order; the `>` actions by permission and context; the menu's first ↑ and its edges; the hint text; the form snapshot; the search prefixes and escaping; the search ranking, limits, escaping, 40-purchase scope, sealed fields and permission against the test database.
- **e2e `61-financial-keys-menus.spec.ts`, 11 tests:** help; quick search with the server's groups and the highlight; `>` actions and a 403 without Financial; table keys; a viewer's keys and keys while typing, and chords; Ctrl+S and Enter, never on a delete question, and N then B; the Esc order; row menus and long-press; unsaved forms and leaving; first-visit help in both designs at 390 px.
- **Spec 61 after the merge, 23 tests.** The first 11 left items of the 16D spec unproved, so the lead added 12 more:
  - **10 written by a helper agent** and checked against the code: N then J versus bare J; Shift+↓, Ctrl+A, P and its refusal's words, Ctrl+D; Delete by role; `/` and Ctrl+E; a seller's spend and `@material`; `>` on a project page and on the overview; Copy name and middle-click; the header's sort items; Copy running balance; Ctrl+S behind a delete question.
  - **2 by the lead:** the project, BOQ row, multi-select, empty-area, gallery-picture and board-card long-press menus; the backslash key folding the side menu.

### Lead review before merging 16D

- **The search's database test failed in the worktree** (the implementer may not run it): its sample purchases had no delivery date, which the purchase rule requires (D-80). The test data was fixed; nothing in the search changed.
- **Added to that test:** the search works out the effective price in SQL (`max(0, max(0, price − discount) + charges)`, the engine's formula, so it can rank and sum sellers in one query); the test now also checks the price against the engine's own figure for the same purchase, so the two can't drift apart unnoticed.
- **Checked by reading:** the host's J keeps its behaviour and only ignores J while a Financial chord is pending; Financial hits are fetched only for those who may see them and only for the query on screen; the long-press ring is a plain rule using the accent token, in both designs.
- **CSS rebuilt by the lead**; the new classes and `[data-pressing]` are in `frontend/assets/tailwind.css`.

### Kept as built

- The highlighted purchase row is marked `aria-current` (`aria-selected` stays the ticked selection); BOQ and Ledger rows use `aria-selected`.
- BOQ hits in quick search aren't limited to the open project (purchases are, to its newest 40).
- A seller hit opens the project with most of that seller's purchases.
- "Replay the first-visit help" brings back the banner and hint bar; the tip stays once per browser.
- A viewer's E or Enter opens the highlighted purchase read-only (no Save, Close instead of Cancel), as the row's View item does. Spec 61 had expected nothing; the test now checks the read-only form.

### Risks

- The per-form "changed" checks have no unit test of their own (one shared snapshot test; spec 61 covers them in the browser).
- The first-visit tip and banner appear once in a fresh browser on any Financial page; the older Financial specs don't set the dismiss keys.

## Verification

### Tests

| Check | Result |
|---|---|
| 16A worktree, `cargo test -p shared -p backend -p frontend` with the test database (`db-16a-1`) | backend 249, frontend 47, shared 125; no failures |
| Main tree after merging 16A: `cargo check` with and without `--tests`, the wasm check, `route_inventory.py --check` | No warnings; the inventory matches the code |
| Main tree after merging 16A, with the test database (`main-unit-16a`) | backend 249, frontend 47, shared 125 |
| e2e after merging 16A: specs 42 and 58 (`run-p16a-focused-1.log`) | 15 of 15 passed (the role matrix with the 14 new routes, and purchases with `files`) |
| e2e after merging 16A: specs 56 and 57 (`run-p16a-focused-2.log`) | 23 of 23 passed (import and review; projects and BOQ with the widened delete copy) |
| 16B worktree after the lead's undo fix: the wasm check, `cargo test -p frontend` | No warnings; frontend 68 |
| Main tree after merging 16B: `cargo check` with and without `--tests`, the wasm check, `route_inventory.py --check` (regenerated for `/financial/audit`) | No warnings; the inventory matches the code |
| Main tree after merging 16B, with the test database (`main-unit-16b`) | backend 249, frontend 68, shared 125 |
| e2e after merging 16B: specs 59, 36, 58, 57 and 42 (`run-p16b-focused-1.log`) | 46 of 46 passed in 6.7 minutes, no retries (59: 10, 36: 9, 58: 10, 57: 12, 42: 5) |
| 16C worktree after the lead's review (tape Delete removed, CSS rebuilt): the wasm check, `cargo test -p frontend` | No warnings; frontend 86 |
| Main tree after merging 16C: `cargo check` with and without `--tests`, the wasm check, `route_inventory.py --check` (regenerated: 50 front-end routes) | No warnings; the inventory matches the code |
| Main tree after merging 16C, with the test database (`main-unit-16c`) | backend 249, frontend 86, shared 125 |
| e2e after merging 16C: specs 60, 36, 58, 59 and 57 (`run-p16c-focused-1.log`) | 48 passed, 1 failed, 1 not run: the CSV test expected an empty Discount, but a blank discount on a native purchase is stored as zero (the shared rule "blank is zero"), so `0.00` is right. The test's two expected rows were corrected; the serial spec's last test hadn't run |
| e2e: spec 60 again after correcting the test (`run-p16c-focused-2.log`) | 9 of 9 passed |
| 16D worktree, with the test database, after the lead fixed the search test's data | The search test passes |
| Main tree after merging 16D: `cargo check` with and without `--tests`, the wasm check, `route_inventory.py --check` (regenerated: 259 rows, 300 handlers; the search route is row 80) | No warnings; the inventory matches the code |
| Main tree after merging 16D, with the test database (`main-unit-16d`) | backend 250, frontend 100, shared 127 |
| e2e after merging 16D: specs 08, 20, 36, 37, 42, 45 and 56–61 (`run-p16d-focused-1.log`) | 75 passed, 3 failed, 27 not run, in 18.7 minutes. All three failures were in the tests: spec 56's "nothing changes" check now also skips 16C's Print button and 16D's hint-bar Dismiss; spec 57 now answers the "Discard changes?" question its changed form asks (D-92, H-15); spec 61 used a test id that doesn't exist (`fin-pur-search-input`, not `fin-pur-search`) |
| e2e: specs 56, 57 and 61 again (`run-p16d-focused-2.log`) | 26 passed, 1 failed, 7 not run. Space after clicking the Table button pressed that button, because focus stayed on it. **Fixed in the app:** moving the highlight with an arrow, Home, End or PgUp/PgDn now takes focus off a clicked button, so Space and Enter act on the row (`financial_keys.rs`) |
| After that fix: the wasm check, `cargo test -p frontend` | No warnings; frontend 100 |
| e2e: specs 56, 57 and 61 with spec 61's new tests (`run-p16d-focused-3.log`) | 27 passed, 1 failed, 16 not run. Specs 56 and 57 passed. Spec 61's viewer test expected E to do nothing (see "Kept as built"), so the test now checks the read-only form |
| e2e: spec 61 (`run-p16d-focused-4.log`) | 6 passed, 1 failed, 15 not run: the Esc test used the input's HTML id (`fin-pur-item-input`) instead of its test id (`fin-pur-item`). The lead then checked every test id and every expected wording in spec 61 against the source; no other was wrong |
| e2e: spec 61 (`run-p16d-focused-5.log`) | 21 of 22 passed. The lead's menu test had sent a synthetic `contextmenu`, which carries no pointer position; it now right-clicks the empty area for real |
| e2e: spec 61 (`run-p16d-focused-6.log`) | 22 of 22 passed |
| e2e: spec 61 with a storage check added to its row-keys test: no stored value names a highlighted or selected purchase (BMP-621-04) (`run-p16d-focused-7.log`) | 22 of 22 passed |
| e2e: spec 59 with a new test: a picture dropped on the receipt area or pasted while the form is open is attached; a paste without a picture, or with the form closed, attaches nothing (BMP-295-01, M-15) (`run-p16d-focused-8.log`) | 11 of 11 passed |
| Main tree before the full run: `cargo check` with `--tests`, the wasm check, `route_inventory.py --check` | No warnings; the inventory matches the code |
| **Full e2e suite**, 62 specs, 481 tests (`run-p16-full-1.log`) | 464 passed, 1 failed, 16 not run, in 1.0 hour. Every spec but 61 passed, and spec 61 runs last, so the 16 not run are its own. **Its failure was a real bug that only showed under load.** A "new BOQ item" command arriving while the BOQ rows were still loading was lost: the command is taken before the tab looks at its rows. **Fixed:** "new" no longer waits for the rows (`financial.rs`). Purchases and Ledger handle "new" apart from their rows and never had the bug |
| After that fix: the wasm check, `cargo test -p frontend` | No warnings; frontend 100 |
| e2e after that fix: spec 61, then spec 57 (`run-p16-full-1b-spec61.log`, `run-p16-full-1c-spec57.log`) | 22 of 22 and 12 of 12 passed. Spec 61's 22 include the failed test and the 16 that hadn't run |
| **Which tree each run covers** | The full suite ran on the tree before the BOQ fix. After the fix (one closure in the BOQ tab), specs 61 and 57 ran again, along with the audit runs below. The full suite was not repeated |
| **Final audit (advisor)**: the BOQ fix needed a test that fails every time, and four register rows claimed more than their tests showed | **Spec 61:** "N then B" now holds the BOQ rows back for 800 ms once, so the race happens every time. It also gained three checks: a long press that moves opens no menu (BMP-383-32); a refused copy says "Couldn't copy to the clipboard" (L-4); and a new test, the backslash key folds the side menu (BMP-383-09). **Unit test:** the browser-key test now lists Ctrl+B. **Register:** seven more statuses were trimmed to what their tests show (366-04, 383-15, 383-19, 383-22, 888-C2, 928-H08, 928-H11) |
| After the audit: `cargo test -p frontend` | frontend 100 |
| e2e: spec 61 with the **old** BOQ code put back for the check (`run-p16-audit-oldcode.log`) | 5 passed, 1 failed at "N then B" (`fin-boq-form` not found), 17 not run. The race is reproduced every time; the fixed code was then restored byte for byte |
| e2e: spec 61 on the fixed code (`run-p16-audit-fixed.log`) | 23 of 23 passed |

### Register

161 rows in `PARITY_REGISTER.md` now name their tests and carry "(Phase 16, 2026-12-07)". The script that writes them refuses to finish while any open Phase 16 row is left out, and a check confirmed that each of the 578 cited test names exists. `parity_check.py` reports no errors, and its self-test passes. Line endings (CRLF) and the row count (1,833 lines) are unchanged.

- **Done 111, Fixed 43, Implemented-verified 2** (HOST-105-05 and 105-06: Ctrl+K and J still pass their host tests).
- **Partly done 5**, each saying what is missing:
  - BMP-306-05: the encoder doesn't offer completed projects (D-90).
  - BMP-306-09: the tape has no Delete (D-85, D-90).
  - BMP-752-03: Delivered pays nothing (D-90).
  - BMP-804-25: no test asserts the en-PH wording.
  - BMP-1093-04: merge remapping comes in a later phase.
- **Reworded after review:** BMP-621-04 had been Done by reading the code; a spec 61 check now backs it. BMP-295-01 and BMP-1024-M15 (drop and paste) were Partly done until spec 59's new test.

## Rollback and compatibility

- **No migration**, so the database needs no rollback. Old code ignores native incomes and files: they are ordinary migration-33 rows.
- **Code before Phase 16:** the Phase 15 checkpoint `data/backups/close-phase15-20261207-1603/`. D-84 to D-92 were logged after it was made.
- **Code after Phase 16:** `data/backups/close-phase16-20261207-2248/`, in the same format (verified with `sha256sum -c` and `git apply --check --reverse`). The report's last line was filled in after it was made.
- The main tree's files just before each merge are also in the session scratchpad (`p16/pre-merge/`), which a cleanup may remove.

## Open questions for the owner

- **O-17:** where does a payment with no date go in the ledger? D-87 lists it after the dated ones.
- **O-19:** is the returned amount an outflow? D-86 keeps it out of the ledger, as BMP.
- **O-10:** deleting records with history; D-89's undo brings back what an approver deleted.
- **O-23:** an unencrypted per-project export; D-91 exports only the selected purchases as CSV.
- **O-25:** what a VIP may see of the audit trail and the files.
