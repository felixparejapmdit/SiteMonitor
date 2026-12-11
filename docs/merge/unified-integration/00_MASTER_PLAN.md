# Approved master plan
One SiteMonitor application, one identity system, one PostgreSQL database, existing Rust/Axum/Dioxus/SeaORM architecture subject to source verification. Construction remains intact. Maintenance contains General (existing) and Residential (S5). Financial contains BMP (Budget Monitoring & Procurement). Workforce and administration remain shared. Do not confuse the already integrated Service 5 workforce with S5 residential maintenance.

Approved: VIP read-only financial access; Admin full administration subject to safety and workflow invariants; Office Staff configurable permissions; Maytungkulin own job orders (view and submit), own profile with sensitive changes requiring approval. Existing VIP maintenance exclusion remains the proposed default pending verification. Preserve existing account bootstrap, role overrides and historical attribution.

Non-goals: standalone BMP shell, second login, second database, React rewrite, duplicated service worker, speculative inventory or new business modules. Preserve legitimate features, not defects. Every source feature and field must be traced to a native equivalent, preserved legacy record, explicit replacement or owner-approved exclusion. No silent omission or scope expansion.

Precedence: approved decisions > this integration plan > source specifications for domain behavior > historical audit observations. Actual code determines current state, not stale documentation. Log contradictions and stop for owner decisions when they affect money, access, privacy or data loss.
