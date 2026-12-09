# SiteMonitor — Construction Progress & Project Monitoring

## 1. Product and integration scope
Integrate into the existing Construction workspace of SiteMonitor / Service 5 Management. Do not create a separate application, authentication system, database, or duplicate personnel/inventory records. Preserve Maintenance, Job Orders, Shared Services, infractions, system administration and existing routes. Reuse existing project/job-order relationships after auditing their semantics; a job order is not automatically a project. Existing PWA remains the deployment target. No AI is required. All examples and thresholds below are proposed defaults, not production facts.

## 2. Product requirements
- Portfolio: one expandable download-manager-style row per project; verified progress, planned marker, forecast remaining time, current activity, material readiness, reporting freshness and health. Filter by category, location, owner, status, priority and exceptions; search, sort, favorites and saved views. Principal sees only authorized published data.
- Expanded row: last three verified completed activities (actual duration/date), current activity (quantity, elapsed and remaining work, blockers), next three eligible activities (dependencies, planned duration, forecast start, material readiness). Show parallel active activities and separate last-three-update history. Full history remains accessible.
- Project workspace: Overview, Activities, Daily Updates, Schedule, Materials, Manpower, Quality, Documents, Changes, Reports, History. Reuse existing pages where equivalent. Gantt is secondary.
- Guided creation: reference, name, category (construction/renovation/remediation), zone, scope/exclusions, priority, manager, supervisor, encoder, start/target, calendar, visibility and reporting deadline. Draft before activation. Templates for general construction, interior renovation, waterproofing, electrical/mechanical and custom. Duplicate templates without copying actuals. CSV import with mapping, preview, validation and idempotency.
- Work breakdown: project > optional phases/work packages > measurable leaf activities > incremental accomplishments. Each leaf has stable ID, quantity/unit, measurement method, weight, duration, calendar, dependencies, personnel, equipment, materials, inspection and acceptance criteria. Preserve original and revised approved baselines.
- Daily update center: assigned reporting queue, quick entry and keyboard-friendly bulk grid, secure draft autosave, previous totals as context only. Record incremental quantities, workers/hours, work status, delays, inspection, concerns and authorized attachments. Support paper field forms and centralized office encoding. No mandatory mobile use.
- Reporting: create obligations on required days; explicit no-work, curing, blocked and non-working statuses. Missing is never zero. Workflow required/draft/submitted/returned/approved/published/exempt; overdue is independent. Store work date and authoritative timestamps. Configurable deadlines and escalation; proposed submission 4:30 PM, publication 5 PM local time. Preserve late history. Generate individual and consolidated daily/weekly/monthly reports and printable/PDF layouts. Review before publication; immutable snapshots and traceable corrections. Exclude restricted personnel, prices and security details unless explicitly authorized.
- Materials: activity-specific requirements, specifications, quantity, required date, owner, purchase requests/orders, expected receipts, quality inspection, allocation, issue and consumption. Lookahead 3/7/14/30 days plus all long-lead items. Detect shortages, late purchasing/delivery and competing reservations. Ready means suitable, allocated and available at required location/time, not merely ordered.
- Quality and scope: failed inspection, deficiency, rework, scope variation approval, revised baseline, observation period and reopening. Remediation includes diagnosis, repair, testing and confirmed resolution. Emergency work remains audited.
- Alerts: missing/late reports, pending review, no progress, schedule variance, material shortage, procurement overdue, delivery delay, failed inspection, excess quantity, manpower conflict, stale forecast, unresolved blocker. Include cause, severity, owner, action, deadline, acknowledgement, escalation and resolution; deduplicate persistent conditions. Separate schedule, materials, quality, manpower, reporting and decision health.

## 3. Delivery strategy
Audit once; implement vertical slices using existing stack and shared primitives. Do not restart completed phases or introduce a parallel Rust rewrite. Rust/WASM and Tauri are conditional architecture decisions, not prerequisites for this integration; if already mandated in repository instructions, reconcile before coding. Use existing database, migrations, auth, deployment and test commands. No destructive migration or production cutover without approval.

| Gate | Deliverable | Exit condition |
|---|---|---|
| A | Repository audit, route/entity/permission reuse map, screenshots, migration plan | conflicts resolved; existing tests baseline recorded |
| B | Classic shell refinement and project overview, project setup and weighted progress | real persisted data, both themes, existing navigation preserved |
| C | Daily encoding, obligations, approval/publication, report exports | end-to-end daily workflow and immutable history |
| D | Materials, procurement, reservations and lookahead | concurrent stock allocation and shortage tests |
| E | Scheduling, forecasting, variations, quality, manpower and alerts | dependency and acceptance scenarios pass |
| F | PWA, security, performance, accessibility, pilot and recovery | release evidence and approval |

Use independent workstreams only where file ownership and dependencies are clear. Run focused tests per change, full regression at integration gates. Avoid repeated audits, speculative abstractions and unnecessary dependencies. Do not skip correctness/security tests to save time. No reliable duration estimate until repository audit; report effort and remaining risks at Gate A.

## 4. Operational success targets
Portfolio understood within 30 seconds, exceptions within 10 seconds, routine daily encoding within 60 seconds; 100% on-time required reports as an operational target; zero duplicate allocations, duplicate accomplishments or untraceable revisions. Validate with actual office pilot; targets are not measured results.
