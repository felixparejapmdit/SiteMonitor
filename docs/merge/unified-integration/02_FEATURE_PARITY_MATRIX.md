# Feature traceability register
This is a section-level seed, not a completed parity claim. Claude must expand every feature catalogue row, business rule, field, risk and acceptance test into atomic requirements before implementation. For each row record source location, existing behavior, target route/API/schema, disposition (preserve/port/replace/fix/approved exclusion), test ID, status and evidence. Every source field including unknown keys must have a destination or raw archive. No unexplained gaps; no dead code imported merely for parity. Review host regressions as well as new features.

| ID | Source | Section | Status | Destination | Test evidence |
|---|---|---|---|---|---|
| HOST-15 | SITEMONITOR_FEATURES_AUDIT.md:15 | 1. At a glance | Pending verification | — | — |
| HOST-52 | SITEMONITOR_FEATURES_AUDIT.md:52 | 2. Roles and permissions | Pending verification | — | — |
| HOST-83 | SITEMONITOR_FEATURES_AUDIT.md:83 | 3. Platform and app shell | Pending verification | — | — |
| HOST-85 | SITEMONITOR_FEATURES_AUDIT.md:85 | Accounts and sign-in (`backend/src/auth.rs`, `backend/src/setup.rs`, `backend/src/routes/users.rs`) | Pending verification | — | — |
| HOST-105 | SITEMONITOR_FEATURES_AUDIT.md:105 | Shell and navigation (`frontend/src/main.rs`) | Pending verification | — | — |
| HOST-122 | SITEMONITOR_FEATURES_AUDIT.md:122 | Pages (front-end routes, `main.rs:35-92`) | Pending verification | — | — |
| HOST-136 | SITEMONITOR_FEATURES_AUDIT.md:136 | Live updates, offline and PWA | Pending verification | — | — |
| HOST-149 | SITEMONITOR_FEATURES_AUDIT.md:149 | Notifications and automation (`backend/src/services/scheduler.rs`) | Pending verification | — | — |
| HOST-162 | SITEMONITOR_FEATURES_AUDIT.md:162 | 4. Construction workspace (and the owner portal) | Pending verification | — | — |
| HOST-164 | SITEMONITOR_FEATURES_AUDIT.md:164 | Estate map and zones | Pending verification | — | — |
| HOST-182 | SITEMONITOR_FEATURES_AUDIT.md:182 | Projects, phases and progress | Pending verification | — | — |
| HOST-196 | SITEMONITOR_FEATURES_AUDIT.md:196 | Photos and owner notes | Pending verification | — | — |
| HOST-202 | SITEMONITOR_FEATURES_AUDIT.md:202 | Decisions (field report → office → owner) | Pending verification | — | — |
| HOST-212 | SITEMONITOR_FEATURES_AUDIT.md:212 | Schedule and Quiet Days | Pending verification | — | — |
| HOST-221 | SITEMONITOR_FEATURES_AUDIT.md:221 | Equipment and crew | Pending verification | — | — |
| HOST-230 | SITEMONITOR_FEATURES_AUDIT.md:230 | Owner portal and handover | Pending verification | — | — |
| HOST-238 | SITEMONITOR_FEATURES_AUDIT.md:238 | 5. Maintenance workspace | Pending verification | — | — |
| HOST-268 | SITEMONITOR_FEATURES_AUDIT.md:268 | 6. Workforce (Service 5, merged in) | Pending verification | — | — |
| HOST-272 | SITEMONITOR_FEATURES_AUDIT.md:272 | Personnel (`/personnel`; ManageWorkforce or ManageCrew) | Pending verification | — | — |
| HOST-279 | SITEMONITOR_FEATURES_AUDIT.md:279 | Workforce records (`/workforce`) | Pending verification | — | — |
| HOST-292 | SITEMONITOR_FEATURES_AUDIT.md:292 | Operations (`/operations`) | Pending verification | — | — |
| HOST-306 | SITEMONITOR_FEATURES_AUDIT.md:306 | Job orders and print approval **[working tree]** | Pending verification | — | — |
| HOST-317 | SITEMONITOR_FEATURES_AUDIT.md:317 | Clinic (`/clinic`; ManageClinic; module off by default) | Pending verification | — | — |
| HOST-321 | SITEMONITOR_FEATURES_AUDIT.md:321 | Importing and merging Service 5 data (BackupWorkforce; Settings → Backup DB / Restore DB / Daily Snapshot) | Pending verification | — | — |
| HOST-326 | SITEMONITOR_FEATURES_AUDIT.md:326 | Offline, live and sample data | Pending verification | — | — |
| HOST-333 | SITEMONITOR_FEATURES_AUDIT.md:333 | 7. Data protection, backup and restore | Pending verification | — | — |
| HOST-350 | SITEMONITOR_FEATURES_AUDIT.md:350 | 8. Deployment, operations and tests | Pending verification | — | — |
| HOST-378 | SITEMONITOR_FEATURES_AUDIT.md:378 | 9. Gaps and risks | Pending verification | — | — |
| HOST-382 | SITEMONITOR_FEATURES_AUDIT.md:382 | Fix before a merge (a merge makes them worse) | Pending verification | — | — |
| HOST-401 | SITEMONITOR_FEATURES_AUDIT.md:401 | Security hardening | Pending verification | — | — |
| HOST-416 | SITEMONITOR_FEATURES_AUDIT.md:416 | Workforce (Service 5) | Pending verification | — | — |
| HOST-434 | SITEMONITOR_FEATURES_AUDIT.md:434 | Construction | Pending verification | — | — |
| HOST-444 | SITEMONITOR_FEATURES_AUDIT.md:444 | Maintenance | Pending verification | — | — |
| HOST-463 | SITEMONITOR_FEATURES_AUDIT.md:463 | 10. Docs that have drifted | Pending verification | — | — |
| HOST-480 | SITEMONITOR_FEATURES_AUDIT.md:480 | 11. Merging another app into SiteMonitor | Pending verification | — | — |
| HOST-482 | SITEMONITOR_FEATURES_AUDIT.md:482 | Patterns that already worked here | Pending verification | — | — |
| HOST-497 | SITEMONITOR_FEATURES_AUDIT.md:497 | Decide first | Pending verification | — | — |
| HOST-504 | SITEMONITOR_FEATURES_AUDIT.md:504 | Checklist for every merged feature | Pending verification | — | — |
| HOST-547 | SITEMONITOR_FEATURES_AUDIT.md:547 | Appendix A. Database tables (21 migrations) | Pending verification | — | — |
| HOST-567 | SITEMONITOR_FEATURES_AUDIT.md:567 | Appendix B. API routes by area (all under `/api`, behind sign-in unless noted) | Pending verification | — | — |
| RES-4 | S5.md:4 | 1. Executive brief | Pending verification | — | — |
| RES-7 | S5.md:7 | 2. Verified backup baseline | Pending verification | — | — |
| RES-18 | S5.md:18 | 3. Dashboard information architecture | Pending verification | — | — |
| RES-40 | S5.md:40 | 4. Current zone inventory and snapshot counts | Pending verification | — | — |
| RES-59 | S5.md:59 | Room directory (restricted internal use) | Pending verification | — | — |
| RES-87 | S5.md:87 | Historical zone reconciliation | Pending verification | — | — |
| RES-106 | S5.md:106 | 5. Zone workspace | Pending verification | — | — |
| RES-109 | S5.md:109 | 6. Alert and monitoring engine | Pending verification | — | — |
| RES-129 | S5.md:129 | Monitoring register (new feature) | Pending verification | — | — |
| RES-132 | S5.md:132 | 7. Work, permission and equipment operations | Pending verification | — | — |
| RES-141 | S5.md:141 | 8. Personnel, privacy and reporting | Pending verification | — | — |
| RES-146 | S5.md:146 | 9. Exhaustive source field mapping | Pending verification | — | — |
| RES-171 | S5.md:171 | 10. Technical architecture (proposed) | Pending verification | — | — |
| RES-176 | S5.md:176 | 11. Migration procedure | Pending verification | — | — |
| RES-179 | S5.md:179 | 12. Acceptance tests and delivery milestones | Pending verification | — | — |
| RES-190 | S5.md:190 | 13. Implementation instructions for coding agents | Pending verification | — | — |
| BMP-21 | BMP_FEATURES_AUDIT.md:21 | 0. Summary for the merge | Pending verification | — | — |
| BMP-23 | BMP_FEATURES_AUDIT.md:23 | What BMP is | Pending verification | — | — |
| BMP-32 | BMP_FEATURES_AUDIT.md:32 | What is worth carrying over | Pending verification | — | — |
| BMP-44 | BMP_FEATURES_AUDIT.md:44 | What should not be carried over as-is | Pending verification | — | — |
| BMP-56 | BMP_FEATURES_AUDIT.md:56 | The 10 biggest risks | Pending verification | — | — |
| BMP-71 | BMP_FEATURES_AUDIT.md:71 | Recommended approach | Pending verification | — | — |
| BMP-84 | BMP_FEATURES_AUDIT.md:84 | 1. Codebase inventory | Pending verification | — | — |
| BMP-86 | BMP_FEATURES_AUDIT.md:86 | 1.1 Files | Pending verification | — | — |
| BMP-116 | BMP_FEATURES_AUDIT.md:116 | 1.2 Runtime layers and load order (`index.html`) | Pending verification | — | — |
| BMP-128 | BMP_FEATURES_AUDIT.md:128 | 1.3 Repository state at audit time | Pending verification | — | — |
| BMP-160 | BMP_FEATURES_AUDIT.md:160 | 2. Architecture | Pending verification | — | — |
| BMP-185 | BMP_FEATURES_AUDIT.md:185 | 3. Feature catalogue | Pending verification | — | — |
| BMP-189 | BMP_FEATURES_AUDIT.md:189 | 3.1 Projects | Pending verification | — | — |
| BMP-201 | BMP_FEATURES_AUDIT.md:201 | 3.2 Dashboard (`renderDashboard` `:786`) | Pending verification | — | — |
| BMP-222 | BMP_FEATURES_AUDIT.md:222 | 3.3 Closeout and audit lifecycle | Pending verification | — | — |
| BMP-232 | BMP_FEATURES_AUDIT.md:232 | 3.4 BOQ / BOM (bill of quantities / materials) | Pending verification | — | — |
| BMP-249 | BMP_FEATURES_AUDIT.md:249 | 3.5 Ledger (`renderLedger` `:1506`) | Pending verification | — | — |
| BMP-258 | BMP_FEATURES_AUDIT.md:258 | 3.6 Procurement pipeline (`renderProcurement` `:1802`) | Pending verification | — | — |
| BMP-265 | BMP_FEATURES_AUDIT.md:265 | 3.7 Purchases | Pending verification | — | — |
| BMP-289 | BMP_FEATURES_AUDIT.md:289 | 3.8 Incomes | Pending verification | — | — |
| BMP-295 | BMP_FEATURES_AUDIT.md:295 | 3.9 Receipt images and gallery | Pending verification | — | — |
| BMP-306 | BMP_FEATURES_AUDIT.md:306 | 3.10 Encode Receipts mode (Ctrl+E, `#encoding-modal`) | Pending verification | — | — |
| BMP-325 | BMP_FEATURES_AUDIT.md:325 | 3.11 Costing summary and printing | Pending verification | — | — |
| BMP-334 | BMP_FEATURES_AUDIT.md:334 | 3.12 Audit trail | Pending verification | — | — |
| BMP-342 | BMP_FEATURES_AUDIT.md:342 | 3.13 Undo and redo | Pending verification | — | — |
| BMP-348 | BMP_FEATURES_AUDIT.md:348 | 3.14 Backup, restore and migration | Pending verification | — | — |
| BMP-362 | BMP_FEATURES_AUDIT.md:362 | 3.15 Data management (`#data-modal`) | Pending verification | — | — |
| BMP-366 | BMP_FEATURES_AUDIT.md:366 | 3.16 Search and command palette | Pending verification | — | — |
| BMP-383 | BMP_FEATURES_AUDIT.md:383 | 3.17 Keyboard and pointer controls | Pending verification | — | — |
| BMP-430 | BMP_FEATURES_AUDIT.md:430 | 3.18 Right-click menus | Pending verification | — | — |
| BMP-443 | BMP_FEATURES_AUDIT.md:443 | 3.19 Appearance and preferences | Pending verification | — | — |
| BMP-452 | BMP_FEATURES_AUDIT.md:452 | 3.20 Onboarding and hints | Pending verification | — | — |
| BMP-460 | BMP_FEATURES_AUDIT.md:460 | 3.21 Accounts and write authority (Rust, optional) | Pending verification | — | — |
| BMP-473 | BMP_FEATURES_AUDIT.md:473 | 3.22 Offline and PWA | Pending verification | — | — |
| BMP-483 | BMP_FEATURES_AUDIT.md:483 | 3.23 Distribution targets | Pending verification | — | — |
| BMP-495 | BMP_FEATURES_AUDIT.md:495 | 4. Data model | Pending verification | — | — |
| BMP-497 | BMP_FEATURES_AUDIT.md:497 | 4.1 Storage | Pending verification | — | — |
| BMP-505 | BMP_FEATURES_AUDIT.md:505 | 4.2 Records | Pending verification | — | — |
| BMP-581 | BMP_FEATURES_AUDIT.md:581 | 4.3 ID format | Pending verification | — | — |
| BMP-585 | BMP_FEATURES_AUDIT.md:585 | 4.4 Values that are derived and never stored | Pending verification | — | — |
| BMP-589 | BMP_FEATURES_AUDIT.md:589 | 4.5 localStorage keys | Pending verification | — | — |
| BMP-609 | BMP_FEATURES_AUDIT.md:609 | 4.6 File formats | Pending verification | — | — |
| BMP-621 | BMP_FEATURES_AUDIT.md:621 | 4.7 State that exists only in memory (lost on reload) | Pending verification | — | — |
| BMP-627 | BMP_FEATURES_AUDIT.md:627 | 5. Business rules and formulas | Pending verification | — | — |
| BMP-631 | BMP_FEATURES_AUDIT.md:631 | 5.1 Money (`app.js:9-78`) | Pending verification | — | — |
| BMP-643 | BMP_FEATURES_AUDIT.md:643 | 5.2 Effective price (`:2815`) | Pending verification | — | — |
| BMP-649 | BMP_FEATURES_AUDIT.md:649 | 5.3 Payment breakdown and paid total (`:2822-2847`) | Pending verification | — | — |
| BMP-661 | BMP_FEATURES_AUDIT.md:661 | 5.4 Dashboard, ledger and procurement figures | Pending verification | — | — |
| BMP-675 | BMP_FEATURES_AUDIT.md:675 | 5.5 Running balance (`:1646-1694`) | Pending verification | — | — |
| BMP-684 | BMP_FEATURES_AUDIT.md:684 | 5.6 Stage pipeline | Pending verification | — | — |
| BMP-706 | BMP_FEATURES_AUDIT.md:706 | 5.7 Duplicate detection | Pending verification | — | — |
| BMP-716 | BMP_FEATURES_AUDIT.md:716 | 5.8 Validation | Pending verification | — | — |
| BMP-729 | BMP_FEATURES_AUDIT.md:729 | 5.9 Reconciliation ("sanity") engine (`app.js:82-201`; Rust `sanity.rs:74-193`) | Pending verification | — | — |
| BMP-741 | BMP_FEATURES_AUDIT.md:741 | 5.10 Math-expression inputs | Pending verification | — | — |
| BMP-752 | BMP_FEATURES_AUDIT.md:752 | 5.11 Encoding-mode save (`:3709`) | Pending verification | — | — |
| BMP-760 | BMP_FEATURES_AUDIT.md:760 | 5.12 Restore rules | Pending verification | — | — |
| BMP-781 | BMP_FEATURES_AUDIT.md:781 | 5.13 Legacy migration (`:4060`) | Pending verification | — | — |
| BMP-790 | BMP_FEATURES_AUDIT.md:790 | 5.14 Other rules | Pending verification | — | — |
| BMP-804 | BMP_FEATURES_AUDIT.md:804 | 6. Integration surface: what collides with a host app | Pending verification | — | — |
| BMP-884 | BMP_FEATURES_AUDIT.md:884 | 7. Defects and risks | Pending verification | — | — |
| BMP-888 | BMP_FEATURES_AUDIT.md:888 | 7.1 Critical: data loss, wrong money, security | Pending verification | — | — |
| BMP-928 | BMP_FEATURES_AUDIT.md:928 | 7.2 High | Pending verification | — | — |
| BMP-1024 | BMP_FEATURES_AUDIT.md:1024 | 7.3 Medium | Pending verification | — | — |
| BMP-1054 | BMP_FEATURES_AUDIT.md:1054 | 7.4 Low and cleanup | Pending verification | — | — |
| BMP-1073 | BMP_FEATURES_AUDIT.md:1073 | 8. JS vs Rust differences | Pending verification | — | — |
| BMP-1093 | BMP_FEATURES_AUDIT.md:1093 | 9. Tests and tooling | Pending verification | — | — |
| BMP-1130 | BMP_FEATURES_AUDIT.md:1130 | 10. Documentation vs code | Pending verification | — | — |
| BMP-1145 | BMP_FEATURES_AUDIT.md:1145 | 11. Merge checklist | Pending verification | — | — |
| BMP-1147 | BMP_FEATURES_AUDIT.md:1147 | 11.1 Decide first | Pending verification | — | — |
| BMP-1156 | BMP_FEATURES_AUDIT.md:1156 | 11.2 Before moving any real data | Pending verification | — | — |
| BMP-1164 | BMP_FEATURES_AUDIT.md:1164 | 11.3 Port | Pending verification | — | — |
| BMP-1193 | BMP_FEATURES_AUDIT.md:1193 | 11.4 Verify after the merge | Pending verification | — | — |
| BMP-1201 | BMP_FEATURES_AUDIT.md:1201 | 12. Limits of this audit | Pending verification | — | — |
| AUTH-10 | USER_ACCOUNT_AUDIT.md:10 | Summary | Pending verification | — | — |
| AUTH-16 | USER_ACCOUNT_AUDIT.md:16 | 1. Architecture | Pending verification | — | — |
| AUTH-80 | USER_ACCOUNT_AUDIT.md:80 | 2. Authentication | Pending verification | — | — |
| AUTH-100 | USER_ACCOUNT_AUDIT.md:100 | 3. Authorization | Pending verification | — | — |
| AUTH-116 | USER_ACCOUNT_AUDIT.md:116 | 4. Database initialization and accounts | Pending verification | — | — |
| AUTH-149 | USER_ACCOUNT_AUDIT.md:149 | 5. Git and data handling | Pending verification | — | — |
| AUTH-160 | USER_ACCOUNT_AUDIT.md:160 | 6. Findings | Pending verification | — | — |
| AUTH-175 | USER_ACCOUNT_AUDIT.md:175 | 7. Readiness for the planned features | Pending verification | — | — |
| AUTH-189 | USER_ACCOUNT_AUDIT.md:189 | 8. Not covered | Pending verification | — | — |
