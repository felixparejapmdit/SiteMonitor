# Phase 14 report: Financial projects and BOQ (writing)

**Date:** 2026-12-07 (Asia/Singapore). **Status:** 14A (shared rules, one audited write path, routes) and 14B (pages, e2e spec 57) are merged and verified: the full e2e suite passed (429 of 429) on the final code. **Phase 14 is closed.**

D-77, D-78 and D-79 await owner confirmation, with D-75 and D-76. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 12 completed, please proceed to phase 13-16" authorizes this phase.
No production restart, deployment or production migration was performed.

## Result (14A: rules, write path, routes)

- **Decisions (Proposed, awaiting owner confirmation):**
  - **D-77, deleting:** only a native project with nothing under it, or a native BOQ item that no purchase links to. Imported records are never deleted, because a re-import would bring them back. A delete needs "Approve Financial decisions" and a reason. Any other delete is refused in words. No "clear all" and no undo yet (undo is Phase 16).
  - **D-78, one BOQ rule on every path:**
    - a trimmed name, quantity > 0 and unit price > 0;
    - the category is one of the two, defaulting to "Common Construction Materials", and the unit defaults to "pcs";
    - the server computes the total, so a client never sends one;
    - money and quantity arrive as text through the money engine, so "1,500", "₱1,500" and "100+50" work.
    BMP had two rules: its form refused zero, but its inline edits allowed zero and a blank name (M-6).
  - **D-79, status and lists:**
    - a new project is active, and an edit changes the name, client, scope and start date only;
    - the list filter is Active (active and audited), Closed or All;
    - the page defaults a new project's start date to today in Manila.
- **Shared rules (`shared/src/financial.rs`, `shared/src/money.rs`):**
  - **Validation:** `validate_project` and `validate_boq`, which the server and the page both use. Each refusal names its field.
  - **Quantity input:** `Qty::parse_input` ignores commas and reads expressions. A fifth decimal is rounded, as D-75 rounds at input.
  - **Dashboard figures:** a BOQ item's status is Purchased (a linked purchase is delivered or paid), In progress (linked) or Pending (BMP 1130-1169). Also the stage counts, completion and the first five remaining items in BOQ order (BMP 920-928).
  - **Badge:** "Reconciled", or the warnings and discrepancies counted (BMP-201-10).
  - **Totals reply:** it now carries these figures.
- **One write path (`backend/src/services/financial_write.rs`, BMP-928-H01).** Every write:
  - checks its permission first: "Record Financial work" to create, edit, insert, move and copy; "Approve Financial decisions" to delete. The owner and a Maytungkulin never write (D-76);
  - validates;
  - locks the project row;
  - checks the version: a stale one is a 409, "Somebody changed this first. Reload and try again.";
  - writes, then adds **one** audit row per request, with the before and after sealed and the reason sealed.
  Moves and inserts renumber the project's items 1..n in one transaction. The other items' versions don't change, so one person's move never makes another's open edit stale. A copy goes right after its original, named "… (copy)". An edited imported item keeps its source, and a re-import of the same backup leaves the edit alone.
- **Routes (`backend/src/routes/financial.rs`).** All sit behind the Financial workspace door. Each write tells open pages after it commits.

  | Method and path | Permission | Reply |
  |---|---|---|
  | `GET /api/financial/projects?status=active\|closed\|all` | See | the list |
  | `POST /api/financial/projects` | Record | the project |
  | `GET /api/financial/projects/{id}` | See | the project |
  | `PUT /api/financial/projects/{id}` | Record | the project |
  | `POST /api/financial/projects/{id}/delete` | Approve | 204 |
  | `GET /api/financial/projects/{id}/boq` | See | the items in order |
  | `POST /api/financial/projects/{id}/boq?at=N` | Record | the item |
  | `PUT /api/financial/boq/{id}` | Record | the item |
  | `POST /api/financial/boq/{id}/move` | Record | the items in their new order |
  | `POST /api/financial/boq/{id}/duplicate` | Record | the copy |
  | `POST /api/financial/boq/{id}/delete` | Approve | 204 |
  | `GET /api/financial/boq-names` | See | up to 500 names |

- **Migration:** none. Migration 33 already had every column, CHECK and the audit table.

### Lead review before merging 14A

- **A project delete checked four kinds of children, but six tables reference a project.** A project with only purchase batches or charges (possible from Phase 15) would have failed on the foreign key with a 500 instead of a refusal in words. The check now covers all six tables in one loop.
- **The project page hid the client from viewers, while the list showed it.** O-08 is about sealing at rest, not about who reads: D-76 gives "See Financial records" every read, and the 13A list already shows the client. The separate detail type was removed: the project route returns the same row as the list. A database test checks that the client is sealed at rest.
- **The implementer's open questions, settled:**
  - a fifth decimal in a typed quantity is rounded, as D-75 rounds at input;
  - an insert or move past the end goes to the end;
  - a BOQ name is at most 200 characters and a unit at most 20.

### Found while verifying 14A

- **The three new database tests failed at their first write.** The test accounts had the Financial permissions but not the Financial workspace, and without it the permissions are dropped (D-76). The code was right; the test helper now adds the workspace.
- **One assertion compared a project's items with every item in the database** (the fixture has several projects). It now counts the project's own items.

## Result (14B: pages)

- **The projects list** (`/financial`):
  - a filter, Active (default), Closed or All;
  - "New project" for "Record Financial work" holders, in a form with name (required), client, scope and a start date that defaults to today in Manila;
  - "Continue with …" for the last project opened in this browser;
  - an empty list says which filter is empty ("No closed projects") and offers New project and Import a backup to permitted users.
- **The project page** (`/financial/projects/{id}`) has two tabs, Dashboard and BOQ. Each project remembers its last tab in this browser.
  - **Header:** name, client, status, start date, and "Edit project". An edit sends the version it opened with, so a change made elsewhere in the meantime is refused with "Somebody changed this first. Reload and try again." and a Reload button. An approver deletes an empty native project from the same form, with a reason.
  - **Dashboard:** the purchases per stage, the completion bar ("N of M BOQ items purchased"), the first five items still to buy, the badge, then the 13B totals and checks.
  - **BOQ:** the table with each item's status and a Grand total row; search by name or category, "Remaining only", "Showing N of M"; Add item, and on each row Insert above, Insert below, Duplicate, Move up, Move down, Edit and (approvers, native items only) Delete with a reason. Imported items show "Imported" and no Delete.
  - **The item form:** name with suggestions from the names already used, category, quantity, unit and unit price. Quantity and price take "1,500", "₱1,500" or "100+50"; on blur the form shows the computed total or the words for the field, from the same rule as the server (D-78). Add item and New project send a request key, so a retried save never adds a second record. Duplicate sends none; its button is disabled while the copy is saved.
  - A read-only holder sees the same tables with no write controls.
- **e2e spec 57** (`57-financial-projects-boq.spec.ts`) covers the above against the real server, including a stale edit, the refusals in words, every placement against the server's order, an imported item's refused delete, a viewer's 403s, the dashboard in both designs, the remembered tab and project, a name with markup shown as text, and a live update in a second window.

### Lead review before merging 14B

- **Design:** colours come only from the tokens; the one inline style is the completion bar's width. Shared classes and `PageTabs`, `Modal`, `EmptyState` throughout; no design branch in Rust.
- **The forms keep the version they opened with** (the implementer's own fix): a live refresh while a form is open would otherwise have saved over someone else's change.
- **Kept as built:**
  - a holder of "Approve Financial decisions" without "Record Financial work" gets no row actions, so no BOQ Delete;
  - Reload after a 409 closes the form and refreshes the page rather than reopening the form with the new values.
- **Spec 36:** no change. Its Golden Gate dark pass clicks every `main [role=tab]` on each route, the project page included (checked: `36-design-system.spec.ts:115-121`, `sweep(page, GG_DARK, true)`), and spec 57 opens the BOQ tab in both designs.

### Lead changes after merging 14B

- **The empty list said "No Financial projects yet" for any filter,** including Closed while active projects exist. Its title now follows the filter.
- **Spec 57's first title claimed "from the empty list"**, which the sample data never is; the title now says what the test does, and a new test covers the filter, the empty state with New project, and the name suggestions.
- **A backend test for the filter** (`the_list_filter_counts_audited_as_active`): Active lists active and audited projects, Closed lists completed ones, and an unknown filter is a 400.
- **Spec 56 said nothing on the project page may be a button** (13B's page was read-only). A viewer now has the two tabs and "See the BOQ", which only navigate; the check now allows those and still refuses any field or other button.

## Affected files

| File | Change |
|---|---|
| `shared/src/money.rs` | `Qty::parse_input`; BOQ status, stage counts, completion, the top remaining items and the badge, with tests |
| `shared/src/financial.rs` | Request types, `validate_project`, `validate_boq`, `field_words`, the dashboard figures in the totals reply, `BoqRow`, with tests |
| `backend/src/services/financial_write.rs` | New: the one write path and its database tests |
| `backend/src/services/mod.rs` | The new module |
| `backend/src/routes/financial.rs` | The project and BOQ routes, the list filter, the dashboard figures |
| `e2e/tests/42-role-matrix.spec.ts` | The 11 new routes: refused for every role by default |
| `docs/merge/unified-integration/reports/ROUTE_INVENTORY.md` | Regenerated |
| `docs/merge/unified-integration/reports/DECISION_LOG.md` | D-77, D-78, D-79 |
| `frontend/src/views/financial.rs` | The projects list filter, New project, the project page tabs, Dashboard, BOQ table, item and project forms, delete dialog, with unit tests |
| `e2e/tests/57-financial-projects-boq.spec.ts` | New: the project and BOQ pages end to end |

## Verification

### Tests

| Check | Result |
|---|---|
| `cargo test -p shared -p backend -p frontend` with the test database (`sitemonitor_e2e`) | On the final code: shared 110, backend 216 (the database tests ran against `sitemonitor_e2e`, 33.9 s), frontend 40. No warnings (`cargo check --tests` on all three) |
| `cargo check -p frontend --target wasm32-unknown-unknown`, `cargo check -p backend --tests` | No warnings |
| `scripts/route_inventory.py --check` | Matches the code |
| e2e specs 42, 49, 56 after 14A (`run-p14a-focused.log`) | 32 of 32 passed (3.8 min), with the pages from before 14B |
| e2e specs 36, 56, 57 (`run-p14b-focused-2.log`) | 36 and 57 passed (21); spec 56's read-only check failed on the new tabs (see above), so 7 later spec 56 tests did not run |
| e2e spec 56 after the fix (`run-p14b-focused-3.log`) | 11 of 11 passed |
| `cargo test -p backend financial` with the test database, after the filter test | 32 passed, including `the_list_filter_counts_audited_as_active` |
| Full e2e suite on the final code (`run-p14-close-full.log`, both designs, `sitemonitor_e2e` on port 8738) | 429 of 429 passed in 58.3 min; none flaky, none retried |

### Register

- **58 rows updated** by the session's `register_14.py`, which refuses to write unless every open row naming Phase 14 is covered:
  - the 48 rows of Phase 14 alone are Done or Fixed, except two that stay Partly done for another phase: BMP-189-03 (the purchase filters, Phase 15) and HOST-504-12 (its Phase 09 part);
  - the 10 rows that span Phases 13–16 or 14–16 stay Partly done, with Phase 14's share recorded.
- `scripts/parity_check.py`: no errors; **726 done rows** (680 after Phase 13). `--rollup` refreshed `02_FEATURE_PARITY_MATRIX.md`.
- Line endings kept (CRLF throughout).

## Rollback and compatibility

- **No migration**, so the database needs no rollback. Old code ignores the new routes' rows: they are ordinary migration-33 rows with `origin = 'native'`.
- **Code before Phase 14:** the Phase 13 checkpoint `data/backups/close-phase13-20261207-0934/` (D-77 to D-79 were already logged when it was made). Apply its `code-tracked.patch` and `code-untracked.tar` to its recorded `HEAD`.
- **Code after Phase 14:** `data/backups/close-phase14-20261207-1258/`, in the same format.
- The main tree's files just before each merge are also in the session scratchpad (`p14/pre-merge/`), which a cleanup may remove.

## Open questions for the owner

- **O-10:** may a project with history be deleted, and should there be "clear all"? D-77 says no until you decide.
- **O-19:** closeout, audit and reopen wait for Phase 16 (D-79).
- **Decided in review, for you to confirm:**
  - **Client names (O-08):** everyone who can see Financial records sees a project's client, on the list and the project page alike. The name is sealed at rest. The 14A spec had shown it only to "Record Financial work" holders on the project page; the list already showed it to every viewer, so the two now agree.
  - **Typed quantities (D-75, D-78):** a fifth decimal is rounded (1.23456 becomes 1.2346), as money is rounded to the centavo on input, rather than refused.
- **D-75 to D-79** await confirmation.
