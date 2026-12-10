# Accelerated Development Protocol — SiteMonitor

## Goal
Reduce elapsed development time and unnecessary token/tool consumption without reducing approved scope, security, accuracy, accessibility, reliability or acceptance coverage. No guaranteed speedup; measure before optimizing.

## Execution
One continuous cycle: targeted audit → contracts → implementation → integration → final validation. Treat phases as internal checkpoints, not approval sessions. Reuse prior verified findings, avoid repeated whole-repository scans, batch independent reads and edits, maintain one concise progress log. Resume from recorded checkpoint after context or usage interruption. Do not rewrite working modules or add speculative abstractions. Ask only for material blockers or decisions outside approved scope.

## Model and parallelism
Use efficient available models/moderate reasoning for routine CRUD and UI; reserve stronger reasoning for architecture, security, integrity and difficult debugging. Model selection depends on actual Claude configuration; do not assume automatic switching. Use zero to three subagents only when available and beneficial. Establish shared types, schema and API contracts first. Assign disjoint file ownership; main agent owns shared contracts and migration registration. Independent UI preparation, backend and test preparation may overlap; serialize dependent work. Avoid concurrent builds sharing locked target directories or competing for limited RAM. Measure coordination overhead; prefer sequential execution for small tasks.

## Build efficiency
Inspect actual scripts and toolchain. Preserve Cargo target and dependency caches, use cargo check with appropriate package/target/features, incremental builds and focused tests. Use supported Dioxus hot reload for compatible UI changes. Avoid cargo clean, repeated release builds, reinstalling dependencies and rebuilding unchanged Docker layers. Evaluate sccache/compatible linker only after profiling and owner approval for environment changes; verify cache compatibility and benefit. Do not blindly alter toolchain or build flags. Run production build at final gate. Avoid repeated unchanged failing commands; diagnose root cause first.

## Tests and quality
Run targeted tests alongside implementation and affected authorization/integration tests immediately after relevant changes. Run the complete regression suite (including the full E2E suite) only when the owner asks for it, at a milestone gate or pre-merge check; otherwise follow the E2E testing policy in CLAUDE.md (type-check and unit tests first, then only the one affected spec, once). Production build at final gate. Use scratch DB and synthetic fixtures. Do not weaken assertions, skip required coverage or hide failures. Validate backups, rollback, migration safety and existing role restrictions. Preserve financial accuracy. Measure page/API performance on representative environment and report p95, dataset and sample size; no invented results.

## Context and tools
Use focused searches and relevant file ranges; avoid redundant documentation and verbose intermediate reports. Load skills/MCP only when materially useful and available; no unnecessary installs. Keep confidential data local and out of logs, external tools and Git. Record material decisions and exact test evidence in progress log.

## Approval boundaries
Continue independently within approved scope. Stop for destructive or irreversible data operations, unresolved critical security/integrity issues, conflicting requirements, significant architecture changes or production access/deployment. Preserve dirty worktree. No automatic commit/push/deploy without authorization. Do not bypass sandbox or security permissions to save time.

## Reporting
Report actual elapsed/build/test durations where measurable, completed requirements, reused components, migrations, test commands/results, performance measurements, remaining blockers and rollback steps. Optimize measured bottlenecks in future work. This protocol does not override stricter existing project safety rules or approved acceptance criteria.
