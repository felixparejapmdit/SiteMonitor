# Acceptance and release checklist

Use realistic fixtures of at least 30 concurrent projects across categories, including parallel work, remediation and blocked work. Use isolated test data; no production personal data. Record baseline and after metrics on same environment.

| Area | Required evidence |
|---|---|
| Existing app | Existing Construction, Maintenance, Job Orders, shared services, infractions, auth and settings regression passes |
| Classic | Reference-inspired compact rows, expandable details, responsive layout, no broken legacy navigation |
| Golden Gate | Equivalent functionality, existing color/window preferences preserved, account isolation |
| Progress | 56% example, invalid weights/quantity, duplicate retry, rework, scope revision, acceptance gate |
| Schedule | Cycle rejection, parallel tasks, calendars, curing, unknown delivery, stale forecast |
| Daily entry | Single and bulk updates, no-work, missing report, draft recovery, concurrent edits |
| Reporting | Deadline, late review, exemption, immutable publication, corrected version, restricted fields excluded |
| Procurement | 100/80/60 stock conflict, concurrent reservation, partial delivery, rejection, overdue procurement |
| Security | Unauthorized direct API calls, project isolation, exports, attachment access, 15-minute boundary and all bypass paths |
| PWA | Install/update, offline drafts, reconnect idempotency, logout/cache isolation |
| Accessibility | Keyboard, focus, screen reader, contrast, reduced motion, mobile layout |
| Performance | Portfolio query count, load/interaction timings, 30+ projects, no N+1; compare baseline and report actual measurements |
| Recovery | Backup restore, migration rehearsal, rollback/forward recovery and documented runbook |

Run existing unit/integration/build/lint/typecheck commands and headed Playwright if available (or approved equivalent). Capture actual screenshots and test logs. Test native/WASM parity and packaged desktop only if those platforms are in approved scope. Pilot with office users, measure routine encoding time and reporting workflow. Release requires unresolved critical defects closed, documented deferred scope, administrator/office guide, migration and recovery instructions, and explicit production authorization.
