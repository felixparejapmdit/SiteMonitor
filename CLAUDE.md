# SiteMonitor: notes for developers and coding agents

Rust workspace: `backend` (Axum, SeaORM, PostgreSQL), `frontend` (Dioxus WebAssembly), `shared` (types and permissions). The README covers setup, builds and tests.

## Interface design (both designs, every page)

SiteMonitor has two interface designs, **SiteMonitor Classic** and **macOS Golden Gate**, chosen per person in Settings → Appearance. Every page must work in both without knowing which one is active. Full details: [docs/design-system/DESIGN_SYSTEM.md](docs/design-system/DESIGN_SYSTEM.md).

- Colour only through the tokens: `bg-page`, `bg-surface`, `bg-sidebar`, `bg-hover`, `text-ink`, `text-muted`, `border-line`, `bg-accent`, `text-accent-ink`, `bg-accent-soft`, `accent-accent`, `bg-tag-*` / `text-tag-*`. Don't use `bg-white`, `text-gray-*`, hex values or `[#…]` arbitrary colours for interface chrome. Paper previews, photos and map status colours are the only exceptions.
- Build with the shared classes and components: `.btn-primary`, `.btn-secondary`, `.btn-ghost`, `.btn-danger`, `.card`, `.field`, `.label`, `.hint`, `.pill`, `.glass`, `PageTabs`, `Modal`, `EmptyState`.
- Never branch on the design in Rust. A Golden Gate-specific shape goes in the scoped `html[data-design="golden-gate"]` block at the end of `frontend/styles/input.css`.
- Blur (`.glass`) only on controls floating over a map.
- A new route goes into the route list of `e2e/tests/36-design-system.spec.ts`, which checks every route in both designs. It also needs an arm in `for_route` in `frontend/src/components/tutorials.rs` (its Page guide, or `None` for print pages); the match has no catch-all, so the build fails until it has one.

## Accounts and data

- A fresh installation has no accounts: the first administrator is created on the first-time setup screen with the one-time code in `data/setup-code.txt`. Demo accounts exist only through `backend reset-sample` (tests and demos).
- Never run `backend reset`, `reset-sample` or the e2e suite against a database you want to keep. Use `scripts\scratch-windows.ps1` or separate `DATABASE_URL` / `PORT` / `UPLOAD_DIR` / `DATA_KEY_FILE` values.
- Never commit `data/`, `.env`, keys, dumps, backups or uploads.

## E2E testing policy (every change)

Keeps development fast and stops test and disk bloat. It applies to every task unless the owner says otherwise.

- **No full suite by default.** Never run the whole Playwright suite for a minor edit, styling tweak, wording change or single-feature adjustment. Run it only when the owner asks (a milestone gate or pre-merge check).
- **Verification ladder:**
  1. Type-check, lint and unit or logic tests for the touched code: `cargo check` (frontend: `--target wasm32-unknown-unknown`), `cargo test -p <crate> <filter>`.
  2. Only if a UI flow or end-to-end behaviour changed: write or update the one spec for that flow and run that spec once (`npx playwright test <spec-path> --reporter=line`, through the isolated runner on `sitemonitor_e2e`). A failure gets a fix and a rerun of the failing test only (`--grep`).
- No `--headed`, `--ui` or repeated confirmation passes in routine checks.
- Spec 36 sweeps every route in both designs and is slow. A new route still goes into its list (see above), but run it only when shared styles or the design system change, or when the owner asks.
- **Selectors:** give every new or changed interactive control a deterministic `data-testid` or an accessible label or role.
- **Artifacts:** traces and screenshots are kept only on failure and video is off (`e2e/playwright.config.ts`). `e2e/test-results/`, `e2e/playwright-report/` and `data/` are git-ignored. Delete generated artifacts after a run.
- **Report briefly:** which checks and specs ran, passed or failed, and any real issue found. No long logs.

## Execution and advisor workflow

Approved multi-phase work follows the [Accelerated Development Protocol](docs/development/ACCELERATED_DEVELOPMENT.md): one continuous cycle, targeted searches, incremental builds and focused tests. The full end-to-end suite runs only when the owner asks for it (see the E2E testing policy below). It never overrides the safety rules in this file.

Model routing is set in `.claude/settings.json` (`model`, `advisorModel`, `CLAUDE_CODE_SUBAGENT_MODEL`) and `.claude/agents/Explore.md`.

- **Sonnet (primary executor):** routine implementation, file edits, test runs and standard refactoring.
- **Opus (advisor, via the `advisor` tool):** consult it only at these points:
  - before starting a complex plan that spans several files or changes the architecture;
  - when an error persists after two failed fix attempts;
  - for a final audit of the diff and its logic before concluding a major task.
- **Haiku (subagents):** codebase discovery, dependency tracing and documentation lookups always go to a subagent on Haiku (the `Explore` agent, or `model: haiku`).
