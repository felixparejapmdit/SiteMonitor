# SiteMonitor — User Account and Authentication Audit

| | |
|---|---|
| Date | 4 December 2026 |
| Code audited | `main` at `60e070e` |
| Scope | Authentication, user accounts, authorization, database initialization, Git data handling |
| Method | Code reading, plus read-only schema queries on a local database. Nothing was changed, no account was signed in to, no data was reset. |

## Summary

The sign-in and session code is sound: Argon2id password hashes, random session tokens stored only as hashes, HttpOnly cookies, a check on every request, and an audit log for account changes. Git has never held a database, dump, key, backup or upload.

None of the planned first-run features exist yet. Every fresh installation is seeded with the same four fixed accounts. Outside production mode they are active and share the demo password that is in the source code. Before building the first-run administrator, fix the two account-control gaps: the "Add people" permission can create administrators, and backup packages carry accounts from one installation into another. See [Findings](#6-findings).

## 1. Architecture

**Stack.** One Rust workspace (version 1.0.0, edition 2021) with three crates:

| Crate | Role | Main libraries |
|---|---|---|
| `backend` | API server, scheduler, live updates | Axum 0.8, SeaORM 1.1 (sqlx, PostgreSQL), Tokio, tokio-cron-scheduler |
| `frontend` | Single-page web app, installable (PWA) | Dioxus 0.7.10 compiled to WebAssembly, gloo-net, Tailwind |
| `shared` | Types, roles and permissions used by both | serde, uuid, chrono |

**Runtime.** One server process serves everything: `/api` (REST), `/ws` (live updates), `/uploads` (photos and maps, sign-in required) and the web app with a service worker ([frontend/public/sw.js](frontend/public/sw.js)).

**Storage.**
- PostgreSQL 17. In development it is a portable install on port 54329. On the NAS it runs as a container (see [docker-compose.yml](docker-compose.yml)).
- Uploaded photos and map renders are files under `UPLOAD_DIR`.
- Personnel data is encrypted with AES-256-GCM. The key is a file or an environment variable, and never in the database or Git.

**Authentication dependencies.** Only `argon2` 0.5 (hashing and its OS random generator), `sha2` 0.10 (token hashes) and `base64`. There is no JWT, OAuth, external identity provider or cookie library.

**Relevant folders.**

| Path | Contents |
|---|---|
| [backend/src/auth.rs](backend/src/auth.rs) | Passwords, sessions, sign-in throttle, request guard, sign-in endpoints, demo-password bootstrap, CLI password recovery |
| [backend/src/main.rs](backend/src/main.rs) | Startup, CLI commands, production settings check |
| [backend/src/seed.rs](backend/src/seed.rs) | Seeded accounts, empty and sample estates, Clear data |
| [backend/src/state.rs](backend/src/state.rs) | `CurrentUser` extractor, `require` and zone checks |
| [backend/src/routes/users.rs](backend/src/routes/users.rs) | Create, edit, deactivate, password reset, access matrix |
| [backend/src/routes/mod.rs](backend/src/routes/mod.rs) | Public and protected route lists |
| [backend/src/services/package.rs](backend/src/services/package.rs) | Backup package export and restore (includes accounts) |
| [backend/src/migrations/](backend/src/migrations/) | Schema; accounts and sessions in `m20261116_000004_auth_and_access.rs`, usernames in `m20261120_000009_username.rs` |
| [shared/src/models.rs](shared/src/models.rs) | `UserRole`, `User` |
| [shared/src/access.rs](shared/src/access.rs) | `Permission`, role defaults, overrides, password rules |
| [frontend/src/main.rs](frontend/src/main.rs) | Session bootstrap, sign-out, navigation and page permission checks |
| [frontend/src/views/auth.rs](frontend/src/views/auth.rs) | Sign-in page, forced password change, account actions |
| [frontend/src/views/people.rs](frontend/src/views/people.rs) | People page (add, edit, deactivate, reset password) |
| [frontend/src/views/access.rs](frontend/src/views/access.rs) | Access matrix |
| [e2e/tests/helpers.ts](e2e/tests/helpers.ts) | Test sign-in helpers (depend on the seeded demo accounts) |

**Startup order** ([main.rs:139-162](backend/src/main.rs#L139-L162)):
1. Apply migrations.
2. Load the personnel key.
3. Upgrade and seal personnel records.
4. `seed_if_empty`: seed accounts and an empty estate when there are no users.
5. Classify records into the Construction and Maintenance workspaces.
6. `ensure_passwords`: in demo mode, give password-less accounts the demo password.
7. Start the scheduler, then serve on `0.0.0.0:PORT`.

**Environment variables** (values not shown):

| Variable | Purpose | Default |
|---|---|---|
| `DATABASE_URL` | PostgreSQL connection | Local development database (also in [.env.example](.env.example)) |
| `PORT` | HTTP port | 8737 |
| `STATIC_DIR` | Built web app | `target/dx/frontend/release/web/public` |
| `UPLOAD_DIR` | Photos and maps | `data/uploads` |
| `SITEMONITOR_DATA_KEY` / `DATA_KEY_FILE` | Personnel encryption key | Key file `data/keys/personnel.key`, created on first start |
| `SITEMONITOR_DEMO` | Lists demo accounts on the sign-in page; gives password-less accounts the demo password | Off |
| `SITEMONITOR_PRODUCTION` | Refuses demo mode and `reset-sample`; requires `DATABASE_URL` and an admin password | Off |
| `SITEMONITOR_ADMIN_PASSWORD` | First administrator's password in production (16+ characters) | None |
| `SITEMONITOR_SECURE_COOKIES` | Adds `Secure` to the session cookie | Off |
| `POSTGRES_PASSWORD`, `SITEMONITOR_IMAGE`, `SITEMONITOR_PORT`, `SITEMONITOR_BIND_IP`, `TZ` | NAS only ([.env.nas.example](.env.nas.example)) | Generated by the NAS deployment script |
| `SITEMONITOR_PG_BIN`, `SITEMONITOR_PG_DATA` | Windows start script only | User's tools folder |

## 2. Authentication

| Area | Current behaviour | Where |
|---|---|---|
| Sign-in page | Username and password, show-password toggle, "can't connect" banner, "Ask the Office Admin" for forgotten passwords. Demo accounts are listed only in demo mode. | [views/auth.rs:14](frontend/src/views/auth.rs#L14) |
| Public endpoints | `GET /api/health`, `GET /api/ready`, `GET /api/auth/options`, `POST /api/auth/login`, `POST /api/auth/logout`, `GET /api/auth/me` | [routes/mod.rs:36-42](backend/src/routes/mod.rs#L36-L42) |
| Protected endpoints | Every other `/api` route, plus `/uploads` and `/ws` | [routes/mod.rs:134](backend/src/routes/mod.rs#L134), [main.rs:183](backend/src/main.rs#L183), [state.rs:79](backend/src/state.rs#L79) |
| Password hashing | Argon2id with a fresh salt per password, run off the async workers. Unknown usernames still pay for one verification, so timing does not reveal which usernames exist. | [auth.rs:50-75](backend/src/auth.rs#L50-L75) |
| Password rules | 8 to 128 characters, not the username, not one repeated character. Checked by both server and browser. | [access.rs:298](shared/src/access.rs#L298) |
| Sessions | 32 random bytes, base64. Only the SHA-256 hash is stored, in `sessions`. The cookie `sm_session` is `HttpOnly; SameSite=Lax; Path=/`, plus `Secure` when enabled. API clients may send `Authorization: Bearer`. | [auth.rs:110-135](backend/src/auth.rs#L110-L135) |
| Lifetime | 14 days, extended (at most once an hour) while in use. No maximum lifetime. | [auth.rs:138-159](backend/src/auth.rs#L138-L159) |
| Request guard | Loads the user and permissions from the database on every request, so revoking access or deactivating someone takes effect immediately. Rejects inactive accounts. While a password change is pending, only `auth/me` and `auth/password` are allowed. | [auth.rs:218-233](backend/src/auth.rs#L218-L233) |
| Pages in the app | Before the session check finishes nothing shows; then the sign-in page, the forced password change, or the app. A 401 from any call returns to sign-in. People and Access are hidden from the menu and blocked on direct links without their permissions. | [main.rs:110-150](frontend/src/main.rs#L110-L150), [main.rs:453-457](frontend/src/main.rs#L453-L457), [main.rs:1078](frontend/src/main.rs#L1078), [main.rs:1182](frontend/src/main.rs#L1182) |
| Sign-out | Deletes the session row, clears the cookie, reloads the page. | [auth.rs:297](backend/src/auth.rs#L297), [main.rs:165](frontend/src/main.rs#L165) |
| Change own password | Needs the current password; signs out the person's other devices; audited. | [auth.rs:321](backend/src/auth.rs#L321) |
| Password reset | Admin-issued one-time password (for example `kite-7342-amber`). The person is signed out everywhere and must choose a new password. No self-service or email reset (accounts have no email). Command-line recovery: `backend set-password <username> <password>`, which also reactivates the account. | [users.rs:150](backend/src/routes/users.rs#L150), [auth.rs:380](backend/src/auth.rs#L380) |
| Activation and deactivation | `users.is_active`. Deactivating ends the person's sessions and is audited. Accounts cannot be deleted. | [users.rs:84-130](backend/src/routes/users.rs#L84-L130) |
| Sign-in throttle | 5 failures per username, then a 15-minute lockout. Held in memory. | [auth.rs:186-212](backend/src/auth.rs#L186-L212) |
| Session persistence in the browser | Cookie only; no token in browser storage. Offline changes wait in an encrypted IndexedDB queue and are sent only from the same person's session. | [services/offline_queue.rs](frontend/src/services/offline_queue.rs), [services/sync.rs:244](frontend/src/services/sync.rs#L244) |

## 3. Authorization

- **Roles** ([models.rs:21](shared/src/models.rs#L21)): `VipClient` (the owner), `OfficeAdmin`, `SiteMonitor`.
- **Permissions:** 43 permissions ([access.rs:100](shared/src/access.rs#L100)). Each role has defaults ([access.rs:217](shared/src/access.rs#L217)). A person's departures from those defaults are stored as `users.permission_overrides` (`{granted, revoked}`) and edited on the Access page.
  - The three administration permissions are "Add people & reset passwords" (`ManagePeople`), "Change access" (`ManageAccess`) and "Change estate settings" (`ManageSettings`). Only `OfficeAdmin` has them by default.
  - The 14 Maintenance permissions are off by default and never take effect for the owner.
- **Enforcement:**
  - Each handler calls `CurrentUser::require(permission)` ([state.rs:32](backend/src/state.rs#L32)).
  - Site Monitors are limited to their zones (`require_zone`).
  - Maintenance routes have an extra gate ([routes/mod.rs:133](backend/src/routes/mod.rs#L133)).
- **Safeguards:**
  - Nobody can deactivate themselves, change their own role, or remove their own "Change access".
  - At least one active person must keep "Change access" ([users.rs:134](backend/src/routes/users.rs#L134)).
  - Changing someone's role resets their permissions to that role's defaults.
- **Audit:** account creation, role changes, (de)activation, password changes and resets, and access changes are written to `access_audit`.

## 4. Database initialization and accounts

**Backend commands** ([main.rs:96-137](backend/src/main.rs#L96-L137)):

| Command | Effect on accounts | Effect on data |
|---|---|---|
| `backend` / `backend serve` | Seeds the four accounts only if `users` is empty | Seeds a blank map only if `users` is empty |
| `backend reset` | Drops and recreates the four accounts | **Drops every table.** All Construction, Maintenance and workforce data is lost. |
| `backend reset-sample` | Same as `reset` (refused in production) | Drops everything, loads the sample estate. Used by the e2e suite. |
| `backend set-password` | Sets one password, reactivates the account | None |
| Settings → Clear data | Accounts, settings and the access log are kept | Empties the estate, Maintenance and workforce tables, and deletes uploads |
| Settings → Load sample data | No new accounts | Replaces the estate with the sample |

**Seeded accounts** ([seed.rs:392-419](backend/src/seed.rs#L392-L419)): every installation gets the same four, with made-up names and `555` phone numbers.

| Username | Role | Outside production | Production (`SITEMONITOR_ADMIN_PASSWORD` set) |
|---|---|---|---|
| `victoria` | VipClient | Active, demo password, no forced change | Deactivated, no password |
| `marco` | OfficeAdmin | Active, demo password, no forced change | Active, admin password, must change at first sign-in |
| `jun` | SiteMonitor | Active, demo password, no forced change | Deactivated, no password |
| `ana` | SiteMonitor | Active, demo password, no forced change | Deactivated, no password |

**`users` table:**
- Columns: `id, name, role, phone, username, assigned_area_ids, is_active, password_hash, must_change_password, permission_overrides, last_sign_in_at, last_workspace`.
- `lower(username)` is unique.

**What references an account:**
- Foreign keys:
  - `sessions.user_id`: deleted with the account (`CASCADE`).
  - `access_audit.actor_id`, `access_audit.target_id` and `decision_alerts.reported_by`: set to empty (`SET NULL`).
  - `asset_transfer_logs.moved_by`, `manpower_ledger_entries.logged_by` and `site_photos.uploaded_by`: these **block** deletion (`NO ACTION`).
- About 40 more columns hold user IDs with no foreign key, almost all in the Maintenance tables (`created_by`, `recorded_by`, `actor`, `approved_by` and so on), plus `domain_changes.changed_by` and `domain_reviews.decided_by`. Deleting an account would leave these IDs dangling. The backup restore relinks them through `USER_REFS` ([package.rs:88](backend/src/services/package.rs#L88)).

## 5. Git and data handling

- [.gitignore](.gitignore) excludes:
  - `/data/`, all database and dump formats, backup and export formats (`*.bak`, `*.agwcz`, `*.smpkg`, `*backup*.json` and others), `uploads/` and `snapshots/`;
  - keys (`*.key`, `*.pem`, `keys/`), `.env` and `.env.*` (except the two example files), `/dist/` and local tooling.
- Git history (all branches) has never contained a database, dump, key, backup or upload file.
- Accounts and password hashes exist only in PostgreSQL. A clone carries no real accounts.
- The repository does contain the seed account names, the demo password constant (`DEMO_PASSWORD` in [auth.rs:38](backend/src/auth.rs#L38), repeated in [e2e/tests/helpers.ts:36](e2e/tests/helpers.ts#L36)) and the local development database URL. All are development values, not real credentials.
- The NAS deployment script generates the database password, admin password and data key on the deploying PC and writes them only to the NAS `.env` ([deploy-to-nas.py:289-291](deploy-to-nas.py#L289-L291)).
- Hygiene: `bash.exe.stackdump` is tracked, and `.vscode/` is not ignored.

## 6. Findings

| # | Severity | Finding | Evidence | Impact |
|---|---|---|---|---|
| 1 | High (non-production installs) | Fresh installs outside production mode get four active accounts sharing the demo password from the source code, with no forced change. The server listens on all network interfaces. | [seed.rs:401-411](backend/src/seed.rs#L401-L411), [auth.rs:38](backend/src/auth.rs#L38), [main.rs:196](backend/src/main.rs#L196) | Anyone on the same network can sign in as the Office Admin of any development or LAN installation that was not started in production mode. |
| 2 | Medium | "Add people & reset passwords" alone is enough to become a full administrator. That permission can create an Office Admin account, change any role to Office Admin, or reset the password of an account that has "Change access" and then sign in as it. Nothing compares the target's permissions with the actor's. | [users.rs:54](backend/src/routes/users.rs#L54), [users.rs:84](backend/src/routes/users.rs#L84), [users.rs:150](backend/src/routes/users.rs#L150) | Exploitable whenever someone holds that permission without "Change access", which the Access matrix allows. |
| 3 | Medium | Backup packages carry accounts between installations. The package contains every `users` row, including password hashes and permissions. On restore, accounts not matched locally by ID or username are inserted active, with their original passwords. | [package.rs:182](backend/src/services/package.rs#L182), [package.rs:216-241](backend/src/services/package.rs#L216-L241) | Restoring another installation's package adds its administrators, who can sign in. Conflicts with "each installation has its own accounts". |
| 4 | Medium | Clear data and Load sample data are not audited, and Clear data has no server-side confirmation. Package export and restore record the actor in the server log only. | [settings.rs:83-100](backend/src/routes/settings.rs#L83-L100) | A wipe of all estate and Maintenance data cannot be attributed to anyone. |
| 5 | Medium (shared devices) | Private photos and maps survive sign-out. The service worker caches `/uploads/` cache-first with no expiry and serves it without contacting the server. The server also marks uploads `private, max-age=31536000, immutable`. Sign-out clears neither cache. | [sw.js:31-43](frontend/public/sw.js#L31-L43), [main.rs:178-181](backend/src/main.rs#L178-L181), [main.rs:165](frontend/src/main.rs#L165) | The next person on the same browser can still open site photos and maps without a session. |
| 6 | Low | Spaces around passwords are handled inconsistently. Account creation and password change trim the password before hashing; sign-in and the current-password check do not. | [users.rs:61](backend/src/routes/users.rs#L61), [auth.rs:337](backend/src/auth.rs#L337), [auth.rs:277](backend/src/auth.rs#L277) | A first password pasted with a trailing space does not work as typed. |
| 7 | Low | `GET /api/users` has no permission check. Any signed-in person, the owner included, can list every account's phone, username, permissions and last sign-in. | [routes/mod.rs:152](backend/src/routes/mod.rs#L152) | Staff contact details and access levels exposed to the owner portal. |
| 8 | Low | The sign-in throttle is per username and in memory: it resets on restart, does not slow one password tried across many usernames, and lets anyone lock out a known username for 15 minutes. | [auth.rs:186-212](backend/src/auth.rs#L186-L212) | Weak protection against password spraying; easy nuisance lockouts. |
| 9 | Low | Expired sessions are never deleted, and active sessions have no maximum lifetime. | [auth.rs:138-171](backend/src/auth.rs#L138-L171) | The `sessions` table grows; a stolen session token can live for as long as it keeps being used. |
| 10 | Low | The session cookie is `Secure` only when `SITEMONITOR_SECURE_COOKIES=1`. The NAS template ships with it off until HTTPS is configured. | [auth.rs:44](backend/src/auth.rs#L44), [docker-compose.yml:40](docker-compose.yml#L40) | Session tokens travel over plain HTTP until HTTPS is set up. |

## 7. Readiness for the planned features

| Planned feature | Current state | Gap |
|---|---|---|
| The first user created on a fresh installation becomes the initial administrator | Not present. Seeding creates four fixed accounts as soon as `users` is empty. The sign-in page has no first-run mode. | A first-run state (no accounts, no seeding), a setup screen and endpoint, and a rule for production installs that currently rely on `SITEMONITOR_ADMIN_PASSWORD`. |
| The initial administrator creates more administrators and users on the People page | Already supported: the role list includes Office Admin, with a first password that must be changed at first sign-in. | Finding 2 must be closed first, so only administrators can create or promote administrators. |
| Account management similar to Windows and macOS | Partly: roles map to standard and administrator accounts; forced change, admin reset, deactivation and last-admin protection exist. | No first-run setup and no account deletion (deactivation only, which suits the many untracked references in section 4). |
| Existing roles, permissions and workflows preserved | Roles, defaults and overrides are self-contained in [access.rs](shared/src/access.rs). | The first administrator should be an `OfficeAdmin` with role defaults, so nothing else changes. |
| Development accounts can be reset safely to test first-run | No safe path: `backend reset` drops all data, and deleting accounts is blocked by three foreign keys and would orphan about 40 Maintenance references. | Test first-run on a separate scratch database (`DATABASE_URL`, `PORT`, `UPLOAD_DIR`, `DATA_KEY_FILE` pointed elsewhere), as the e2e suite already does. Do not reset accounts in a database that holds real data. |
| Real accounts and credentials never pushed to GitHub | Already true (section 5). | None. Keep the demo password confined to demo and test paths. |
| Each installation has its own accounts and administrator | True for storage; not for credentials (findings 1 and 3). | Remove shared default credentials from non-demo installs; decide whether restore may import accounts. |
| Another developer can test first-run setup independently | Not possible: an empty database is seeded immediately. | A first-run path that a fresh database reaches. `reset-sample` must keep creating the four demo accounts, because the e2e helpers sign in with them in demo mode ([helpers.ts:36-72](e2e/tests/helpers.ts#L36-L72)). |
| Construction and Maintenance data unaffected | Accounts are separate from estate data. Clear data keeps accounts; restore relinks user IDs across about 40 columns. | Account work must never go through `backend reset` or `Migrator::fresh`. |

## 8. Not covered

- Whether existing accounts on any installation still use the demo password. Checking requires signing in as them; do it from the sign-in page.
- The permission and zone checks inside each Maintenance handler. e2e specs 30 to 34 cover these.
- The WebSocket's per-message scoping, and a penetration test of the running server.
