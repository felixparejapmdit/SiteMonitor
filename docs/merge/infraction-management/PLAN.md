# SiteMonitor — Infraction & Disciplinary Management (IDM)
Version 1.0 | Approved scope: no AI | Extension to unified integration

## 1. Scope and prerequisites
Complete Phase 20 validation and establish a recoverable checkpoint. Do not restart Phases 00–20. Verify the actual repository and existing Phase 20 results once. Defer Phase 21 production cutover until IDM acceptance; retain its pilot and reconciliation requirements. Implement IDM under Workforce, not as a fourth workspace. Preserve Construction, General and Residential Maintenance, Financial BMP, Workforce, authentication, existing job orders and both design systems. Use existing Rust/Axum, Dioxus, SeaORM, PostgreSQL and PWA infrastructure. No AI, OCR, inference, external transcription APIs, GPU or related dependencies in this extension. Manual transcription only.

## 2. Functional requirements and acceptance
| ID | Requirement | Acceptance evidence |
|---|---|---|
| IDM-01 | Case CRUD: unique reference, incident/report dates, location, category, severity, reporter, description, remarks, status | Authorized user can create, search, filter, edit and archive a case; history preserved |
| IDM-02 | Configurable infraction categories and disciplinary action types | Authorized admin can maintain catalogs; inactive entries remain visible in history |
| IDM-03 | Multiple personnel tags using existing personnel IDs | One incident supports multiple people without duplicate cases; unique case/person association, respondent/witness/reporter/other role |
| IDM-04 | Independent findings and statements per person | Pending, confirmed, cleared or dismissed findings do not affect other people; witnesses are not presumed responsible |
| IDM-05 | Disciplinary actions per individual | Proposed action, reason, authorized approval, effective dates, implementation and completion tracked; no automatic punishment |
| IDM-06 | Repeat-infraction monitoring | Counts distinct confirmed cases per respondent only; exclude pending, dismissed, cleared, witnesses and overturned findings; configurable thresholds and 30/90/180/365-day windows; drilldown reconciles with counts |
| IDM-07 | Individual history and notifications | Authorized personnel profile shows paginated history and threshold alerts; no duplicate alerts or confidential notification payloads |
| IDM-08 | Original PDF/image upload and preview | Protected original stored separately; page navigation, zoom and on-demand loading; upload validation and authorization |
| IDM-09 | Manual transcription | Side-by-side original and editable text; type/paste, save draft, verify, revision history, explicit unreadable markers; original never overwritten |
| IDM-10 | Printing and reports | Authorized individual history, case summary and verified statement printable/exportable to PDF; drafts clearly labeled; print layout tested |
| IDM-11 | Case lifecycle and audit | Reported → investigation/statement collection → findings → action approval → implementation → closure; allow documented dismissal/reopening; server enforces transitions and records actor/time/reason |
| IDM-12 | Role and data isolation | Admin authorized management; Office Staff explicit configurable grants; VIP denied by default; Maytungkulin denied and retains own job orders/profile only; direct API, URL, search, export and attachment negative tests |
| IDM-13 | UI/UX | Both Classic and Golden Gate, responsive desktop/tablet/mobile, keyboard accessibility, loading/empty/error states, no unnecessary remount or reload |
| IDM-14 | Integration and recovery | Additive migration, backup/restore roundtrip including attachments and audit, existing features unchanged, regression suite passes |

## 3. Workflow and data model
Reuse existing personnel, locations, access matrix, audit and protected attachment services where compatible. Proposed entities (names subject to repository verification): infraction_categories, infraction_cases, infraction_case_personnel, infraction_findings, disciplinary_action_types, disciplinary_actions, infraction_attachments, infraction_statements, statement_transcriptions, transcription_revisions. Reuse existing audit storage if it supports restricted visibility. Foreign keys, unique case reference, unique case/person pair, status checks, indexes on case date/status/category and person/finding/date, transactional transitions and optimistic version checks. Do not cascade-delete evidence or history. Archive rather than silently erase. Store original file checksum and metadata; protect against path traversal, malicious uploads and oversized files. Preserve original bytes; preview safely. Retention and authorized deletion follow approved organizational policy; do not invent retention periods.

Separate case status from individual findings and action status. Approval must be an explicit server-side permission, not inferred from edit access. Require reasons for changes to confirmed findings or approved actions. Record corrections and appeals/reopening without erasing earlier decisions. Do not derive punishment automatically from repeat counts. Use local calendar boundaries consistent with existing timezone settings. Configure thresholds with authorized policy; do not invent binding disciplinary rules.

## 4. Permissions and confidentiality
Use existing role/access architecture; verify actual enum names. Explicit grants for view cases, create/edit, review findings, approve actions, manage catalogs, upload/view evidence, edit/verify transcription, print/export, view repeat history. Enforce role ceilings and record scopes server-side; deny by default. VIP no IDM by default; Maytungkulin cannot gain IDM via ordinary grants. Preserve existing approved financial and self-service policies. Restrict personnel profile projections, search, WebSocket messages, exports and attachments. No confidential IDM content in shared offline caches, logs, public URLs or external services. Online-only sensitive mutations with clear connection feedback; preserve existing PWA behavior elsewhere. Validate MIME/content, size, access and safe rendering; use existing secure storage and backup practices. Audit access and changes without leaking statement text into general logs.

## 5. Performance and interface
Load IDM only on authorized navigation. Paginate lists, use indexed aggregate queries, avoid N+1, debounce personnel search, lazy-load PDF pages and thumbnails, avoid base64 in list responses. Preserve page state and use targeted invalidation. Large exports must not block ordinary interactions. Reuse design tokens, existing components and print infrastructure. Measure representative NAS/LAN performance: navigation feedback <=100 ms, cached page <=200 ms, typical API read p95 <=300 ms, dashboard p95 <=2 s, theme response <=100 ms; zero unnecessary full reloads. Report environment, sample size, actual values and unmet targets; do not claim unmeasured success.

## 6. Continuous execution checkpoints
22: targeted audit, shared contracts, additive schema, permissions, backend cases/findings/actions/repeat counts and targeted tests.
23: frontend, personnel history, attachments, manual transcription, print/reports, both themes and responsive layouts.
24: integration, security, performance, backup/restore, required full regression, documentation and acceptance. Then resume Phase 21 pilot/cutover only with owner authorization.
No routine approval pauses. Stop for destructive changes, unresolved critical security/integrity issues, conflicting policies, major scope changes or production actions. No automatic commit/push/deploy. Preserve dirty worktree and existing data. Use scratch database and synthetic fixtures.

## 7. Release gate
Every IDM requirement above has evidence; unauthorized requests denied; multiple-person findings independent; repeat counts correct including reversals and boundaries; original documents and revisions survive restore; no AI dependencies added; both themes and responsive layouts pass; existing Construction, Maintenance, BMP, Workforce, role and PWA regressions pass. Run required production build and existing backend/shared/frontend/E2E suites as applicable. Report failures and blockers honestly. Rollback via verified pre-change snapshot and compatible code, not destructive production down migrations; test on scratch environment. Update FEATURES.md and concise progress record. Actual source and runtime have not been inspected by the document author; Claude must verify implementation details and report deviations.
