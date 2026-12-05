# Architecture
Use existing workspace switcher with Construction, Maintenance, Financial; category switcher only inside Maintenance. Reuse map/zone registry, identity, workforce, scheduling, alerts, audit, media, backup and shared components when semantics match. Keep financial entities separate with optional authorized links to originating work/project. Never infer payment from approval, installation from delivery, or verification from completion.

Audit existing Domain, Permission, Route, nav_for, page_tabs, DataScope, sync::load, ALL_SCOPES, private router, scheduler, EstateSettings, migration registry, TABLES, ESTATE_TABLES, WORKFORCE_TABLES, RESTORABLE_OLDER and service worker version. Update exhaustive matches, reset/restore broadcasts and design coverage tests. Do not add a Financial Domain variant blindly to tables that do not need it. Use typed category scope and explicit mapping for ambiguous legacy rows. Centralize backup table registry where practical. Maintain one app shell and one deployment.

Record architecture decisions with alternatives, compatibility, migration and rollback. Preserve existing API contracts or version them explicitly.
