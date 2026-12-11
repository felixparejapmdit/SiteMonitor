# Classic UI/UX audit for Construction Progress

Audit date: 2026-12-09. Read-only; no UI was changed. References:
- `docs/construction-progress/references/progress-dashboard.webp` (target direction);
- `current-appearance.webp` (existing Appearance settings);
- [UI_UX_SPEC.md](../UI_UX_SPEC.md);
- the repository rules in `CLAUDE.md` § Interface design;
- [docs/design-system/DESIGN_SYSTEM.md](../../design-system/DESIGN_SYSTEM.md).

Domain context: [CONSTRUCTION_INTEGRATION_AUDIT.md](CONSTRUCTION_INTEGRATION_AUDIT.md).

## 1. Summary

Classic is already close to the target: a light, neutral, emerald-accented interface with a sidebar of categories and pages and flat divided rows.

The "Active jobs" list already renders one row per project, with:
- name and status pill;
- a secondary line (stream · zone · due date);
- an emerald `ProgressBar` and a right-aligned percentage.

Source: `frontend/src/views/home.rs:346-366`.

The gap to the reference:
- The bar is short (`w-40`) and hidden below `sm`.
- There is no planned marker.
- There is no inline expansion.
- There is no category tab row.
- The project list is part of Overview, not its own page.

**Most of the change can be module-specific.** It needs one new row component, one disclosure component and a small `ProgressBar` extension. No global token change is needed.

**Golden Gate stays untouched** if the new classes are defined once in the shared layer, using tokens only, and given Golden Gate adjustments inside its existing scoped block.

## 2. Existing Classic architecture

| Aspect | Implementation | Evidence |
|---|---|---|
| Tokens | RGB-triplet CSS variables on `:root` (`--c-page`, `--c-surface`, `--c-sidebar`, `--c-hover`, `--c-ink`, `--c-muted`, `--c-line`, `--c-accent`, `--c-accent-ink`, `--c-accent-soft`, tag pairs, `--glass`); `color-scheme: light` | `frontend/styles/input.css:13-35` |
| Tailwind mapping | `bg-page`, `bg-surface`, `bg-sidebar`, `bg-hover`, `text-ink`, `text-muted`, `border-line`, `bg-accent` (+ink/soft), `tag-*` | `frontend/tailwind.config.js` |
| Typography | Inter variable (local `@font-face`, `frontend/public/fonts`); serif titles Lyon Text → Georgia; buttons `h-9 text-sm`, fields `h-10`, nav `h-8 text-sm`, sub-nav 13 px, project name `text-[15px]` | `frontend/styles/input.css:1-7,106`; `frontend/src/views/home.rs:351` |
| Shared classes | `.btn-primary/-secondary/-ghost/-danger/-icon`, `.card`, `.card-hover`, `.divider`, `.pill`, `.eyebrow`, `.doc-title`, `.section-title`, `.field`, `.label`, `.hint`, `.nav-*`, `.page-tabs`, `.progress-track`, `.progress-fill`, `.skeleton`, `.glass` | `frontend/styles/input.css:50-130` |
| Progress | `.progress-track` (`h-1.5 w-full rounded-full bg-hover`), `.progress-fill` (`bg-accent`, width transition), tone classes amber/green/red as **hard-coded hex** | `input.css:124-127,325-327` |
| Light/dark | Classic is light only. The Appearance page states it ("Classic always keeps its original light look"). | `frontend/src/views/appearance.rs:79,97` |
| Guard | Rust guard rejects palette classes in `.rs` files (it does not scan CSS) | `frontend/src/design_guard.rs:7-17` |

## 3. Existing Golden Gate architecture

- **Scope.** One scoped block at the end of `input.css` (lines 346–577), all under `html[data-design="golden-gate"]`:
  - light tokens: 357–392;
  - dark: 393–423;
  - Auto under `prefers-color-scheme`: 425–457;
  - system font stack: 460.
- **Shape overrides:**
  - capsule buttons: 464–473;
  - fields: 476–478;
  - 12 px radii on card, glass and dialog: 481;
  - pill: 504;
  - nav: 495–503;
  - desktop-style window ≥ 1024 px: 506–529;
  - design switch transition: 532–537;
  - print: 546–552;
  - map colours: 556–577.
- **Rust is design-agnostic.** No Rust code branches on the design, as `CLAUDE.md` requires.

## 4. Appearance settings implementation

| Item | Evidence |
|---|---|
| Pre-paint script sets `data-design`, `data-appearance`, `data-window` from localStorage `sm-appearance` | `frontend/index.html:12-22` |
| `apply()` sets the attributes, a 220 ms `data-switching` flag, and persists them; `current()` reads them | `frontend/src/services/appearance.rs:17-46` |
| Types | `shared/src/models.rs:79-100` |
| Stored per account | `users.appearance` JSON (`backend/src/entities/user.rs:22`; `m20261211_000020_appearance.rs`) |
| Endpoint | `PUT /api/auth/appearance` (`backend/src/auth.rs:517-524`) |
| Settings page | `frontend/src/views/appearance.rs:35-109`: design cards, Light/Dark/Auto (Golden Gate only), Full screen / Desktop-style window (Golden Gate, ≥ 1024 px) |

The reference screenshot `current-appearance.webp` matches this implementation. **Preserve it unchanged.** The proposal needs no new preference, except optional saved views and favorites. Those belong in a separate per-account store, not in `appearance`.

## 5. Shell and navigation

- **Shell and sidebar** (`frontend/src/main.rs`):
  - Shell at about line 847.
  - Sidebar `aside` (`md:flex`, `w-60` / folded `w-[72px]`) at about line 932.
  - Since 2026-12-09, the workspace switcher and `NavTree` scroll together inside one `flex-1 overflow-y-auto` region.
  - `nav_for` builds the page list per workspace; `nav_groups` groups it into collapsible categories (`NAV_CLOSED` is stored per device).
- **Phone layout:**
  - `MobileTopBar` (`md:hidden`, uses `.glass`);
  - `MobileDrawer` (dialog with focus trap);
  - a bottom bar of four items plus "More", via `MoreSheet`.
- **Missing:**
  - breadcrumbs (only the map drill-down has one, `frontend/src/components/estate_map.rs:139-165`);
  - a desktop top bar and header;
  - a shared page-header component (views write their own `h1`).
- **Current Construction pages:**
  - Overview and Dashboard (workforce);
  - Construction group: Issues, Schedule, History, Crew;
  - Shared services;
  - System & admin.

The reference sidebar (Overview, All projects, Daily updates, Schedule, Materials, Procurement, Alerts, Reports, then Management) maps onto this structure. See D4 in the integration audit for the naming conflicts. The reference's separate "Management" group corresponds to the existing "System & admin" and "Shared services" groups. Approvals, Personnel, Audit history and Settings reuse existing destinations.

## 6. Shared components

| Component | Location | Reuse for Construction Progress |
|---|---|---|
| `ProgressBar(value, tone, live)` (`role="progressbar"`, aria-valuenow/min/max) | `frontend/src/components/ui.rs:135-153` | Yes. Extend with an optional `planned` marker and an accessible name. |
| `PageTabs` (tablist, underline) | `ui.rs:20-38` | Category tabs (All / Construction / Renovation / Remediation) |
| `Pill` (tone → tag tokens) | `ui.rs:122`; `shared/src/labels.rs:18-26` | Status and health labels (text, not colour alone) |
| `Modal` (focus trap, Esc) | `ui.rs:156-196` | Guided setup steps, confirmations |
| `EmptyState`, `SkeletonPage`, `Spinner` | `ui.rs:199,215,230` | Empty, loading and retry states |
| `Icon` (about 85 inline SVG names, 24×24, stroke 1.75) | `ui.rs:41-120` | Navigation and row icons; add names in the same file if needed |
| `Segmented` | `frontend/src/views/workforce_extra.rs:25` | Density or view toggles (consider moving to `ui.rs`) |
| Disclosure | **Missing.** Hand-rolled `aria-expanded` in `financial_ledger.rs:452`, `infractions/detail.rs:185`, `maint/dashboard.rs:304`, `workforce_extra.rs:283` | Create one shared component |
| Data table | **Missing.** Views use raw `table` elements. | Bulk grid: a dedicated component with its own scroll region |

## 7. Responsive behaviour and accessibility

- **Breakpoints:**
  - `md` (768 px) switches between sidebar and drawer/bottom bar;
  - `lg` (1024 px) gives two-pane layouts (`frontend/src/views/staff/decision_pipeline.rs:238`) and the Golden Gate desktop window.
- **Current row:** the progress bar and percentage are hidden below `sm` (`home.rs:358`). The reference expects them on every row; on phones they should wrap under the name.
- **Already in place:**
  - focus rings (`input.css:43,89,102`; Golden Gate 3 px at 478);
  - global reduced-motion (`input.css:268-270,284,535-537`);
  - reduced transparency (539) and increased contrast (542).
- **Missing:**
  - a skip link;
  - an accessible name on progress bars;
  - a shared disclosure pattern.
- **Possible deviation from the "blur only over maps" rule:** blur is used on the Modal header (`ui.rs` around 160–170), the bottom bar (`main.rs` around 1004) and the mobile top bar `.glass` (`main.rs` around 1300). This predates the proposal; record it, and don't extend it.

## 8. Comparison with the reference design

| Reference element | Existing | Gap |
|---|---|---|
| Page title "Projects", breadcrumb "Workspace / Overview" | `h1` per view; no breadcrumbs | Breadcrumb component (Construction pages only at first) |
| Category tabs | `PageTabs` exists | Needs the `category` field (integration audit #2) |
| Row: name left, % right | Name + pill left, % right inside a `w-40` block | Move the % to the row's right edge; name only on line 1 |
| Thin full-width emerald bar | `.progress-track` is `h-1.5`, but the block is `w-40` | Full-width bar under the name; same track and fill classes |
| Generous row spacing, subtle dividers, no cards | `card divide-y` rows (`home.rs:346`) | A flat list without the card border (module class) |
| Planned marker (spec) | None | Absolutely positioned dashed tick inside the track |
| Secondary line: status, ETA, freshness (spec) | stream · zone · due | New content from the portfolio summary |
| Expandable row (spec) | Row is a `Link` to the project | A disclosure button plus a separate "Open project" link, so there's no nested interactive element |
| "Load more" / end of list | Not present | Pagination only if measured need (spec) |

## 9. Recommended Classic enhancement strategy

1. **No global token changes.** Classic's emerald accent, neutral surfaces and Inter type already match the reference. Changing `:root` would alter every Classic page and risk the "existing workflows unchanged" requirement.
2. **New module-level classes**, defined once with tokens only, in the main layer of `input.css`:
   - `.project-list` (no card border, `divide-y divide-line`);
   - `.project-row` (grid: name / % / bar / meta);
   - `.project-row-meta` (`text-xs text-muted`);
   - `.progress-planned` (dashed marker using `border-ink/40`).
   These classes are design-neutral: they render correctly in both designs because they use tokens.
3. **`ProgressBar` extension (backward-compatible):**
   - new optional props `planned: Option<u8>` and `label: Option<String>`;
   - add `aria-label`/`aria-valuetext` (for example "56% complete, planned 60%").
   Existing call sites are unchanged.
4. **Shared `Disclosure` component in `ui.rs`:**
   - a button with `aria-expanded` and `aria-controls` around a summary;
   - a region that is lazy-loaded on first open.
   Adopt it in the new rows first. Migrating the four hand-rolled uses is optional later work.
5. **Health and exceptions as text pills** (`Pill` with tones), never as bar colour, so physical progress stays emerald. The hard-coded hex tone classes (`input.css:325-327`) should not be used for the new rows.
6. **Golden Gate parity:** add only shape adjustments to the scoped block if the review finds any (for example the row radius or the system font weight). No Rust branching.

### Global vs module-specific

| Change | Scope |
|---|---|
| `ProgressBar` `planned` / `label` props; `Disclosure` component; skip link; breadcrumb component | Global, additive (both designs, no visual change to existing uses) |
| `.project-list`, `.project-row`, `.progress-planned`, category tabs, expanded panel layout, bulk grid | Construction Progress module only |
| Tokens, fonts, sidebar, appearance settings, window presentation | Unchanged |

## 10. Golden Gate isolation and preservation

- **New classes use tokens only.** Golden Gate's token values (system blue accent, dark mode) then apply automatically: the progress fill becomes the Golden Gate accent, exactly as `.progress-fill` does today.
- **Never modify shared classes in place.**
  - Do not change `.card`, `.pill`, `.progress-track` or `.nav-*`, which have no design scoping (`input.css:75-127`).
  - Add new classes instead.
- **Golden Gate shape changes** go only in the `html[data-design="golden-gate"]` block, as `CLAUDE.md` requires.
- **Regression coverage:**
  - Add every new route to `e2e/tests/36-design-system.spec.ts` (currently 57 routes). It checks both designs, Golden Gate light and dark, signature colours, console errors and layout shift.
  - Keep `design_guard.rs` passing: no palette classes in Rust.

## 11. Rendering and performance

- **Data:**
  - Render the list from one batched summary endpoint (integration audit #56).
  - Expanded details load per row on first open, keyed by project ID.
  - No per-row requests on first paint.
- **Live updates:**
  - The existing pattern is `DataScope` reloads over WebSocket (`frontend/src/services/live.rs:99`).
  - Use a dedicated Construction scope so other modules' changes don't reload the portfolio.
  - Preserve the expanded set and scroll position across reloads: keep the state in a signal keyed by project ID, not inside the row.
- **Size:** 30+ projects fit without virtualization (the spec says "only if measured need"). Measure with a spec modelled on `e2e/tests/47-maintenance-scale.spec.ts`: list p95 ≤ 300 ms, navigation median ≤ 100 ms.
- **Motion:** the width transition on `.progress-fill` already respects the global reduced-motion rule. Avoid animating row height on expand under `prefers-reduced-motion`.
- **Dioxus keys:** a `key` counts only on a template's first root, and must be a formatted string (`key: "{id}"`). This lesson is recorded from the IDM work.

## 12. UI integration risks

| Risk | Mitigation |
|---|---|
| Classic changes leaking into Golden Gate through shared classes | New classes only; spec 36 in both designs |
| Nested interactive elements (the row is a `Link` today) | Separate the disclosure button from the "Open project" link |
| Colour-only status | Text pills for health; bar always emerald / accent |
| Name collisions in the sidebar (Schedule, Alerts) | Resolve D4 before routing |
| Losing focus or scroll on live reload or design switch | Expanded state outside the row; stable keys |
| Phone layout: bar hidden below `sm` today | New row wraps the meta line; bar stays visible |
| Bulk grid width on phones | Its own horizontal scroll region (spec allows it) |
| Blur creep | Use `.glass` only over maps (`CLAUDE.md`) |

## 13. Required visual regression scenarios

Capture before and after, at 1440×900 and 390×844, in Classic, Golden Gate light and Golden Gate dark:

1. Construction Overview / Projects list: collapsed rows, a long name, 0%, 100% awaiting acceptance, on hold, completed.
2. An expanded row: last three, current + parallel count, next three, readiness, reporting status, actions.
3. Category tabs and filters with an empty result.
4. Daily update entry: single entry and the bulk grid.
5. Materials lookahead.
6. Settings → Appearance (unchanged).
7. Representative existing pages: Maintenance Dashboard, Work orders, Personnel, Infractions, Financial overview (unchanged).
8. Golden Gate desktop-style window at ≥ 1024 px.
9. Keyboard-only pass: Tab to the row, Enter/Space to expand, focus stays on the toggle, Esc closes the details.
10. Screen reader names: progress values, expanded/collapsed state.
11. Reduced motion and increased contrast.
12. Account switch: appearance and saved views don't leak between accounts.

The existing spec 36 provides the route sweep. Screenshots go to `data/design-verification` (not committed). No pixel-diff tooling exists (`toHaveScreenshot` is unused); comparisons are reviewed by eye.

## 14. Recommended implementation sequence (UI)

1. `ProgressBar` `planned` and `label` props, plus the `Disclosure` component, with unit-level render tests.
2. `.project-list` / `.project-row` / `.progress-planned` classes, using tokens only.
3. The Projects page (portfolio summary) with category tabs and filters; add its route to spec 36.
4. The expanded panel, wired to the real summary data. Sections whose data arrives in later batches show "Not available yet", never invented values.
5. Breadcrumbs and a skip link, global and additive.
6. Daily update and materials pages in later batches, following the same components.
7. Golden Gate review pass; adjust shapes in the scoped block only if needed.
