# Phase 06 report: Maytungkulin portal

**Date:** 2026-12-06 (Asia/Singapore) · **Branch:** `feature/user-accounts` · **Base commit:** `790c80b` (changes below are uncommitted)
**Status:** Phase 06 implementation and focused verification complete. The owner has authorized finishing Phase 06 and proceeding through Phases 07 and 08. This report covers Phase 06 only; the remaining policy proposals use the conservative defaults in §6–7.

## 1. Summary

A Maytungkulin who signs in sees one page with four tabs, in either design:
- **My Job Orders:**
  - today's and tomorrow's status, area, project and task;
  - a button to ask the office for a printed job order for a date;
  - their requests with status.
- **My Profile:**
  - their name, A number, trade, department, project group and status;
  - a form to ask for changes to five contact details;
  - their requests with status and the office's note.
- **Notices:** only notices addressed to them.
- **Appearance:** their own design and colour mode.

The header has change-password and sign-out.

The office reviews profile changes in **Workforce records → Profile Requests**. Approving writes the new values to the worker record; turning down leaves it. Either way the worker gets a personal notice. Job order requests from the portal join the office's existing approval list, and the worker hears the answer.

## 2. Requirements (`04_MAYTUNGKULIN_PORTAL.md`)

| Requirement | How |
|---|---|
| My Job Orders and My Profile; account, password, appearance; personal notices only | `views/portal.rs`; notices filtered by `recipient_id` on the server |
| No workspace switcher, directory, financial metrics, other workers, payroll, search | The portal replaces the whole app shell for this role; the server refuses every other route (Phase 05) |
| Ownership from the signed-in account's verified worker link, never from the caller | Every portal handler reads `users.worker_id` from the session. Requests with a `worker_id`, `ids` or any unknown field are refused (`deny_unknown_fields`). The job order batch is built on the server: `ids = [own worker]`, the same fingerprint the print view uses (`shared::job_orders::workers_fingerprint`, now shared by both) |
| View and submit own requests; no approval, assignment, status change or edits of others | Guard allowlist; approvals need "Manage workforce" or "Approve job orders" |
| Keep print and approval controls, enforced server-side | Portal job order requests go through the same `job_orders::file()` and the same approve/reject handlers |
| Allowlist of basic editable fields after owner review | **D-14 (proposed):** nothing is edited directly yet. Five details can be *asked for* (mobile number, home address, emergency contact name, number and relationship), and every change waits for the office until the owner approves a direct-edit list |
| Pending request with old/new values, reason, actor, timestamp, reviewer, decision, audit | `profile_change_requests` (§5); access-log entries on asking and on deciding |
| Worker ID, role, designation, assignment, pay, employment status stay admin-managed | Not requestable; `AskProfileChange::problem()` refuses any field off the list, on both sides |
| No self-approval | Refused if the reviewer made the request or is linked to the same worker; a Maytungkulin can't reach the approve route at all |
| Validate versions | The request carries the values the worker saw. Asking is refused (409) if the record changed since; approving is refused (409) if the office changed it meanwhile. One waiting request per worker (unique index) |
| Redact sensitive values from logs | The access log names fields ("Mobile number"), never values. Values are sealed with the personnel key in the database, like the worker records |
| Show pending / rejected / approved | Status pills on both lists ("Waiting for the office", "Approved", "Not approved") |

## 3. What changed

**Shared:** `portal.rs` (new) defines:
- the requestable list;
- `MyWorker`, `MyDay` and `Portal`;
- `ProfileRequest`, `FieldChange` and `AskProfileChange` with its checks;
- `AskMyJobOrder` and `ProfileDecision`.

`job_orders.rs` gains `workers_fingerprint()`.

**Server:**
- `routes/portal.rs` (new) serves:
  - `GET /portal`;
  - `POST /portal/job-orders/requests`;
  - `POST /portal/profile-requests`;
  - `GET /profile-requests`;
  - `POST /profile-requests/{id}/approve|reject`.
- `routes/job_orders.rs`: asking is now `file()`, shared with the portal. Deciding a Maytungkulin's request sends them a personal notice.
- Migration 25 (§5); `tables.rs` keeps the new table per installation.

**Browser:**
- `views/portal.rs` (new) holds the portal and the office's `ProfileReview`.
- `main.rs` shows the portal instead of the router for this role.
- `views/mod.rs` and `views/workforce_ops.rs` add the "Profile Requests" Workforce tab (needs "Manage workforce").
- `views/workforce_print.rs` uses the shared fingerprint.

**Behaviour notes:**
- Portal writes go straight to the server, never the offline queue (C-22): nothing the worker types stays in the browser.
- Asking saves the request, its access-log entry and the office notice in one transaction. Approving and turning down are serialized with the same lock as other worker-record edits (one server process); the worker change, request decision and access-log entry now share one database transaction. A failure rolls all of them back. The worker receives their personal notice after the decision commits.
- The portal refreshes when the office changes the linked worker's record or assignment. Targeted, data-free Workforce signals reach that worker's account; reconnects reload its own portal. Other workers' records never enter the portal cache.
- Profile inputs retain only the fields the worker typed. Untouched fields follow the current server record. A stale send returns 409, reloads the current record and preserves the worker's typing for review.
- Portal job-order requests accept dates from yesterday through fourteen days ahead in Asia/Manila (UTC+8), with at most three requests waiting. After an account is relinked, request lists include only requests made by that account about the worker linked now.
- `POST /job-orders/print` checks the current worker fingerprint and approval on the server immediately before the office prints. The portal itself requests a print; it does not expose printing or approval controls.
- The office's notice "A profile change to review" goes to Office Admin (role-wide, D-13/D-17).

## 4. Tests

| Test | Result |
|---|---|
| `cargo test --workspace`: `shared` unit tests incl. contact-field allowlist, identity injection and Manila date bounds | 41 passed, 0 failed |
| Same run: `backend` unit tests against separate `sitemonitor_unit_e2e`, including real transactional rollback of a failed profile approval | 109 passed, 0 failed; database tests enabled with the isolated database's matching personnel key |
| Same run: `frontend` unit tests | 27 passed, 0 failed |
| e2e `39-roles-portal.spec.ts` (10 tests): least privilege; hard deny; unlinked portal; IDOR and field injection; approve flow and notice isolation; stale approval; job order request and notice; session end on a new link and on deactivation; both portal designs and cache cleanup | 10 passed, 0 failed; §9.4 |
| e2e `44-portal-hardening.spec.ts` (8 tests): label-only audit log; deep links; no-store; stale form; bounded requests; relink ownership; read performance; live assignment refresh | 8 passed, 0 failed; §9.4 |
| e2e `34-maintenance-pages.spec.ts`, after correcting its readiness wait | 6 passed, 0 failed; includes the previously failed first test and all five previously skipped tests |
| Full e2e suite before this completion pass (`data/e2e/run.log`) | 332 passed, 1 failed (spec 34's unbounded network-idle wait), 5 did not run; 338 executions, 58.0 minutes. This is historical evidence, not a fresh full-suite pass. |

## 5. Migration impact

`m20261216_000025_profile_requests` adds the table `profile_change_requests`:

| Column(s) | Purpose |
|---|---|
| `id` | Request id |
| `worker_id` | The worker; no foreign key, as for `users.worker_id` |
| `requested_by`, `requested_by_name`, `requested_at` | Actor and timestamp |
| `data` | Sealed: worker name, changes (old/new) and reason |
| `fields` | Field names only |
| `status`, `reviewed_by`, `reviewer_name`, `decided_at`, `decision_note` | Decision and reviewer |

It also adds:
- a CHECK that a request is decided exactly when it has a decision time;
- one waiting request per worker (unique partial index);
- an index on `(requested_by, requested_at)`.

- Additive; no existing table changes.
- Not in database packages (`Kept`), like accounts and sessions. A restore leaves an installation's requests alone; a request whose worker disappears shows an empty portal and can only be turned down.
- If the personnel key is lost, the requests can't be read, the same as the worker records.

## 6. Decisions for the owner

| ID | Proposal |
|---|---|
| D-14 | Requestable details: the five above. Every change waits for the office; no detail is self-edited until the owner names a direct-edit list. The portal works online only. |
| D-15 | No foreign key on `profile_change_requests.worker_id` (see `PHASE_05_REPORT.md` §5). |

## 7. Scope and remaining decisions

- **Printing from the portal.** The office still prints; the portal asks.
- **Photo and ID card in the portal:** not requested; left out.
- D-14 and D-15 remain recorded proposals. The implemented default requires office approval for every requested contact-detail change; it gives no direct-edit privilege.

## 8. Rollback

- **Code:** run the previous build. The table is unused by older code.
- **Schema:** `DROP TABLE profile_change_requests;` and delete the `seaql_migrations` row for migration 25. This loses only waiting and decided profile requests. Approved values are already in the worker records.
- **Phase 05 too:** follow `PHASE_05_REPORT.md` §9 as well.

## 9. Completion review (2026-12-06)

### 9.1 Implementation reconciled with this report

The prior version described two gaps already closed in the working tree: profile decisions now commit the worker edit, request status and audit together, and assignment changes reach the worker's open portal. Sections 3 and 7 now describe the current implementation. The server also validates the office's print batch immediately before printing; this supersedes the earlier browser-only fingerprint description.

### 9.2 Regression failure corrected

The last full suite stopped spec 34's first test at 180 seconds; its trace records 179,083 ms in the first `waitForLoadState` call. The selected page's readiness was incorrectly tied to global network idle, which never arrived in that run. `e2e/tests/34-maintenance-pages.spec.ts` now waits for the visible main region and disappearance of its loading spinners / `aria-busy` regions, then checks the existing error-message assertion independently of background traffic. It no longer swallows an unbounded network-idle timeout. The sidebar route, heading, tab selection, records and error checks remain in place.

### 9.3 Scope and migration

This completion pass changes the spec 34 readiness check and this report; it requires no new portal code or database migration. Existing Phase 06 implementation and its hardening tests were inspected and verified rather than rewritten. Migration 25 remains additive as described in §5. No commit, push or deployment was made.

### 9.4 Verification

`cargo test --workspace` completed with **109 backend, 27 frontend and 41 shared tests passing**, with no failures. PostgreSQL tests ran against the separate `sitemonitor_unit_e2e` database, using `SITEMONITOR_TEST_DATA_KEY_FILE` pointing to the test personnel key. In particular, `a_decision_saves_the_worker_the_request_and_the_log_together_or_nothing` ran against PostgreSQL and passed; it was not skipped.

Focused browser command: `npx playwright test tests/34-maintenance-pages.spec.ts tests/39-roles-portal.spec.ts tests/44-portal-hardening.spec.ts --project=chromium`.

The focused run uses port 8738, `sitemonitor_e2e`, uploads and personnel key under `data/e2e`, the backend target `target/e2e-backend`, and its separate web build. The Playwright guard validates these settings before its isolated sample reset. The unit database is separate from the browser database. No live database, uploads or key are reset.

**Result:** all **24 focused Chromium tests passed**, with no failures or skipped tests, in 2.3 minutes including the optimized backend rebuild. The formerly failing Office Admin page-and-tab sweep completed in 5.4 seconds. The portal test exercises both Classic and Golden Gate. The local run log is `data/e2e/phase06-completion-focused.log` (runtime artifact, not committed).

Portal measurements on this Windows machine / local PostgreSQL:

| Measurement | Observed | Test budget |
|---|---:|---:|
| `GET /api/portal`, 20 warmed reads | p50 4 ms; p95 8 ms; maximum 10 ms | p95 < 300 ms |
| Portal load to today's card | 973 ms | < 15,000 ms |
| Assignment change to visible update in the open portal | 24 ms | < 5,000 ms |

These are local measurements, not NAS or office-device measurements. The 338-execution full suite was not rerun in this pass; its single failure and five skipped cases were rerun successfully in spec 34, while portal specs 39 and 44 were rerun against the current backend. Further integration phases need their own checks.
