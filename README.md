# SiteMonitor

A Progressive Web App for running construction, maintenance, equipment and the workforce across a large private estate.

- **The Showcase (estate owner):** a calm, document-style portal with an interactive estate map, decisions to approve, photo notes ("tap a spot, leave a note"), Quiet Days and handover sign-offs.
- **The Engine (office admin and site monitors):** a fast field tool for daily crew allocation, equipment moves and breakdown reports, phase-by-phase progress with 16:9 proof photos, and a review queue that turns field reports into owner decisions. It keeps working without signal.
- **Workforce (merged from Service 5 DB):** assignments, personnel, project groups, visitations, overnight duty, overtime, signatories, ID cards and job orders, attendance, update forms, history and dependability, and an optional clinic ledger.

Everything is Rust: an **Axum + SeaORM + PostgreSQL** backend and a **Dioxus 0.7 WebAssembly** frontend, sharing one `shared` crate of domain models.

---

## Contents

1. [Quick start](#quick-start)
2. [What you need](#what-you-need)
3. [One-time database setup](#one-time-database-setup)
4. [Build](#build)
5. [Start, stop and update](#start-stop-and-update)
6. [Sign in](#sign-in)
7. [Data: empty, sample, clear](#data-empty-sample-clear)
8. [Using it on phones and tablets](#using-it-on-phones-and-tablets)
9. [Configuration](#configuration)
10. [Before real use](#before-real-use)
11. [Access and modules](#access-and-modules)
12. [Appearance (two designs)](#appearance-two-designs)
13. [Printing](#printing)
14. [Data privacy and backups](#data-privacy-and-backups)
15. [Tests](#tests)
16. [Automations](#automations)
17. [Troubleshooting](#troubleshooting)
18. [Project layout](#project-layout)
19. [NAS deployment](#nas-deployment)

---

## Quick start

Once the [requirements](#what-you-need) and the [database](#one-time-database-setup) are in place:

**Windows**

```powershell
node scripts/build.mjs
powershell -ExecutionPolicy Bypass -File scripts/start-windows.ps1
```

**macOS / Linux**

```bash
node scripts/build.mjs
cargo run -p backend --release
```

Open **http://localhost:8737**, create the first Office Admin on the setup screen (see [First-time setup](#first-time-setup)), and go to **Settings → Estate data → Load sample data** if you want something to look at.

| What | Address / port |
| --- | --- |
| App (UI, REST API `/api`, WebSocket `/ws`) | http://localhost:**8737** |
| PostgreSQL (development) | localhost:**54329** |

---

## What you need

| Tool | Version | Install |
| --- | --- | --- |
| Rust | stable | https://rustup.rs |
| WASM target | — | `rustup target add wasm32-unknown-unknown` |
| Dioxus CLI | 0.7.10 | `cargo install dioxus-cli@0.7.10 --locked` |
| Node.js | 18 or newer | https://nodejs.org (used for Tailwind CSS and the tests) |
| PostgreSQL | 14 or newer | see below |

Works on Windows, macOS and Linux. TLS uses `rustls`, so there is no OpenSSL dependency.

Check the tools:

```bash
cargo --version && dx --version && node --version
```

---

## One-time database setup

SiteMonitor needs a PostgreSQL database named `sitemonitor`, owned by a role `sitemonitor` with a password you choose (keep it in `.env`, never in the repository), on port **54329**. Any PostgreSQL works; the app creates its tables itself on first start. (To use another address, set `DATABASE_URL`, see [Configuration](#configuration).)

### Windows (portable PostgreSQL, what the start script expects)

1. Download the PostgreSQL **zip archive** (binaries) for Windows from https://www.enterprisedb.com/download-postgresql-binaries and unzip it so that `pg_ctl.exe` is at `%USERPROFILE%\tools\pgsql\bin\pg_ctl.exe`.
2. Create the data folder and the database (PowerShell):

   ```powershell
   $pg = "$env:USERPROFILE\tools\pgsql\bin"
   & "$pg\initdb.exe" -D "$env:USERPROFILE\tools\sitemonitor-pgdata" -U postgres -A trust -E UTF8
   & "$pg\pg_ctl.exe" -D "$env:USERPROFILE\tools\sitemonitor-pgdata" -o "-p 54329" -l "$env:USERPROFILE\tools\sitemonitor-pg.log" start
   & "$pg\psql.exe" -p 54329 -U postgres -c "CREATE ROLE sitemonitor LOGIN PASSWORD 'change-me';"
   & "$pg\psql.exe" -p 54329 -U postgres -c "CREATE DATABASE sitemonitor OWNER sitemonitor;"
   ```

3. Make the port permanent: open `%USERPROFILE%\tools\sitemonitor-pgdata\postgresql.conf` and set `port = 54329`.

The start script (`scripts/start-windows.ps1`) starts this PostgreSQL for you whenever it is not running. If your PostgreSQL lives elsewhere, set `SITEMONITOR_PG_BIN` (the `bin` folder) and `SITEMONITOR_PG_DATA` (the data folder) before running it.

### macOS (Homebrew)

```bash
brew install postgresql@16
brew services start postgresql@16           # runs on 5432 by default
psql postgres -c "CREATE ROLE sitemonitor LOGIN PASSWORD 'change-me';"
psql postgres -c "CREATE DATABASE sitemonitor OWNER sitemonitor;"
export DATABASE_URL=postgres://sitemonitor:change-me@localhost:5432/sitemonitor
```

### Linux (Debian / Ubuntu)

```bash
sudo apt install postgresql
sudo -u postgres psql -c "CREATE ROLE sitemonitor LOGIN PASSWORD 'change-me';"
sudo -u postgres psql -c "CREATE DATABASE sitemonitor OWNER sitemonitor;"
export DATABASE_URL=postgres://sitemonitor:change-me@localhost:5432/sitemonitor
```

Tip: put `DATABASE_URL` (and any other setting) in a `.env` file in the project folder instead of exporting it each time; copy `.env.example` to start.

---

## Build

```bash
node scripts/build.mjs
```

This runs three steps: Tailwind CSS → the Dioxus WebAssembly bundle → the release backend. The first build takes several minutes; later ones are much faster.

| Option | Use when |
| --- | --- |
| `node scripts/build.mjs --skip-backend` | you only changed the frontend (`frontend/`) |
| `node scripts/build.mjs --skip-frontend` | you only changed the backend (`backend/`, `shared/`) |

On Windows, **stop the running app before building the backend** (the running `backend.exe` locks the file):

```powershell
Get-Process backend -ErrorAction SilentlyContinue | Stop-Process -Force
```

---

## Start, stop and update

### Start

**Windows** (starts PostgreSQL if needed, then the app, both in the background):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/start-windows.ps1
```

If the app was never built, the script builds it first. Logs go to `data\backend.log` and `data\backend.err.log`.

**macOS / Linux** (in a terminal; `Ctrl+C` stops it):

```bash
cargo run -p backend --release
```

The app runs in **live mode** (the sign-in page does not list any accounts). Add `SITEMONITOR_DEMO=1` in front of the command, or set it before the Windows start script, for demo mode, which lists the accounts on the sign-in page; the end-to-end tests need it.

On every start the app applies database migrations, creates the sign-in accounts on a brand-new database, and encrypts any personnel data that is not yet encrypted.

### Check it is running

```bash
curl http://localhost:8737/api/health      # {"ok":true,...}
```

### Stop

**Windows**

```powershell
Get-Process backend -ErrorAction SilentlyContinue | Stop-Process -Force
& "$env:USERPROFILE\tools\pgsql\bin\pg_ctl.exe" -D "$env:USERPROFILE\tools\sitemonitor-pgdata" stop   # optional: stop PostgreSQL too
```

**macOS / Linux:** `Ctrl+C` in the terminal running the app.

### Update to the latest version

```bash
git pull
node scripts/build.mjs          # stop the app first on Windows
```

Then start it again. Database changes are applied automatically on start. After an update, browsers pick up the new version on their next load; if a page looks stale, reload it once.

---

## Sign in

People sign in with a **username** and password. Usernames are 3 to 40 letters, digits, dots, dashes or underscores; passwords need at least 8 characters and can't start or end with a space.

### First-time setup

A new installation has **no accounts**. The first time you open it, SiteMonitor shows **Set up SiteMonitor** instead of the sign-in page, and you create the first Office Admin: your name, a username and a password.

The screen also asks for a **one-time setup code**, which proves you are the person installing it. The server writes the code to `setup-code.txt` beside the uploads folder (`data/setup-code.txt` by default). The server window and log show where the file is, never the code itself. The code works once and lasts an hour; opening the setup screen after that writes a new one. After setup the file is deleted, and the setup screen never comes back, not even after a restart or if accounts are later removed.

- In production (`SITEMONITOR_PRODUCTION=1`), setup is accepted only over HTTPS, as reported by a trusted reverse proxy (`X-Forwarded-Proto: https`; see `SITEMONITOR_TRUSTED_PROXIES` under [Configuration](#configuration)) (corrected in the completion round).
- Each installation creates its own administrator. Accounts and passwords live only in that installation's database, never in Git, so a fresh clone or pull brings no accounts with it.
- Installations that already have accounts are not affected: they count as set up when they update.

Then add everyone else on **People**.

### Accounts and passwords

- Passwords are stored as Argon2 hashes. Sessions are server-side and last 14 days from last use. Browsers get an HttpOnly, SameSite=Lax cookie; API clients can send `Authorization: Bearer <token>` from the sign-in response.
- Under decision D-18, a request that reaches SiteMonitor over HTTPS through a trusted reverse proxy (`X-Forwarded-Proto: https`, see `SITEMONITOR_TRUSTED_PROXIES` under [Configuration](#configuration)) gets a `Secure` cookie and HSTS (`max-age=15552000`, 180 days) automatically. Plain HTTP gets neither. `SITEMONITOR_SECURE_COOKIES=1` makes every cookie `Secure`. Browsers then drop the cookie over plain `http://` (except on `localhost`), so signing in at a plain network address stops working (corrected in the completion round).
- Wrong passwords pause sign-in for 15 minutes (D-22):
  - 5 misses for one username from one address lock that username from that address only;
  - 20 misses for one username, from any addresses, lock the account everywhere;
  - 30 misses from one address, for any usernames, lock that address. This never applies to the server's own machine.

  The right password clears that address's misses for that username. The counts are kept in memory, so a restart clears them (corrected in the completion round).
- A new role, deactivation, a new or removed worker link, or a password reset signs the person out everywhere. Changing your own password signs out your other devices. A change to someone's role, zones, active state, link or permissions also closes their live connections, which reopen under the new access. An open tab whose session has ended reloads to the sign-in page (D-38).
- The Office Admin adds people, other Office Admins included, with a first password, and can reset a password from **People**. Either way, the person must choose their own password at their next sign-in, and a reset signs them out everywhere.
- Only someone with **Change access** can add, promote, reset or switch off an administrator, or anyone with more access than they have. Someone who only has **Add people & reset passwords** manages ordinary staff within their own access.
- At least one active person always keeps **Add people & reset passwords**, **Change access** and **Change estate settings**; SiteMonitor refuses the change that would remove the last one.
- Locked out? Set a new password from the command line:

  ```bash
  cargo run -p backend --release -- set-password <username> <new password>
  ```

---

## Data: empty, sample, clear

A fresh install starts **empty**: no accounts until [first-time setup](#first-time-setup), a blank map and no workforce.

In the app, as the Office Admin, **Settings → Estate data**:

- **Load sample data** fills every module at once: the estate (map, zones, projects, photos, equipment, schedule, decisions) and a linked workforce (people, project groups tied to the sample jobs, duty rosters, attendance, overtime, visitations, signatories, pick lists and clinic records). A snapshot of the previous workforce is kept first.
- **Clear data** empties every module again (estate and workforce, including snapshots), keeping the sign-in accounts and settings.

Both ask you to type a confirmation word first (**SAMPLE** or **CLEAR**). The server checks the confirmation too, under decision D-28. The request must say `{"confirm":"sample-data"}` or `{"confirm":"clear-data"}`; without it the answer is 400 and nothing changes. In production (`SITEMONITOR_PRODUCTION=1`), each first saves an encrypted safety copy of the whole installation in `data/backups/`. If that copy cannot be saved, the action is refused; see [Data privacy and backups](#data-privacy-and-backups).

From the command line (stop the app first; **this replaces everything, sign-in accounts included**). Never run these against a database you want to keep:

```bash
cargo run -p backend --release -- reset          # empty, like a fresh install: no accounts, first-time setup opens
cargo run -p backend --release -- reset-sample   # the sample estate plus four demo accounts (demos and the tests)
```

`reset-sample` is refused in production. Its demo accounts share the password `SiteMonitor-demo`: `victoria` (owner), `marco` (Office Admin), `jun` and `ana` (Site Monitors). In demo mode (`SITEMONITOR_DEMO=1`) the sign-in page lists them. Normal start-up never creates them.

### Try first-time setup without touching your data (Windows)

`scripts\scratch-windows.ps1` runs a second, disposable SiteMonitor next to yours. It has its own database (`sitemonitor_scratch`), port (**8739**), uploads, encryption key and setup code, all under `data\scratch\`, which is never committed. Your normal database, `data\uploads` and `data\keys` are never touched. It needs the PostgreSQL from [One-time database setup](#one-time-database-setup) and a current build.

```powershell
git pull
node scripts\build.mjs                                                        # stop SiteMonitor first on Windows
powershell -ExecutionPolicy Bypass -File scripts\scratch-windows.ps1          # creates and starts the scratch copy
Get-Content data\scratch\setup-code.txt                                       # the one-time setup code
# open http://localhost:8739 and create the first administrator yourself
powershell -ExecutionPolicy Bypass -File scripts\scratch-windows.ps1 -Stop    # stop it
powershell -ExecutionPolicy Bypass -File scripts\scratch-windows.ps1 -Recreate  # wipe it and start over (type RECREATE)
```

Nothing creates an account for you. Each developer who runs it gets an independent installation with their own first administrator. `-Recreate` refuses to run with `SITEMONITOR_PRODUCTION` set, and only drops a `sitemonitor_scratch` database that this script created and marked. The script stops with a message if the build is older than the source.

Other command-line tools:

```bash
cargo run -p backend --release -- audit-data     # applies pending migrations, then counts data readable without the key
cargo run -p backend --release -- verify-key     # read-only: does this key open every sealed value?
cargo run -p backend --release -- new-key        # only when the key is lost for good: writes a new one (refused while one exists)
cargo run -p backend --release -- seed-scale     # tests only: Service 5-sized maintenance records in an _e2e database
cargo run -p backend --release -- parity-check path/to/service5.db   # is every record and field of that file held here?
```

- `audit-data` prints one JSON line of counts: the workforce, profile change requests and kept write replies. Every `_plain` count should be 0. A second line lists stored enum values the server cannot read; it should say `none`. The command applies any pending migrations first, so it is not read-only (corrected in the completion round).
- `verify-key` checks a key against a database without changing anything. It runs no migrations, opens a read-only transaction and never creates a key. It reads `SITEMONITOR_DATA_KEY` if set, otherwise `DATA_KEY_FILE`, and prints opened, failed and plain counts for `workers.profile`, `profile_change_requests.data` and `idempotency_keys.body`. It exits with an error if any sealed value fails to open. Use it in a restore drill (see [Data privacy and backups](#data-privacy-and-backups)).
- `new-key` writes a new personnel key to `DATA_KEY_FILE`, and only when that file doesn't exist and `SITEMONITOR_DATA_KEY` is not set. Use it only when the key is lost for good and no copy of it exists: personnel data, workforce snapshots and packages sealed with the old key stay unreadable. The server never makes a new key on its own for a database that holds accounts (see [Data privacy and backups](#data-privacy-and-backups)).
- `seed-scale` adds synthetic maintenance records at Service 5 scale: 2,523 work orders, 7,571 PM tasks, 916 equipment records and 3,154 concerns. It runs once, after `reset-sample` and Load sample data, and refuses a database that already has work orders. It runs only on a database whose name ends in `_e2e`, and production refuses it.

Bringing in real Service 5 data: **Settings → Restore DB → Import a workforce backup** accepts any Service 5 JSON backup (any version), its encrypted `.agwcz` backups, and its `service5.db` file (close Service 5 first). A snapshot is taken first, so an import can be undone in **Settings → Daily Snapshot**. Afterwards, `parity-check` compares the file with the database, collection by collection and field by field, and ends with `PARITY OK` when nothing was dropped or changed (it prints names and counts only, never personal details). Service 5's per-device screen state (dismissed dashboard alerts) and its sync bookkeeping (`sync_audit_log`) are not imported.

Every Service 5 backup generation restores: v1 (a bare list of workers), v2 (camelCase stores such as `workersData`), v3 (string versions, the old vaccine shape), v4 (with `syncMetadata`), v11 and `service5.db` (the `wc_` storage keys), its daily snapshot files, and encrypted `.agwcz` backups (with their passphrase).

**Merge review.** Importing without "Replace everything" first shows Service 5's differential review: where the file came from, how many people and attendance entries it adds, how many sections are newer, and any true collisions (the same section changed here and in the file within a minute). For each collision choose keep local, accept incoming (the default) or smart merge, or set them all at once. People are then merged section by section (personal, assignment, health), newest first, with attendance and assignment histories combined, never shortened. A snapshot is taken first; **Download checkpoint** also saves an encrypted copy.

Backups and database files stay on each PC: `data/`, `*.dump`, `*.db`, `*.agwcz`, `*.smpkg` and keys are git-ignored and never committed.

---

## Using it on phones and tablets

- On the same network, open `http://<this computer's IP address>:8737` (find the IP with `ipconfig` on Windows or `ipconfig getifaddr en0` on macOS). Allow port 8737 through the firewall if asked.
- Phones get a bottom bar (four pages + **More**) and a menu button that opens the full sidebar. Add the app to the home screen from the browser menu to use it like an app; it keeps working offline and sends saved changes when the signal returns.
- **Use HTTPS for phones in real use.** Browsers only allow the offline queue's encryption over HTTPS (or on `localhost`); on a plain `http://` network address, changes saved offline are kept unencrypted on the phone. Put SiteMonitor behind a reverse proxy with a certificate (for example Caddy or nginx) that passes `X-Forwarded-Proto: https` and `X-Forwarded-For`. Requests that arrive over HTTPS then get `Secure` cookies and HSTS on their own. A proxy on this computer is trusted by default; for a proxy on another computer, list its address in `SITEMONITOR_TRUSTED_PROXIES` (corrected in the completion round).

---

## Configuration

Settings are read from environment variables or a `.env` file in the project folder (copy `.env.example` for local development). A variable already set in the environment wins over the same name in `.env`. Production mode requires an explicit database connection. There is no administrator bootstrap password: the first administrator is created on the [first-time setup](#first-time-setup) screen, and a leftover `SITEMONITOR_ADMIN_PASSWORD` is ignored with a warning (corrected in the completion round). The NAS wizard generates its private configuration separately.

| Variable | Default | What it does |
| --- | --- | --- |
| `DATABASE_URL` | `postgres://sitemonitor:change-me@localhost:54329/sitemonitor` | Where the database is |
| `PORT` | `8737` | The port the app listens on |
| `STATIC_DIR` | `target/dx/frontend/release/web/public` | The built web app |
| `UPLOAD_DIR` | `data/uploads` | Uploaded photos and map renders |
| `DATA_KEY_FILE` | `data/keys/personnel.key` | The personnel encryption key. Created on first start only while the database holds no account; after that, a missing key stops start-up |
| `SITEMONITOR_DATA_KEY` | — | The key itself (64 hex characters); used instead of the key file |
| `SITEMONITOR_DEMO` | off | `1` lists the accounts on the sign-in page (demo mode; the tests need it) |
| `SITEMONITOR_PRODUCTION` | off | `1` for a real installation: refuses demo mode, `reset-sample` and `seed-scale`, requires `DATABASE_URL`, accepts first-time setup only over HTTPS, and saves a safety copy before Clear data and Load sample data (corrected in the completion round) |
| `SITEMONITOR_SECURE_COOKIES` | off | `1` makes every cookie `Secure`, even over plain HTTP, so signing in over plain `http://` stops working. Not needed behind an HTTPS proxy: under decision D-18, requests that arrive over HTTPS get `Secure` cookies anyway (corrected in the completion round) |
| `SITEMONITOR_TRUSTED_PROXIES` | loopback only | Comma-separated addresses or CIDR ranges of reverse proxies whose `X-Forwarded-For` (last entry) and `X-Forwarded-Proto` are believed. Unset or empty: only a proxy on this machine. The NAS templates set `127.0.0.0/8,172.16.0.0/12` (the Docker bridge) |
| `SITEMONITOR_ALLOWED_ORIGINS` | — | Comma-separated extra origins, written like `https://name:port`, whose pages may make changes. A browser's POST, PUT, PATCH or DELETE is refused with 403 when its `Origin` names a site other than the `Host` or `X-Forwarded-Host` it was sent to, or when the browser marks it cross-site. Requests without an `Origin` (scripts, API clients) pass (D-21) |
| `RUST_LOG` | `backend=info,tower_http=warn` | Log detail |
| `SITEMONITOR_PG_BIN`, `SITEMONITOR_PG_DATA` | `%USERPROFILE%\tools\pgsql\bin`, `%USERPROFILE%\tools\sitemonitor-pgdata` | Where the Windows start script finds PostgreSQL |

---

## Before real use

1. Keep demo mode off (the default): don't set `SITEMONITOR_DEMO=1`.
2. Create the first Office Admin on the [first-time setup](#first-time-setup) screen, then add your people on **People**.
3. **Back up the personnel key** `data/keys/personnel.key` somewhere safe and private (not Git). Without it, personnel data cannot be read.
4. Use a strong database password and keep it only in `.env` (`DATABASE_URL`).
5. Serve it over HTTPS through a reverse proxy that passes `X-Forwarded-Proto: https`. Cookies are then `Secure` and HSTS is on. If the proxy runs on another computer, list it in `SITEMONITOR_TRUSTED_PROXIES` (corrected in the completion round).
6. Keep regular backups: **Settings → Backup DB → Download encrypted package**.

---

## Access and modules

**Access** (Office Admin) is a matrix of 52 permissions × people (Phase 07 added "Financial workspace"; Phase 10 added the two Residential permissions; Phase 11 added "Do Residential work" and "Handle Residential alerts"; Phase 13A added the three Financial record permissions, group "Financial": "See Financial records", "Record Financial work" and "Approve Financial decisions"). Everyone starts with their role's defaults. The admin can add or remove single permissions for one person, review the changes, and save. Every change is logged, the server checks the matrix on every action, nobody can remove their own "Change access", and at least one active person always keeps it.

**Financial records (Phase 13A, no pages yet).** The three Financial permissions are off for every role, Office Admin included, and each also needs **Financial workspace** with the Workspaces switch on. A VIP may be given "See Financial records" only: "Record Financial work" and "Approve Financial decisions" are refused for a VIP even when ticked, and a Maytungkulin gets none. Money is kept in whole centavos (no floating point): amounts are rounded half away from zero only when typed or imported, and sums are exact. The server reads the BMP V3.3 backup with `backend import-financial <file>` (a dry run that writes nothing) or `POST /api/financial/import`; `--commit` (or `?commit=true`) needs "Approve Financial decisions" and `--approved-sha256 <the file's own hash>` until a real V3.3 export is registered. Only version 3.3 is accepted, nothing is deleted or overwritten, and a second import of the same file changes nothing. Whatever cannot be read becomes a review item (`GET /api/financial/review`, settled with a reason by `POST /api/financial/review/{id}/resolve`) and the exact text of every record is kept sealed. `GET /api/financial/projects` and `.../projects/{id}/totals` give the list and a project's budget, committed, paid, pending, income and cash. `backend reset-sample` loads the synthetic BMP demo project (`backend/tests/fixtures/bmp_v33_synthetic.json`).

The modules merged from Service 5 DB each have their own permission (group "Workforce"; D-05 keeps "Service 5" for the app's name only): Assignments, personnel & project groups; Workforce reports; Overnight duty; Overtime; Visitations; Signatories; Print centre; Approve job orders (Office Admins by default; anyone else who prints job orders asks first); Backup, restore & snapshots; and Clinic ledger. A page or tab only shows for people who hold its permission, and the server checks the same permission.

Personnel forms include **Deployable to jobsites**. Unchecking it reveals an assignment selector using the estate's zones and sub-zones. **Areas & zones**, personnel work areas, project groups and crew assignment suggestions share the Map Studio hierarchy; saved zone references follow renames and moves. Existing imported area names can be linked on **Areas & zones**. Deployment fields remain encrypted, and the database/profile upgrade runs automatically when the updated backend starts.

The estate map and Map Studio preserve uploaded image proportions, support mouse-wheel zoom and drag panning, and provide a reset-view button. The dashboard's **Tonight's Duty Roster** uses two columns on wider screens and one on phones.

The **Clinic module is switched off** for everyone by default (**Access → Modules**). While it is off nobody has clinic access, whatever their permissions say, and the Clinic ledger page is hidden; its code, routes and records are kept, and each person's clinic permission is preserved. **Access → Modules → Switch on** brings it all back.

---

## Appearance (two designs)

Everyone can open **Settings → Appearance** and choose, for their own account only:

- **Interface design:** **SiteMonitor Classic** (the original look; the default for everyone) or **macOS Golden Gate** (system colours and type, capsule controls, a flush sidebar).
- **Color appearance:** Light, Dark or Auto (follows the device). Golden Gate only; Classic always keeps its original light look.
- **Window presentation:** the full screen, or (Golden Gate on screens at least 1,024 px wide) a desktop-style window.

A choice shows at once on every page: nothing reloads, nothing typed is lost, and no data is requested again. It follows the account to other devices and never changes anyone else's look. People without "Change estate settings" see only the Appearance tab in Settings.

Developers: every page must use the shared colour tokens and classes so both designs apply. See [docs/design-system/DESIGN_SYSTEM.md](docs/design-system/DESIGN_SYSTEM.md) and [CLAUDE.md](CLAUDE.md).

---

## Printing

Every printout from the workforce pages is Service 5's own: the same template, title, paper size, margins, tables, signatory lines, fonts and print CSS. The templates are copied verbatim from `../01_Rust_WC_DB/js` into `frontend/public/print/s5print.js`, together with Service 5's `print.css` (`s5print.css`), and fed SiteMonitor's records, which are stored in Service 5's own shape. They print the way Service 5 does: some in a new tab with its own Print button, the rest through a hidden frame straight to the print dialog.

| Where | Prints |
|---|---|
| Assignments → **Generate Forms** (ticked people), Operations → **Print**, Encoder print buttons, Org Chart → **Print Job Orders** | Job orders, 4 per folio page: all workers, by project group or by signatory, for a chosen date (tomorrow by default), with Service 5's eligibility banner. The slips can be edited on screen before **Print now**. |
| Assignments / Personnel → **Print Reports** | Volunteer & Family Roster; List & Attendance Generator; Records Update Forms; Personnel Directory by Trade, by Project Group, by Housing |
| Personnel → **Print & export…** | Family roster (cards or table), table, or CV / biodata (one per page) with the chosen fields |
| ID Cards | Print Selected (info cards), Generate List |
| Profile | Family information, attendance dossier, update form, assignment history |
| Attendance Gen, Update Forms | The attendance / meeting / roster sheet; prefilled or blank update forms |
| Visitations | Scheduled visits, last 7 days, one visit's form; group roster, all rosters, monthly attendance (one group or all) |
| Project Groups | One group, Print All, group change report |
| OT Calculator / OT Entries | OT schedule by area, timesheet matrix, daily breakdown |
| Overnight Duty, Dependability, Analytics | Night duty roster, dependability roster, worker dossier, project dossier |
| Workforce dashboard → Present | Present volunteers attendance sheet |

Two differences from Service 5, both because its own code fails there: its attendance dossier refers to `clearance` and `restrictions`, which it never defines, so that print stops with an error in Service 5; here it shows Service 5's clearance label and the person's restrictions list. The monthly attendance sheets print without the marks typed into Service 5's sheet screen, which SiteMonitor does not import.

When Service 5's templates change, regenerate the kit with `python scripts/s5print/build.py` (Service 5 is only read), then rebuild.

### Service 5 pages inside SiteMonitor

Five pages are Service 5's own screens, shown in their tab: **Departments**, **Overnight Duty**, **OT Calculator**, **OT Entries** and **Signatories** (`frontend/public/print/s5view-*.html`, built by the same script from Service 5's page markup, styles and code). They read SiteMonitor's records, and their changes save to SiteMonitor through the normal API (each changed duty schedule, duty area, OT entry or signatory is saved on its own, with the server's usual permission checks). Service 5's copies in the browser's local storage are switched off, so no personnel data is kept in the browser.

Departments shows Service 5's department cards exactly, including one of its quirks: each card's "/ N present" total stays at 0, because Service 5 never counts it.

### Quick search (Ctrl+K)

Ctrl+K (⌘K on a Mac) on any page, including inside the Service 5 pages, opens quick search: every page and tab you can open, and people by name, A#, trade or project group. Arrow keys move, Enter opens (a person opens their profile), Esc closes.

---

## Data privacy and backups

Real operational and personnel data never goes into Git.

- **Encrypted at rest.** Every personnel record (workers and volunteers, all workforce lists including the clinic, and workforce snapshots) is stored encrypted with AES-256-GCM. So are profile change requests from the Maytungkulin portal, and the replies the server keeps so that a save sent twice is applied once (D-30). The key is `data/keys/personnel.key` (created on first start of a database with no account yet) or the `SITEMONITOR_DATA_KEY` environment variable, which wins when both are set. **Back the key up** somewhere safe and private: without it the personnel data cannot be read. `backend audit-data` reports any of this data still readable without the key; every `_plain` count should be 0 (corrected in the completion round). Data stored before encryption was on is encrypted automatically at start-up.
- **The key goes with the data (D-100).** If the key file is missing and the database already holds accounts, for example after restoring a dump on another PC, the server stops at start-up with a message naming the file, instead of making a new key that would lock the data away. Copy the key kept with the dump into place, or set `SITEMONITOR_DATA_KEY`. `backend new-key` is the way out only when the key is lost for good.
- **Login accounts are separate.** Sign-in accounts live in their own table, are not encrypted, and are never wiped by Load sample data, Clear data or a restore, so a fresh clone is usable straight away.
- **Exports are encrypted.** Workforce backups and whole-database packages (**Settings → Backup DB**) are always encrypted with a passphrase (PBKDF2-HMAC-SHA256, 600,000 rounds, AES-256-GCM).
- **Sharing a database.** To move SiteMonitor to another machine, make a package in **Settings → Backup DB**, send the `.smpkg` file and its passphrase to the other person separately (never through GitHub), and restore it there in **Settings → Restore DB**. Estate, projects, personnel, clinic records and photos come across; their local sign-in accounts are kept.
- **Snapshots.** The workforce is saved every night and before every import, restore, Start New Day and delete; **Settings → Daily Snapshot** goes back to any of the kept ones (the newest 14 of each kind by default, D-105).
- **Safety copies (production, D-28, D-99).** With `SITEMONITOR_PRODUCTION=1`, Clear data, Load sample data and a restore first save the whole installation as an encrypted package.
  - **Where:** in the `backups` folder beside the uploads folder (`data/backups/` by default).
  - **Name:** `before-clear-data-YYYYMMDD-HHMMSS.smpkg`, `before-sample-data-YYYYMMDD-HHMMSS.smpkg` or `before-restore-YYYYMMDD-HHMMSS.smpkg`, with the time in UTC. Each file is written under a `.part` name first and renamed when complete.
  - **Passphrase:** the personnel key as 64 lowercase hex characters, that is the text in `personnel.key` or the `SITEMONITOR_DATA_KEY` value. To go back, restore the file in **Settings → Restore DB** with that passphrase.
  - **If the copy fails:** nothing is changed and the action is refused.
  - **Retention:** SiteMonitor never deletes these copies. How long to keep them, and who deletes them, is owner question O-33.
- **Daily package (D-104).** A whole-installation package like the safety copies, made once a day.
  - **When:** at the time set in **Settings → Backup DB → Daily database package** (default 01:30, the server's local time). It is on by default only with `SITEMONITOR_PRODUCTION=1`; elsewhere, turn it on there. If the newest is over a day old when the server starts, one is made in the background.
  - **Where:** `data/backups/daily-YYYYMMDD-HHMMSS.smpkg` (UTC), with the personnel key as the passphrase.
  - **Retention:** the newest 14 by default (1 to 60). Only files named exactly like that are deleted. Safety copies, `.dump` files and anything else in the folder are never touched.
  - **Disk:** each package holds the database and every upload, so plan for roughly the size of the uploads folder per copy, times the number kept. The job doesn't skip when the disk is low.
  - **Status:** **Settings → Backup DB** shows the newest package of each kind, the free space (measured on Linux only), the scheduler and the next run. While the job is on, administrators see a banner when there is no daily package yet, the newest is over 48 h old, or under 15 % of the data disk is free.
  - **Off the machine:** copying the packages elsewhere is the owner's job. A package is useless without the key, so keep the key separately.
- **Restores.** **Settings → Restore DB** asks you to type **RESTORE**. The server also needs the header `x-confirm: restore`; without it the answer is 400 and nothing is read. A restore needs both **Change estate settings** and **Backup, restore & snapshots**, and zone-limited roles are refused. The passphrase is checked before anything is saved or changed. In production a restore then saves a `before-restore` safety copy and is refused if that fails; elsewhere it takes only a workforce snapshot, so download a package first if you may want to go back.
- **Restore drill.** To prove a backup and its key belong together, restore the database dump into a scratch database, never the live one. Then run `backend verify-key` with `DATABASE_URL` pointing at that database and `DATA_KEY_FILE` at the key kept with the backup (`SITEMONITOR_DATA_KEY` takes precedence if set). The command is read-only. It ends with an error if any sealed value does not open. The 2026-12-06 drill on a copy of the real data opened all 175 worker profiles with 0 failures.
- **On the device (D-101 to D-103).** Saves queued while offline are encrypted in the browser (WebCrypto AES-256-GCM, key kept on the device and not exportable), which needs HTTPS or `localhost`. On a plain-HTTP address nothing is saved offline. Only staff saves queue; Maintenance, Residential, Financial and Access pages need a connection. A queued change is sent only from the session of the person who saved it. One the server refuses is kept under "Couldn't send" for that person to try again or discard. Signing out deletes every queued change on the device, asking first.
- **Git hygiene.** `.gitignore` excludes `data/` (database files, uploads, keys, backups), every database and dump format, backup and package files, snapshots, uploads, keys and `.env` files.

---

## Tests

```bash
cargo test --workspace                       # unit tests (database tests skip unless SITEMONITOR_TEST_DATABASE_URL is set)
cargo check --workspace                      # compiles shared, backend and frontend

cd e2e
npm install
npx playwright install chromium webkit       # once
npx playwright test                          # the end-to-end suite: 53 spec files, 00-guard to 52-category-review
```

Latest full runs of the end-to-end suite (2026-12-06, isolated: port 8738, `sitemonitor_e2e`). In the first, 362 of 378 tests passed, 8 failed and 8 did not run. Seven failures were test mistakes and one was a double reload at sign-out; all eight were fixed. The 16 affected spec files were then rerun on a fresh build: 130 passed and 1 failed. That last failure exposed unknown `/api` paths answering 200 (D-62). After that fix, specs 24, 31, 39, 49 and 51 passed (48 tests). A full run on that final build then passed: 378 of 378 in 52.5 minutes. The Residential phases (09 onward) were tested separately; see their reports.

**The end-to-end tests reset the database to the sample estate with its four demo accounts.** They also replace files in their uploads folder (restores swap it), run the server with the key in `DATA_KEY_FILE`, and build their own backend. Playwright starts that server itself with `cargo run -p backend --release` and `SITEMONITOR_DEMO=1`, or reuses a server already answering on the test port.

**The e2e guard.** `e2e/guard.ts` (`checkEnv`) runs from `playwright.config.ts` before anything starts. It refuses every setting that could belong to a real installation. With any problem, the run stops with "Refused: the end-to-end tests must not touch a real installation." followed by one line per setting. The guard used to check only the port, the database name and `STATIC_DIR`; it now checks everything in this table (corrected in the completion round).

| Setting | Must be | Why |
| --- | --- | --- |
| `PORT` and `SITEMONITOR_PORT` | the same port number, not 8737 | The test server listens on `PORT`; the tests call `SITEMONITOR_PORT`. The server falls back to 8737, the live port, when `PORT` is not a number. |
| `DATABASE_URL` | a database whose name ends in `_e2e` | The suite drops and re-seeds it. A refusal names only the database, never the URL or its password. |
| `STATIC_DIR` | set, and not `target/dx/frontend/release/web/public` | A running installation serves that folder; building the test app there would replace its app. |
| `UPLOAD_DIR`, `DATA_KEY_FILE` | set, and neither inside nor containing `data/uploads` or `data/keys` | Those hold the live photos, maps and personnel key. |
| `CARGO_TARGET_DIR` | set, and not `target` | Building the test server in `target` would relink a running installation's `backend.exe`. |

- Relative paths count from the project folder. Links are followed, even to a folder not made yet. Letter case is ignored on Windows only.
- Spec `00-guard` tests these rules directly: it calls `checkEnv` with made-up settings and uses no page and no server.
- The guard checks only the environment Playwright sees. The test server and the helpers' commands also read the project's `.env`, which fills in any variable not already set. A `SITEMONITOR_DATA_KEY` or `SITEMONITOR_PRODUCTION` there would still reach the test server, so keep them out of `.env` on a PC that runs the suite.

PowerShell, from the project folder (create the `sitemonitor_e2e` database once, as in [One-time database setup](#one-time-database-setup)):

```powershell
$env:DATABASE_URL = "postgres://<user>:<password>@localhost:<port>/sitemonitor_e2e"
$env:PORT = "8738"; $env:SITEMONITOR_PORT = "8738"
$env:UPLOAD_DIR = "data\e2e\uploads"; $env:DATA_KEY_FILE = "data\e2e\keys\personnel.key"
$env:CARGO_TARGET_DIR = "$PWD\target\e2e-backend"
$env:STATIC_DIR = "$PWD\target\e2e-backend\dx\frontend\release\web\public"
node scripts\build.mjs --skip-backend        # the web app, into the test folder
cd e2e; npx playwright test
```

- **Builds of their own.** `scripts/build.mjs` runs `dx` from `frontend/`, so `CARGO_TARGET_DIR` must be an absolute path there; otherwise the build lands under `frontend/`. CI (`.github/workflows/e2e.yml`) uses the same layout.
- **The helpers' backend.** `TEST_BACKEND` in `e2e/tests/helpers.ts` is `SITEMONITOR_TEST_BACKEND` if set, otherwise `<CARGO_TARGET_DIR or target>/release/backend(.exe)`. `resetDatabase`, `resetDatabaseEmpty`, `auditData` and spec 47's `seedScale` run it. If it does not exist yet, they fall back to `cargo run`. With the guard's `CARGO_TARGET_DIR`, they never run a live installation's `target/release` binary.
- **Confirmations.** Clear data, Load sample data and restores need the server-side confirmation (D-28). Tests send `CONFIRM.clearData`, `CONFIRM.sampleData` (JSON bodies) and `CONFIRM.restore` (the `x-confirm: restore` header) from `helpers.ts`. Without it the server answers 400 and changes nothing. The permission check comes first, so someone without the permission still gets 403. Spec 38's "Clear data, Load sample data and restore refuse without their confirmation, and change nothing" covers it.
- **Fresh installs.** Specs 07, 35 and 36 also reset to a fresh install and complete first-time setup with the code file (corrected in the completion round).
- **Time.** A full run took 57 minutes at 53 files (2026-12-06); `05-control-sweep` alone took 35 minutes. Run one file with `npx playwright test tests/07-estate-data.spec.ts`.

They cover the API rules and permissions, the owner portal, the staff portal, sign-in and the access matrix, real-time updates, the offline queue and PWA, every Service 5 page and module (import of real Service 5 backups, assignments, signatories, duty, overtime, visitations, print centre, clinic), desktop / tablet / phone layouts, sample and clear data, encryption and backups, and a sweep that clicks every control on every page for each role with zero console errors allowed. Print checks also run in WebKit (Safari's engine). The completion round added nine spec files:

- `00` the guard;
- `41` sessions and security headers;
- `42` a role-by-route matrix;
- `43` workforce grants;
- `44` the hardened Maytungkulin portal;
- `45` the Office Staff interface;
- `46` integrity follow-ups;
- `47` maintenance at Service 5 scale;
- `48` the workforce pages in the browser.

Phases 07 and 08 added four more:

- `49` the three workspaces (Construction, Maintenance, Financial);
- `50` General Maintenance: classification, turnovers and zone rules;
- `51` maintenance coverage: paper-form prints and legacy flows;
- `52` the category-review panel in both designs.

### Unit tests against a database

- **Which tests.** Some backend unit tests need PostgreSQL (`backend/src/testdb.rs`). They skip unless `SITEMONITOR_TEST_DATABASE_URL` is set.
- **Which database.** It must name a database whose name ends in `_e2e`; anything else fails the run with a refusal. The tests migrate that database, and each test's changes are rolled back.
- **Never the Playwright database (D-41).** It must never be the database a Playwright run is using at the time. Give the unit tests their own `_e2e` database (CI uses `sitemonitor_unit_e2e`), or never run both at once.
- **Data an e2e run sealed.** When the database holds personnel data an e2e run sealed, set `SITEMONITOR_TEST_DATA_KEY_FILE` to that run's key (usually `data/e2e/keys/personnel.key`) so it opens. Only test builds read this variable.

```powershell
$env:SITEMONITOR_TEST_DATABASE_URL = "postgres://<user>:<password>@localhost:<port>/sitemonitor_unit_e2e"
cargo test -p backend --bin backend
```

### At Service 5 scale

- **Spec 47.** Spec `47-maintenance-scale` builds Service 5-sized maintenance data with `backend seed-scale`. Its test "every maintenance list answers within the read budget at Service 5 scale" fails when a list's p95 read time is over 300 ms (D-37). It can fail when the computer is busy with other work.
- **The probe.** `e2e/perf/maint-probe.cjs` measures the same lists, the Maintenance pages and scrolling. Run it from `e2e/` with the e2e settings and the test server on port 8738: `node perf/maint-probe.cjs <label> [--seed] [--workforce] [--no-browser]`. `--seed` wipes the test database. Results go to `data/e2e/perf/`, which is never committed.
- **Not measured on the NAS.** A baseline on the NAS and the office devices is owner question O-31.

### Inventories and the parity register

Set `PYTHONIOENCODING=utf-8` first on Windows. Use Git Bash (or another POSIX shell) for the lines with `>`: Windows PowerShell's `>` changes the file's encoding.

```bash
python scripts/route_inventory.py > docs/merge/unified-integration/reports/ROUTE_INVENTORY.md   # every route, its checks, role defaults
python scripts/route_inventory.py --check        # exits 1 if that file is out of date
python scripts/schema_inventory.py > docs/merge/unified-integration/reports/SCHEMA_INVENTORY.md # tables, columns, constraints
python scripts/parity_check.py                   # checks reports/PARITY_REGISTER.md; exits 1 on any error
```

- `schema_inventory.py` reads the database named in `SCHEMA_DB_URL`. It accepts only names ending in `_e2e`, `_restore_drill` or `_scratch`, reads structure only in a read-only session, and never prints the URL. It finds `psql` through `$PSQL`, then `~/tools/pgsql/bin/psql.exe`, then the `PATH`.
- `schema_inventory.py` and `parity_check.py` have `--self-test`.

### Continuous integration

- **`.github/workflows/nas-container.yml`** runs on pull requests, by hand, and on pushes that change the code, the Docker and deployment files, `scripts/` or the workflow (a paths filter).
  - Its build job runs the unit tests of `backend`, `shared` and `frontend` (database tests skip there) and the deployment helper's tests, then builds and smoke-tests the NAS container.
  - Its `database-tests` job runs the backend tests against a disposable PostgreSQL (`sitemonitor_unit_e2e`). It also checks that the route inventory is current and that the schema and register checkers pass their self-tests.
- **`.github/workflows/e2e.yml`** runs the whole Playwright suite with the guard's settings, by hand only (**Actions → End-to-end tests → Run workflow**). It stays manual until the owner approves runs on pushes, pull requests or nightly (D-40).
- **Not yet run on GitHub.** As of 2026-12-06, neither the `database-tests` job nor `e2e.yml` has run there: the completion round is not yet committed or pushed.

---

## Automations

These jobs run in the estate's local time (times can be changed in **Settings → General**):

| Time | Job |
| --- | --- |
| 00:00 | Clears yesterday's crew numbers (no "ghost workers"), queues the morning roster prompt, and takes the nightly workforce snapshot. |
| 07:00 | Deadline monitor: staff warnings 7 days and 48 hours before each deadline, plus a "coming up" card for the owner at 48 hours. |
| 07:30 | Shows the "Allocate Today's Crew" prompt to the office admin. |
| 17:00 | The owner's daily digest. |

An Office Admin can also run the three jobs on demand through `POST /api/admin/jobs/{midnight-roster-reset|deadline-monitor|vip-daily-digest}/run`.

---

## Troubleshooting

| Problem | Fix |
| --- | --- |
| "Can't reach the SiteMonitor server" in the app | The app is not running. Start it (see [Start](#start)); check `data/backend.log`. |
| Log says `pool timed out while waiting for an open connection` | PostgreSQL is not running or `DATABASE_URL` is wrong. Start PostgreSQL (the Windows start script does it) and check the port. |
| Build fails with "Access is denied" / file in use (Windows) | The app is still running: stop `backend.exe` first, then build. |
| `dx: command not found` | Install the Dioxus CLI: `cargo install dioxus-cli@0.7.10 --locked`. |
| Port 8737 already in use | Another copy is running; stop it, or set `PORT`. |
| Page looks old after an update | Reload the page once (the app checks for a new version on each load). |
| "Personnel data could not be decrypted" | The server is using a different key than the data was saved with. Put back the right `data/keys/personnel.key` (or `SITEMONITOR_DATA_KEY`). |
| Start-up stops: "The personnel data key … is missing, and this database already holds accounts" | The key file isn't where `DATA_KEY_FILE` points, for example after restoring a dump on another PC. Copy the key kept with the backup into place, or set `SITEMONITOR_DATA_KEY`. Run `backend new-key` only if the key is lost for good. |
| The e2e test server will not start: "Personnel data could not be decrypted: this server has a different data key" | The e2e database holds personnel data sealed with another key, for example by another checkout's or worktree's `data/e2e/keys/personnel.key`. A server never starts on a key that cannot open stored data. Rebuild the e2e database: in the window with the e2e settings, check that `DATABASE_URL` names the `_e2e` database, then run `& "$env:CARGO_TARGET_DIR\release\backend.exe" reset-sample`. If database unit tests fail the same way, set `SITEMONITOR_TEST_DATA_KEY_FILE` to the key that sealed the data. |
| `npx playwright test` stops with "Refused: the end-to-end tests must not touch a real installation." | Each line after it names a setting the e2e guard refused (see [Tests](#tests)). Set it to a test value and run again. |
| Forgot the admin password | `cargo run -p backend --release -- set-password <username> <new password>` |
| The Clinic ledger page is missing | The Clinic module is off by default: **Access → Modules → Switch on**. |
| A workforce tab is missing for someone | They lack that module's permission: grant it in **Access**. |

---

## Project layout

```
Cargo.toml        workspace (shared, backend, frontend)
shared/           domain models, API contracts, access matrix, WebSocket events
backend/          Axum API, SeaORM entities + migrations, seed and sample data,
                  Service 5 importer, encryption (vault), backups, automations, WebSocket hub
frontend/         Dioxus PWA (Tailwind design tokens, IndexedDB offline queue, 16:9 cropper)
e2e/              Playwright end-to-end tests; guard.ts (refuses a real installation), perf/ (maintenance probe)
scripts/          build.mjs (build), start-windows.ps1 (start on Windows), scratch-windows.ps1 (a disposable second copy),
                  route_inventory.py, schema_inventory.py, parity_check.py (inventories and the parity register),
                  git_hygiene.py (nothing private tracked), wasm_size.py (web app size budget),
                  icon rendering, s5print/ (builds the Service 5 print kit)
Dockerfile        Linux Rust runtime image, built from the prepared NAS package
docker-compose.yml NAS app and PostgreSQL services with persistent storage
deploy-to-nas.*   NAS deployment wizard and Windows/macOS/Linux launchers
docs/merge/       how Service 5 DB was merged, page by page
docs/DEPLOYMENT_GUIDE.md  NAS setup, updates, HTTPS and recovery
docs/OPERATOR_GUIDE.md    running it day to day: checks, backups, restore drill, imports, pilot, cut-over, training
data/             runtime data: uploads, keys, logs, backups (never committed)
dist/             generated NAS release packages (never committed)
```

---

## NAS deployment

SiteMonitor includes a deployment wizard and Docker/Compose setup for the **Synology DS423+ at `10.45.1.3`**, following `01_Rust_WC_DB`'s NAS deployment pattern. It runs as a separate `sitemonitor` project on port **8737**, with its own PostgreSQL database and persistent uploads and encryption key. Under decision D-19, new installations listen on `127.0.0.1` only (`SITEMONITOR_BIND_IP`), so people reach them through DSM's HTTPS reverse proxy. Plain HTTP on the LAN needs `SITEMONITOR_BIND_IP=0.0.0.0`, and sign-ins then travel unencrypted; owner question O-32 asks which to keep. An existing `.env` on the NAS is never rewritten.

From the project folder on your PC:

```powershell
python -m pip install -r scripts/requirements-nas.txt
python deploy-to-nas.py
```

You can also double-click `deploy-to-nas.bat`, or run `bash deploy-to-nas.sh` on macOS/Linux. To prepare a package without connecting to the NAS, run `python deploy-to-nas.py --prepare-only`; the results are `dist/nas/` and `dist/sitemonitor-nas.tar.gz`.

The wizard builds the WebAssembly frontend on the PC and the Linux Rust backend inside Docker on the NAS. It generates private first-deployment credentials (the database password and the encryption key), preserves them and the data on updates, and checks database readiness and the homepage. A fresh production database has no accounts: open SiteMonitor over HTTPS and create the first administrator on the setup screen, with the one-time code from `data/setup-code.txt` on the NAS (the wizard prints the command that shows it).

See the [NAS deployment guide](docs/DEPLOYMENT_GUIDE.md) for DSM prerequisites, manual upload, HTTPS/WebSocket setup, backups, restores and rollback. Day-to-day running is in the [operator guide](docs/OPERATOR_GUIDE.md); before a release, work through the [release checklist](docs/merge/unified-integration/RELEASE_CHECKLIST.md) and keep the [rollback plan](docs/merge/unified-integration/13_ROLLBACK_PLAN.md) at hand. Deployment to the actual NAS must still be verified after the containers are started.
