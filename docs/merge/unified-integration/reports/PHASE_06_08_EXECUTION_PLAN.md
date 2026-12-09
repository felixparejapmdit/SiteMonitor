# Phases 06–08 execution plan

Date: 2026-12-06 (Asia/Singapore).

Authorization: the owner requested completion of Phase 06, followed by Phases 07 and 08, in this session. This authorizes these phase transitions; production deployment and unrelated unresolved business rules remain outside this work.

## Phase 06 closeout

Reconcile the portal report with its transactional profile approvals, targeted live refresh, session revocation and cache cleanup. Repair the demonstrated unbounded browser-test wait, run database-backed unit tests against `sitemonitor_unit_e2e`, and run the maintenance-page and portal browser checks against `sitemonitor_e2e`. Replace stale parity statuses and placeholder evidence with actual tests and results. Profile changes remain requests for office approval; this work does not introduce direct editing of sensitive fields.

## Phase 07: three-workspace shell

Extend the existing workspace switcher with Financial and an independently granted entry permission. Keep the two operational domains separate from Financial: existing project, schedule and issue tables cannot acquire financial records. The native Financial landing page has no financial totals or transactions before Phase 13. Workforce remains shared and governed by its own grants. Maytungkulin keeps only the personal portal. New workspace access defaults off for all roles, preserving the current policy until permissions are explicitly granted. Widen only account workspace preferences; preserve older packages and existing URLs.

## Phase 08: General Maintenance

Keep existing paper forms, identifiers, routes and workflows. Use additive classification metadata: confirmed internal maintenance and routine-maintenance records are General; ambiguous repairs require explicit review. Residential remains unavailable until its implementation phases. Align server and browser report permissions; enforce zone visibility, named incoming turnover acknowledgement and privileged P1 actions; generate due inspection occurrences idempotently. Preserve the earlier list-query performance fixes.

## Verification and rollback

Use the existing Rust, Axum, Dioxus, SeaORM and PostgreSQL stack and both interface designs. Add focused security, compatibility, category, workflow and navigation checks, then run the full regression suite. Record actual commands and failures; do not infer passes from test existence.

A private pre-change checkpoint is under `data/phase06-08/checkpoint-20261206-115514/` with `tracked.patch`, `untracked.zip` and `HEAD.txt`; it includes the prior uncommitted work. Do not restore by discarding the working tree. New migrations are additive and are tested only on scratch databases. Record per-phase rollback details in the final reports; no live migration, reset, restart, deployment, commit or push is part of this execution.
