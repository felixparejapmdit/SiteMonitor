# Classic UI/UX integration

## References
![Requested progress interface](references/progress-dashboard.webp)
![Existing appearance settings](references/current-appearance.webp)

The first screenshot defines the desired compact content-first project list. The second shows the existing Classic and macOS Golden Gate selector, Classic light/emerald appearance, Golden Gate color controls, window presentation and account-scoped preferences. Preserve these behaviors. Do not add a third theme or rename Classic. Apply shared Classic refinements across existing pages without changing their workflows; project-specific progress rows belong in Construction. Golden Gate retains its own styling and receives equivalent functionality.

## Layout
Reuse existing shell, sidebar collapse, workspace navigation, breadcrumbs, route guards and settings. Keep existing active emerald treatment, neutral light surfaces, restrained typography and subtle dividers. Prefer flat rows over large cards. Use existing design tokens, icon library and spacing; avoid new global CSS overrides. Preserve account-specific preferences, Classic light mode, Golden Gate light/dark/system, and desktop-style presentation only where already supported (screenshot indicates >=1024px). No global preference changes.

Suggested Construction navigation (map to actual routes, merge equivalents): Overview, All Projects, Daily Updates, Schedule, Materials, Procurement, Alerts, Reports. Approvals, Personnel, Audit History and Settings should reuse shared destinations rather than duplicate them. Maintenance and Shared Services remain intact.

## Project overview
Header: breadcrumb, Projects title, concise search/filter controls and permission-gated New Project action. Category tabs All / Construction / Renovation / Remediation. Each row: disclosure chevron, name, right-aligned percentage, thin full-width emerald progress track, dashed planned marker, compact secondary line for status, ETA and freshness. Keep green physical progress independent of health; use textual amber/red exception indicators. Completed/accepted and on-hold states explicitly labeled. No false 100% acceptance. Compact default; optional density if existing settings support it.

Click or keyboard activate row to expand inline, preserving scroll and filters. Show last three completed, current (plus parallel count), next three eligible, material readiness, reporting status, management actions and link to full workspace. Separate update history tab. No nested interactive controls inside a button; use semantic disclosure button with aria-expanded/controls. Do not use color alone. Show progressbar accessible name/value, focus rings, reduced motion, and appropriate contrast. Loading skeletons, empty state, retry, stale/offline and permission-denied states must be explicit.

## Responsive and performance
Desktop: compact list, optional contextual detail pane on wide screens; target 10–15 collapsed rows on typical desktop subject to viewport. Mobile: existing responsive navigation, wrapping metadata, touch-friendly controls and no horizontal overflow. Bulk grid may scroll within its own region. Use existing query cache, batched portfolio summary endpoint, pagination or virtualization only if measured need, lazy expanded details, targeted invalidation and stable keys. No per-row network waterfall. Preserve scroll and keyboard focus on refresh/theme switch. Avoid animation that blocks input.

## Verification
Capture before/after screenshots of Classic overview, expanded row, daily entry, materials, settings and representative existing Construction/Maintenance/shared pages. Repeat Golden Gate light/dark and mobile widths. Verify both themes share routes, data, permissions and actions. Test keyboard-only operation, screen reader labels, contrast, reduced motion, and account preference isolation. Aim WCAG 2.2 AA. Reference images are design inputs, not exact pixel specifications; reuse existing tokens rather than guessing font/color values.
