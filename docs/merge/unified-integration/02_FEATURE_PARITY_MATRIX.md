# Feature traceability register
This is a section-level seed, not a completed parity claim. Claude must expand every feature catalogue row, business rule, field, risk and acceptance test into atomic requirements before implementation. For each row record source location, existing behavior, target route/API/schema, disposition (preserve/port/replace/fix/approved exclusion), test ID, status and evidence. Every source field including unknown keys must have a destination or raw archive. No unexplained gaps; no dead code imported merely for parity. Review host regressions as well as new features.

| ID | Source | Section | Status | Destination | Test evidence |
|---|---|---|---|---|---|
| HOST-15 | SITEMONITOR_FEATURES_AUDIT.md:15 | 1. At a glance | 14 atomic: 10 Implemented-verified, 2 Preserved, 1 Pending, 1 Done | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:05; e2e:06; e2e:24; e2e:31; e2e:32; e2e:34; e2e:36; e2e:37; e2e:49; py:deploy; py:route-inventory; unit:backend; unit:frontend; unit:shared |
| HOST-52 | SITEMONITOR_FEATURES_AUDIT.md:52 | 2. Roles and permissions | 19 atomic: 19 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:02; e2e:03; e2e:05; e2e:06; e2e:10; e2e:16; e2e:24; e2e:25; e2e:31; e2e:35; e2e:37; unit:shared |
| HOST-83 | SITEMONITOR_FEATURES_AUDIT.md:83 | 3. Platform and app shell | Heading only (0 rows) | reports/PARITY_REGISTER.md §HOST | — |
| HOST-85 | SITEMONITOR_FEATURES_AUDIT.md:85 | Accounts and sign-in (`backend/src/auth.rs`, `backend/src/setup.rs`, `backend/src/routes/users.rs`) | 16 atomic: 11 Implemented-verified, 2 Fixed, 1 Done, 1 Pending, 1 Partly done | reports/PARITY_REGISTER.md §HOST | e2e:06; e2e:07; e2e:35; e2e:39; e2e:41; unit:backend; unit:shared |
| HOST-105 | SITEMONITOR_FEATURES_AUDIT.md:105 | Shell and navigation (`frontend/src/main.rs`) | 11 atomic: 8 Implemented-verified, 3 Done | reports/PARITY_REGISTER.md §HOST | e2e:04; e2e:08; e2e:09; e2e:11; e2e:13; e2e:24; e2e:33; e2e:36; e2e:37; e2e:61; e2e:63; unit:frontend |
| HOST-122 | SITEMONITOR_FEATURES_AUDIT.md:122 | Pages (front-end routes, `main.rs:35-92`) | 10 atomic: 9 Implemented-verified, 1 Done | reports/PARITY_REGISTER.md §HOST | e2e:03; e2e:05; e2e:06; e2e:08; e2e:15; e2e:16; e2e:24; e2e:31; e2e:34; e2e:36; e2e:49 |
| HOST-136 | SITEMONITOR_FEATURES_AUDIT.md:136 | Live updates, offline and PWA | 9 atomic: 4 Done, 3 Implemented-verified, 1 Fixed, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:04; e2e:09; e2e:14; e2e:35; e2e:42; e2e:63; e2e:64; unit:backend; unit:frontend |
| HOST-149 | SITEMONITOR_FEATURES_AUDIT.md:149 | Notifications and automation (`backend/src/services/scheduler.rs`) | 8 atomic: 4 Implemented-verified, 2 Pending, 1 Done, 1 Preserved | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:28; e2e:30; e2e:69 |
| HOST-162 | SITEMONITOR_FEATURES_AUDIT.md:162 | 4. Construction workspace (and the owner portal) | Heading only (0 rows) | reports/PARITY_REGISTER.md §HOST | — |
| HOST-164 | SITEMONITOR_FEATURES_AUDIT.md:164 | Estate map and zones | 7 atomic: 5 Implemented-verified, 1 Done, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:02; e2e:03; e2e:10; e2e:22; e2e:69 |
| HOST-182 | SITEMONITOR_FEATURES_AUDIT.md:182 | Projects, phases and progress | 8 atomic: 4 Done, 3 Implemented-verified, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:03; e2e:09; e2e:24; e2e:42; e2e:62; e2e:69; unit:backend |
| HOST-196 | SITEMONITOR_FEATURES_AUDIT.md:196 | Photos and owner notes | 3 atomic: 2 Implemented-verified, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:02; e2e:03; e2e:04 |
| HOST-202 | SITEMONITOR_FEATURES_AUDIT.md:202 | Decisions (field report → office → owner) | 4 atomic: 4 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:02; e2e:03; e2e:04 |
| HOST-212 | SITEMONITOR_FEATURES_AUDIT.md:212 | Schedule and Quiet Days | 5 atomic: 5 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:02; e2e:03 |
| HOST-221 | SITEMONITOR_FEATURES_AUDIT.md:221 | Equipment and crew | 6 atomic: 5 Implemented-verified, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:03; e2e:05; e2e:09 |
| HOST-230 | SITEMONITOR_FEATURES_AUDIT.md:230 | Owner portal and handover | 4 atomic: 3 Implemented-verified, 1 Done | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:02; e2e:03; e2e:69 |
| HOST-238 | SITEMONITOR_FEATURES_AUDIT.md:238 | 5. Maintenance workspace | 33 atomic: 28 Implemented-verified, 2 Done, 2 Pending, 1 Preserved | reports/PARITY_REGISTER.md §HOST | e2e:25; e2e:26; e2e:27; e2e:28; e2e:29; e2e:30; e2e:31; e2e:33; e2e:34; e2e:51; e2e:53; e2e:69; unit:shared |
| HOST-268 | SITEMONITOR_FEATURES_AUDIT.md:268 | 6. Workforce (Service 5, merged in) | 1 atomic: 1 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:20 |
| HOST-272 | SITEMONITOR_FEATURES_AUDIT.md:272 | Personnel (`/personnel`; ManageWorkforce or ManageCrew) | 5 atomic: 5 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:12; e2e:17; e2e:18; e2e:21 |
| HOST-279 | SITEMONITOR_FEATURES_AUDIT.md:279 | Workforce records (`/workforce`) | 9 atomic: 9 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:10; e2e:12; e2e:15; e2e:17; e2e:19; e2e:20; e2e:21 |
| HOST-292 | SITEMONITOR_FEATURES_AUDIT.md:292 | Operations (`/operations`) | 10 atomic: 9 Implemented-verified, 1 Done | reports/PARITY_REGISTER.md §HOST | e2e:09; e2e:10; e2e:12; e2e:15; e2e:18; e2e:19; e2e:20; e2e:37; e2e:69 |
| HOST-306 | SITEMONITOR_FEATURES_AUDIT.md:306 | Job orders and print approval **[working tree]** | 6 atomic: 5 Implemented-verified, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:37 |
| HOST-317 | SITEMONITOR_FEATURES_AUDIT.md:317 | Clinic (`/clinic`; ManageClinic; module off by default) | 2 atomic: 2 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:09; e2e:10; e2e:16 |
| HOST-321 | SITEMONITOR_FEATURES_AUDIT.md:321 | Importing and merging Service 5 data (BackupWorkforce; Settings → Backup DB / Restore DB / Daily Snapshot) | 3 atomic: 3 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:08; e2e:18 |
| HOST-326 | SITEMONITOR_FEATURES_AUDIT.md:326 | Offline, live and sample data | 3 atomic: 3 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:09; e2e:10; e2e:13 |
| HOST-333 | SITEMONITOR_FEATURES_AUDIT.md:333 | 7. Data protection, backup and restore | 10 atomic: 4 Implemented-verified, 4 Done, 1 Fixed, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:07; e2e:08; e2e:14; e2e:32; e2e:35; e2e:64; py:git-hygiene; unit:backend |
| HOST-350 | SITEMONITOR_FEATURES_AUDIT.md:350 | 8. Deployment, operations and tests | 11 atomic: 3 Implemented-verified, 3 Pending, 2 Preserved, 2 Partly done, 1 Done | reports/PARITY_REGISTER.md §HOST | e2e:00; e2e:01; e2e:35; e2e:37; e2e:64; py:deploy; unit:backend; unit:frontend; unit:shared |
| HOST-378 | SITEMONITOR_FEATURES_AUDIT.md:378 | 9. Gaps and risks | Heading only (0 rows) | reports/PARITY_REGISTER.md §HOST | — |
| HOST-382 | SITEMONITOR_FEATURES_AUDIT.md:382 | Fix before a merge (a merge makes them worse) | 10 atomic: 9 Fixed, 1 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:00; e2e:04; e2e:07; e2e:34; e2e:37; e2e:38; e2e:42; unit:backend; unit:frontend; unit:shared |
| HOST-401 | SITEMONITOR_FEATURES_AUDIT.md:401 | Security hardening | 13 atomic: 12 Fixed, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:14; e2e:38; e2e:41; e2e:42; unit:backend; unit:shared |
| HOST-416 | SITEMONITOR_FEATURES_AUDIT.md:416 | Workforce (Service 5) | 12 atomic: 7 Pending, 2 Fixed, 2 Partly done, 1 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:19; e2e:63; unit:backend; unit:frontend |
| HOST-434 | SITEMONITOR_FEATURES_AUDIT.md:434 | Construction | 8 atomic: 4 Pending, 2 Partly done, 1 Fixed, 1 Deferred | reports/PARITY_REGISTER.md §HOST | e2e:69; unit:backend |
| HOST-444 | SITEMONITOR_FEATURES_AUDIT.md:444 | Maintenance | 14 atomic: 6 Fixed, 6 Done, 1 Partly done, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:47; e2e:50; e2e:51; e2e:63; unit:backend; unit:frontend; unit:shared |
| HOST-463 | SITEMONITOR_FEATURES_AUDIT.md:463 | 10. Docs that have drifted | 9 atomic: 7 Fixed, 2 Pending | reports/PARITY_REGISTER.md §HOST | e2e:03; e2e:12; e2e:28; e2e:36; unit:backend; unit:frontend; unit:shared |
| HOST-480 | SITEMONITOR_FEATURES_AUDIT.md:480 | 11. Merging another app into SiteMonitor | Heading only (0 rows) | reports/PARITY_REGISTER.md §HOST | — |
| HOST-482 | SITEMONITOR_FEATURES_AUDIT.md:482 | Patterns that already worked here | 11 atomic: 10 Implemented-verified, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:04; e2e:08; e2e:16; e2e:18; e2e:20; e2e:21; e2e:24; e2e:25; e2e:31 |
| HOST-497 | SITEMONITOR_FEATURES_AUDIT.md:497 | Decide first | 5 atomic: 2 Pending, 1 Implemented-verified, 1 Done, 1 Partly done | reports/PARITY_REGISTER.md §HOST | e2e:49; e2e:57; unit:backend |
| HOST-504 | SITEMONITOR_FEATURES_AUDIT.md:504 | Checklist for every merged feature | 13 atomic: 5 Partly done, 5 Done, 2 Implemented-verified, 1 Pending | reports/PARITY_REGISTER.md §HOST | e2e:04; e2e:13; e2e:32; e2e:36; e2e:49; e2e:57; e2e:63; e2e:64; py:route-inventory; unit:backend; unit:frontend; unit:shared |
| HOST-547 | SITEMONITOR_FEATURES_AUDIT.md:547 | Appendix A. Database tables (21 migrations) | 15 atomic: 15 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:08; e2e:14; e2e:21; e2e:24; e2e:25; e2e:26; e2e:27; e2e:28; e2e:29; e2e:30; e2e:33; e2e:35; e2e:36; e2e:37 |
| HOST-567 | SITEMONITOR_FEATURES_AUDIT.md:567 | Appendix B. API routes by area (all under `/api`, behind sign-in unless noted) | 12 atomic: 12 Implemented-verified | reports/PARITY_REGISTER.md §HOST | e2e:01; e2e:02; e2e:03; e2e:04; e2e:06; e2e:07; e2e:08; e2e:14; e2e:24; e2e:31; e2e:35; e2e:37 |
| RES-4 | S5.md:4 | 1. Executive brief | 4 atomic: 3 Done, 1 Partly done | reports/PARITY_REGISTER.md §RES | e2e:53; unit:backend; unit:shared |
| RES-7 | S5.md:7 | 2. Verified backup baseline | 9 atomic: 8 Partly done, 1 Done | reports/PARITY_REGISTER.md §RES | e2e:53; e2e:54; unit:backend; unit:shared |
| RES-18 | S5.md:18 | 3. Dashboard information architecture | 21 atomic: 11 Partly done, 8 Done, 1 Deferred, 1 Pending | reports/PARITY_REGISTER.md §RES | e2e:04; e2e:06; e2e:08; e2e:13; e2e:36; e2e:49; e2e:53; e2e:61; e2e:63; unit:backend; unit:frontend; unit:shared |
| RES-40 | S5.md:40 | 4. Current zone inventory and snapshot counts | 6 atomic: 4 Done, 2 Partly done | reports/PARITY_REGISTER.md §RES | e2e:53; unit:backend; unit:shared |
| RES-59 | S5.md:59 | Room directory (restricted internal use) | 3 atomic: 2 Partly done, 1 Done | reports/PARITY_REGISTER.md §RES | e2e:53; py:git-hygiene; unit:backend; unit:shared |
| RES-87 | S5.md:87 | Historical zone reconciliation | 5 atomic: 4 Done, 1 Pending | reports/PARITY_REGISTER.md §RES | unit:backend |
| RES-106 | S5.md:106 | 5. Zone workspace | 8 atomic: 5 Partly done, 2 Pending, 1 Done | reports/PARITY_REGISTER.md §RES | e2e:53; e2e:54; e2e:55 |
| RES-109 | S5.md:109 | 6. Alert and monitoring engine | 24 atomic: 23 Done, 1 Partly done | reports/PARITY_REGISTER.md §RES | e2e:54; e2e:55; unit:backend; unit:shared |
| RES-129 | S5.md:129 | Monitoring register (new feature) | 9 atomic: 8 Done, 1 Partly done | reports/PARITY_REGISTER.md §RES | e2e:54; unit:backend; unit:shared |
| RES-132 | S5.md:132 | 7. Work, permission and equipment operations | 22 atomic: 15 Done, 5 Partly done, 2 Pending | reports/PARITY_REGISTER.md §RES | e2e:54; e2e:55; e2e:62; unit:backend; unit:shared |
| RES-141 | S5.md:141 | 8. Personnel, privacy and reporting | 17 atomic: 8 Done, 5 Partly done, 3 Pending, 1 Deferred | reports/PARITY_REGISTER.md §RES | e2e:39; e2e:54; unit:backend; unit:shared |
| RES-146 | S5.md:146 | 9. Exhaustive source field mapping | 134 atomic: 112 Done, 22 Partly done | reports/PARITY_REGISTER.md §RES | e2e:62; unit:backend |
| RES-171 | S5.md:171 | 10. Technical architecture (proposed) | 26 atomic: 14 Done, 10 Partly done, 2 Pending | reports/PARITY_REGISTER.md §RES | e2e:04; e2e:32; e2e:35; e2e:36; e2e:39; e2e:53; e2e:54; e2e:55; e2e:63; e2e:64; py:deploy; unit:backend; unit:frontend; unit:shared |
| RES-176 | S5.md:176 | 11. Migration procedure | 8 atomic: 6 Done, 2 Pending | reports/PARITY_REGISTER.md §RES | e2e:53; unit:backend |
| RES-179 | S5.md:179 | 12. Acceptance tests and delivery milestones | 10 atomic: 5 Partly done, 4 Done, 1 Pending | reports/PARITY_REGISTER.md §RES | e2e:13; e2e:36; e2e:41; e2e:42; e2e:53; e2e:54; e2e:55; e2e:60; e2e:63; e2e:65; e2e:66; e2e:68; unit:backend; unit:shared |
| RES-190 | S5.md:190 | 13. Implementation instructions for coding agents | 10 atomic: 5 Partly done, 3 Pending, 2 Done | reports/PARITY_REGISTER.md §RES | e2e:53; py:git-hygiene; unit:backend |
| BMP-21 | BMP_FEATURES_AUDIT.md:21 | 0. Summary for the merge | Heading only (0 rows) | reports/PARITY_REGISTER.md §BMP | — |
| BMP-23 | BMP_FEATURES_AUDIT.md:23 | What BMP is | 5 atomic: 3 Pending, 1 Partly done, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:56; unit:backend; unit:shared |
| BMP-32 | BMP_FEATURES_AUDIT.md:32 | What is worth carrying over | 3 atomic: 2 Done, 1 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:58; e2e:59; e2e:60; unit:backend; unit:frontend; unit:shared |
| BMP-44 | BMP_FEATURES_AUDIT.md:44 | What should not be carried over as-is | 7 atomic: 6 Pending, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:04; e2e:36; unit:backend |
| BMP-56 | BMP_FEATURES_AUDIT.md:56 | The 10 biggest risks | 10 atomic: 3 Done, 3 Fixed, 2 Partly done, 2 Pending | reports/PARITY_REGISTER.md §BMP | e2e:56; e2e:58; e2e:61; unit:backend; unit:shared |
| BMP-71 | BMP_FEATURES_AUDIT.md:71 | Recommended approach | 7 atomic: 3 Done, 3 Pending, 1 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:36; e2e:56; e2e:58; e2e:59; e2e:60; e2e:61; unit:backend; unit:shared |
| BMP-84 | BMP_FEATURES_AUDIT.md:84 | 1. Codebase inventory | Heading only (0 rows) | reports/PARITY_REGISTER.md §BMP | — |
| BMP-86 | BMP_FEATURES_AUDIT.md:86 | 1.1 Files | 22 atomic: 11 Done, 11 Pending | reports/PARITY_REGISTER.md §BMP | e2e:04; e2e:36; e2e:56; e2e:58; e2e:59; e2e:60; e2e:61; e2e:66; e2e:67; unit:backend; unit:frontend; unit:shared |
| BMP-116 | BMP_FEATURES_AUDIT.md:116 | 1.2 Runtime layers and load order (`index.html`) | 6 atomic: 6 Pending | reports/PARITY_REGISTER.md §BMP | Pending; see atomic register |
| BMP-128 | BMP_FEATURES_AUDIT.md:128 | 1.3 Repository state at audit time | 4 atomic: 2 Pending, 2 Done | reports/PARITY_REGISTER.md §BMP | unit:backend |
| BMP-160 | BMP_FEATURES_AUDIT.md:160 | 2. Architecture | 8 atomic: 4 Pending, 3 Done, 1 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:56; e2e:57; unit:backend; unit:shared |
| BMP-185 | BMP_FEATURES_AUDIT.md:185 | 3. Feature catalogue | Heading only (0 rows) | reports/PARITY_REGISTER.md §BMP | — |
| BMP-189 | BMP_FEATURES_AUDIT.md:189 | 3.1 Projects | 9 atomic: 7 Done, 2 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:57; e2e:58; e2e:61; unit:backend; unit:frontend; unit:shared |
| BMP-201 | BMP_FEATURES_AUDIT.md:201 | 3.2 Dashboard (`renderDashboard` `:786`) | 11 atomic: 11 Done | reports/PARITY_REGISTER.md §BMP | e2e:56; e2e:57; e2e:59; unit:backend; unit:frontend; unit:shared |
| BMP-222 | BMP_FEATURES_AUDIT.md:222 | 3.3 Closeout and audit lifecycle | 5 atomic: 4 Done, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:59; unit:backend; unit:frontend; unit:shared |
| BMP-232 | BMP_FEATURES_AUDIT.md:232 | 3.4 BOQ / BOM (bill of quantities / materials) | 12 atomic: 12 Done | reports/PARITY_REGISTER.md §BMP | e2e:57; unit:backend; unit:frontend; unit:shared |
| BMP-249 | BMP_FEATURES_AUDIT.md:249 | 3.5 Ledger (`renderLedger` `:1506`) | 6 atomic: 6 Done | reports/PARITY_REGISTER.md §BMP | e2e:59; unit:backend; unit:frontend; unit:shared |
| BMP-258 | BMP_FEATURES_AUDIT.md:258 | 3.6 Procurement pipeline (`renderProcurement` `:1802`) | 4 atomic: 4 Done | reports/PARITY_REGISTER.md §BMP | e2e:58; unit:backend; unit:shared |
| BMP-265 | BMP_FEATURES_AUDIT.md:265 | 3.7 Purchases | 19 atomic: 16 Done, 3 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:58; e2e:59; e2e:60; unit:backend; unit:frontend; unit:shared |
| BMP-289 | BMP_FEATURES_AUDIT.md:289 | 3.8 Incomes | 3 atomic: 3 Done | reports/PARITY_REGISTER.md §BMP | e2e:59; unit:backend; unit:frontend; unit:shared |
| BMP-295 | BMP_FEATURES_AUDIT.md:295 | 3.9 Receipt images and gallery | 6 atomic: 4 Done, 1 Partly done, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:59; e2e:60; e2e:63; unit:backend; unit:frontend |
| BMP-306 | BMP_FEATURES_AUDIT.md:306 | 3.10 Encode Receipts mode (Ctrl+E, `#encoding-modal`) | 11 atomic: 8 Done, 2 Partly done, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:60; unit:frontend |
| BMP-325 | BMP_FEATURES_AUDIT.md:325 | 3.11 Costing summary and printing | 3 atomic: 3 Done | reports/PARITY_REGISTER.md §BMP | e2e:60; unit:frontend |
| BMP-334 | BMP_FEATURES_AUDIT.md:334 | 3.12 Audit trail | 4 atomic: 3 Partly done, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:59; unit:backend; unit:frontend |
| BMP-342 | BMP_FEATURES_AUDIT.md:342 | 3.13 Undo and redo | 3 atomic: 2 Done, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:59; unit:backend; unit:frontend |
| BMP-348 | BMP_FEATURES_AUDIT.md:348 | 3.14 Backup, restore and migration | 6 atomic: 2 Pending, 2 Partly done, 1 Deferred, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:32; e2e:63; unit:backend; unit:frontend |
| BMP-362 | BMP_FEATURES_AUDIT.md:362 | 3.15 Data management (`#data-modal`) | 1 atomic: 1 Pending | reports/PARITY_REGISTER.md §BMP | Pending; see atomic register |
| BMP-366 | BMP_FEATURES_AUDIT.md:366 | 3.16 Search and command palette | 9 atomic: 7 Done, 1 Pending, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:08; e2e:61; unit:backend; unit:frontend; unit:shared |
| BMP-383 | BMP_FEATURES_AUDIT.md:383 | 3.17 Keyboard and pointer controls | 32 atomic: 28 Done, 3 Pending, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:08; e2e:14; e2e:36; e2e:58; e2e:59; e2e:60; e2e:61; unit:frontend |
| BMP-430 | BMP_FEATURES_AUDIT.md:430 | 3.18 Right-click menus | 8 atomic: 6 Done, 2 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:61 |
| BMP-443 | BMP_FEATURES_AUDIT.md:443 | 3.19 Appearance and preferences | 7 atomic: 4 Done, 3 Pending | reports/PARITY_REGISTER.md §BMP | e2e:11; e2e:36; unit:frontend |
| BMP-452 | BMP_FEATURES_AUDIT.md:452 | 3.20 Onboarding and hints | 5 atomic: 5 Done | reports/PARITY_REGISTER.md §BMP | e2e:04; e2e:61; e2e:63; unit:frontend |
| BMP-460 | BMP_FEATURES_AUDIT.md:460 | 3.21 Accounts and write authority (Rust, optional) | 8 atomic: 8 Pending | reports/PARITY_REGISTER.md §BMP | e2e:06; e2e:31; e2e:35 |
| BMP-473 | BMP_FEATURES_AUDIT.md:473 | 3.22 Offline and PWA | 7 atomic: 4 Pending, 2 Done, 1 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:04; e2e:63 |
| BMP-483 | BMP_FEATURES_AUDIT.md:483 | 3.23 Distribution targets | 5 atomic: 5 Pending | reports/PARITY_REGISTER.md §BMP | Pending; see atomic register |
| BMP-495 | BMP_FEATURES_AUDIT.md:495 | 4. Data model | Heading only (0 rows) | reports/PARITY_REGISTER.md §BMP | — |
| BMP-497 | BMP_FEATURES_AUDIT.md:497 | 4.1 Storage | 5 atomic: 4 Done, 1 Partly done | reports/PARITY_REGISTER.md §BMP | unit:backend |
| BMP-505 | BMP_FEATURES_AUDIT.md:505 | 4.2 Records | 83 atomic: 78 Done, 5 Pending | reports/PARITY_REGISTER.md §BMP | unit:backend; unit:shared |
| BMP-581 | BMP_FEATURES_AUDIT.md:581 | 4.3 ID format | 2 atomic: 2 Done | reports/PARITY_REGISTER.md §BMP | unit:backend |
| BMP-585 | BMP_FEATURES_AUDIT.md:585 | 4.4 Values that are derived and never stored | 7 atomic: 7 Done | reports/PARITY_REGISTER.md §BMP | unit:backend; unit:shared |
| BMP-589 | BMP_FEATURES_AUDIT.md:589 | 4.5 localStorage keys | 14 atomic: 8 Done, 6 Pending | reports/PARITY_REGISTER.md §BMP | e2e:11; e2e:36; e2e:57; e2e:58; e2e:59; e2e:61; unit:frontend |
| BMP-609 | BMP_FEATURES_AUDIT.md:609 | 4.6 File formats | 6 atomic: 3 Partly done, 3 Pending | reports/PARITY_REGISTER.md §BMP | unit:backend |
| BMP-621 | BMP_FEATURES_AUDIT.md:621 | 4.7 State that exists only in memory (lost on reload) | 4 atomic: 2 Done, 1 Fixed, 1 Pending | reports/PARITY_REGISTER.md §BMP | e2e:06; e2e:59; e2e:60; e2e:61; unit:frontend |
| BMP-627 | BMP_FEATURES_AUDIT.md:627 | 5. Business rules and formulas | 1 atomic: 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:56; unit:backend; unit:shared |
| BMP-631 | BMP_FEATURES_AUDIT.md:631 | 5.1 Money (`app.js:9-78`) | 6 atomic: 6 Done | reports/PARITY_REGISTER.md §BMP | e2e:56; unit:shared |
| BMP-643 | BMP_FEATURES_AUDIT.md:643 | 5.2 Effective price (`:2815`) | 2 atomic: 2 Done | reports/PARITY_REGISTER.md §BMP | unit:shared |
| BMP-649 | BMP_FEATURES_AUDIT.md:649 | 5.3 Payment breakdown and paid total (`:2822-2847`) | 4 atomic: 4 Done | reports/PARITY_REGISTER.md §BMP | unit:backend; unit:shared |
| BMP-661 | BMP_FEATURES_AUDIT.md:661 | 5.4 Dashboard, ledger and procurement figures | 9 atomic: 9 Done | reports/PARITY_REGISTER.md §BMP | e2e:56; e2e:58; unit:backend; unit:shared |
| BMP-675 | BMP_FEATURES_AUDIT.md:675 | 5.5 Running balance (`:1646-1694`) | 5 atomic: 4 Done, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:59; unit:backend; unit:shared |
| BMP-684 | BMP_FEATURES_AUDIT.md:684 | 5.6 Stage pipeline | 11 atomic: 9 Done, 2 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:58; unit:backend; unit:frontend; unit:shared |
| BMP-706 | BMP_FEATURES_AUDIT.md:706 | 5.7 Duplicate detection | 5 atomic: 4 Done, 1 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:58; e2e:59; e2e:60; unit:backend; unit:shared |
| BMP-716 | BMP_FEATURES_AUDIT.md:716 | 5.8 Validation | 8 atomic: 4 Done, 4 Fixed | reports/PARITY_REGISTER.md §BMP | e2e:57; e2e:58; unit:backend; unit:frontend; unit:shared |
| BMP-729 | BMP_FEATURES_AUDIT.md:729 | 5.9 Reconciliation ("sanity") engine (`app.js:82-201`; Rust `sanity.rs:74-193`) | 6 atomic: 5 Done, 1 Pending | reports/PARITY_REGISTER.md §BMP | e2e:57; unit:backend; unit:shared |
| BMP-741 | BMP_FEATURES_AUDIT.md:741 | 5.10 Math-expression inputs | 6 atomic: 3 Done, 2 Partly done, 1 Pending | reports/PARITY_REGISTER.md §BMP | unit:shared |
| BMP-752 | BMP_FEATURES_AUDIT.md:752 | 5.11 Encoding-mode save (`:3709`) | 5 atomic: 3 Fixed, 1 Partly done, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:60; unit:frontend; unit:shared |
| BMP-760 | BMP_FEATURES_AUDIT.md:760 | 5.12 Restore rules | 10 atomic: 7 Done, 2 Pending, 1 Partly done | reports/PARITY_REGISTER.md §BMP | unit:backend |
| BMP-781 | BMP_FEATURES_AUDIT.md:781 | 5.13 Legacy migration (`:4060`) | 5 atomic: 5 Pending | reports/PARITY_REGISTER.md §BMP | Pending; see atomic register |
| BMP-790 | BMP_FEATURES_AUDIT.md:790 | 5.14 Other rules | 7 atomic: 3 Done, 2 Fixed, 2 Pending | reports/PARITY_REGISTER.md §BMP | e2e:59; e2e:60; e2e:63; unit:frontend |
| BMP-804 | BMP_FEATURES_AUDIT.md:804 | 6. Integration surface: what collides with a host app | 26 atomic: 22 Pending, 3 Done, 1 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:04; e2e:08; e2e:36; e2e:56; e2e:60; unit:backend; unit:frontend; unit:shared |
| BMP-884 | BMP_FEATURES_AUDIT.md:884 | 7. Defects and risks | Heading only (0 rows) | reports/PARITY_REGISTER.md §BMP | — |
| BMP-888 | BMP_FEATURES_AUDIT.md:888 | 7.1 Critical: data loss, wrong money, security | 6 atomic: 2 Done, 2 Fixed, 1 Partly done, 1 Pending | reports/PARITY_REGISTER.md §BMP | e2e:56; e2e:61; unit:backend; unit:shared |
| BMP-928 | BMP_FEATURES_AUDIT.md:928 | 7.2 High | 17 atomic: 10 Fixed, 3 Partly done, 3 Pending, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:13; e2e:35; e2e:36; e2e:56; e2e:58; e2e:59; e2e:60; e2e:61; unit:backend; unit:frontend; unit:shared |
| BMP-1024 | BMP_FEATURES_AUDIT.md:1024 | 7.3 Medium | 25 atomic: 12 Fixed, 9 Pending, 3 Done, 1 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:13; e2e:36; e2e:56; e2e:57; e2e:58; e2e:59; e2e:60; e2e:61; e2e:65; unit:backend; unit:frontend; unit:shared |
| BMP-1054 | BMP_FEATURES_AUDIT.md:1054 | 7.4 Low and cleanup | 12 atomic: 6 Fixed, 5 Pending, 1 Done | reports/PARITY_REGISTER.md §BMP | e2e:60; e2e:61; unit:backend; unit:frontend; unit:shared |
| BMP-1073 | BMP_FEATURES_AUDIT.md:1073 | 8. JS vs Rust differences | 10 atomic: 8 Done, 2 Pending | reports/PARITY_REGISTER.md §BMP | unit:backend; unit:shared |
| BMP-1093 | BMP_FEATURES_AUDIT.md:1093 | 9. Tests and tooling | 14 atomic: 8 Done, 4 Pending, 2 Partly done | reports/PARITY_REGISTER.md §BMP | e2e:56; e2e:58; e2e:59; e2e:60; e2e:61; e2e:67; unit:backend; unit:frontend; unit:shared |
| BMP-1130 | BMP_FEATURES_AUDIT.md:1130 | 10. Documentation vs code | 8 atomic: 8 Pending | reports/PARITY_REGISTER.md §BMP | Pending; see atomic register |
| BMP-1145 | BMP_FEATURES_AUDIT.md:1145 | 11. Merge checklist | Heading only (0 rows) | reports/PARITY_REGISTER.md §BMP | — |
| BMP-1147 | BMP_FEATURES_AUDIT.md:1147 | 11.1 Decide first | 4 atomic: 2 Done, 2 Pending | reports/PARITY_REGISTER.md §BMP | e2e:56; unit:backend; unit:shared |
| BMP-1156 | BMP_FEATURES_AUDIT.md:1156 | 11.2 Before moving any real data | 5 atomic: 4 Pending, 1 Done | reports/PARITY_REGISTER.md §BMP | unit:backend |
| BMP-1164 | BMP_FEATURES_AUDIT.md:1164 | 11.3 Port | 24 atomic: 15 Done, 5 Partly done, 4 Pending | reports/PARITY_REGISTER.md §BMP | e2e:36; e2e:56; e2e:58; e2e:59; e2e:60; e2e:61; unit:backend; unit:frontend; unit:shared |
| BMP-1193 | BMP_FEATURES_AUDIT.md:1193 | 11.4 Verify after the merge | 3 atomic: 2 Partly done, 1 Done | reports/PARITY_REGISTER.md §BMP | unit:backend; unit:shared |
| BMP-1201 | BMP_FEATURES_AUDIT.md:1201 | 12. Limits of this audit | 4 atomic: 4 Pending | reports/PARITY_REGISTER.md §BMP | Pending; see atomic register |
| AUTH-10 | USER_ACCOUNT_AUDIT.md:10 | Summary | 3 atomic: 3 Implemented-verified | reports/PARITY_REGISTER.md §AUTH | e2e:06; e2e:35 |
| AUTH-16 | USER_ACCOUNT_AUDIT.md:16 | 1. Architecture | 18 atomic: 7 Pending, 6 Implemented-verified, 3 Fixed, 2 Preserved | reports/PARITY_REGISTER.md §AUTH | e2e:00; e2e:04; e2e:14; e2e:35; e2e:41; py:deploy; unit:backend; unit:shared |
| AUTH-80 | USER_ACCOUNT_AUDIT.md:80 | 2. Authentication | 16 atomic: 9 Implemented-verified, 3 Done, 1 Deferred, 1 Preserved, 1 Pending, 1 Fixed | reports/PARITY_REGISTER.md §AUTH | e2e:06; e2e:14; e2e:31; e2e:35; e2e:41; e2e:63; e2e:64; unit:backend; unit:frontend; unit:shared |
| AUTH-100 | USER_ACCOUNT_AUDIT.md:100 | 3. Authorization | 12 atomic: 10 Implemented-verified, 1 Preserved, 1 linked | reports/PARITY_REGISTER.md §AUTH | e2e:01; e2e:05; e2e:06; e2e:25; e2e:31; e2e:35; e2e:41; unit:shared |
| AUTH-116 | USER_ACCOUNT_AUDIT.md:116 | 4. Database initialization and accounts | 12 atomic: 6 Pending, 4 Implemented-verified, 1 Fixed, 1 Partly done | reports/PARITY_REGISTER.md §AUTH | e2e:01; e2e:07; e2e:35; e2e:37 |
| AUTH-149 | USER_ACCOUNT_AUDIT.md:149 | 5. Git and data handling | 7 atomic: 5 Pending, 1 Done, 1 Implemented-verified | reports/PARITY_REGISTER.md §AUTH | py:deploy; py:git-hygiene |
| AUTH-160 | USER_ACCOUNT_AUDIT.md:160 | 6. Findings | 10 atomic: 4 Implemented-verified, 3 Fixed, 2 Partly done, 1 Pending | reports/PARITY_REGISTER.md §AUTH | e2e:35; e2e:38; e2e:39; e2e:41; unit:backend |
| AUTH-175 | USER_ACCOUNT_AUDIT.md:175 | 7. Readiness for the planned features | 16 atomic: 7 Done, 5 Implemented-verified, 2 Pending, 2 Partly done | reports/PARITY_REGISTER.md §AUTH | e2e:06; e2e:35; e2e:39; e2e:42; unit:backend; unit:shared |
| AUTH-189 | USER_ACCOUNT_AUDIT.md:189 | 8. Not covered | 3 atomic: 1 Pending, 1 Implemented-verified, 1 Partly done | reports/PARITY_REGISTER.md §AUTH | e2e:31; e2e:41; e2e:42 |
