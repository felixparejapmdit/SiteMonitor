# SiteMonitor on the Synology NAS

This deployment follows `01_Rust_WC_DB`'s Synology DS423+ setup at `10.45.1.3`. SiteMonitor runs as its own Container Manager project at `/volume1/docker/sitemonitor`, on port `8737`. The existing Service 5 application at port `8105` keeps its own containers and storage.

SiteMonitor's application server is compiled Rust. The server provides the API, WebSocket endpoint and Dioxus WebAssembly frontend; PostgreSQL runs in a second container.

```text
Browser / installed PWA
        |
        | HTTPS through DSM reverse proxy
        v
Synology DS423+ / Container Manager
  sitemonitor app :8737  ---->  PostgreSQL :5432
       |                       |
       | /app/data             | database storage
       v                       v
  /volume1/docker/sitemonitor/data/
  /volume1/docker/sitemonitor/postgres/

  /volume1/docker/sitemonitor/.env   passwords and personnel encryption key
```

The database port is only available on the Compose network. The application port is configurable.

## Prerequisites

On the development PC:

- Python 3.11 or newer, Rust, the `wasm32-unknown-unknown` target, Dioxus CLI `0.7.10`, and Node.js, as described in the [project requirements](../README.md#what-you-need).
- Access to the NAS over the office network.
- Paramiko for the SSH wizard: `python -m pip install -r scripts/requirements-nas.txt`. Preparing a package alone does not require Paramiko.

On the NAS:

- Synology Container Manager, a running Docker daemon, and the Compose plugin or `docker-compose` command.
- SSH enabled under **Control Panel > Terminal & SNMP**, with a DSM account allowed to use Docker and write to `/volume1/docker/sitemonitor`.
- Internet access for the Rust and PostgreSQL container images and Cargo dependencies during the first build.
- Enough free disk space and memory for a Rust release build. The Dockerfile limits build concurrency to one job and disables LTO to reduce memory use. A first build can take a while on the DS423+; leave the deployment terminal open.

The frontend is built on the PC. The Linux backend is built inside Docker on the NAS, so neither Docker Desktop nor WSL is required on the PC. Do not upload the Windows `backend.exe` as a NAS executable.

## Deploy from Windows

From the SiteMonitor project folder:

```powershell
python -m pip install -r scripts/requirements-nas.txt
python deploy-to-nas.py
```

You can also double-click `deploy-to-nas.bat`. On macOS/Linux, run `bash deploy-to-nas.sh`.

The wizard defaults to `10.45.1.3`, SSH port `22`, application port `8737`, and `/volume1/docker/sitemonitor`. Use `python deploy-to-nas.py --help` for overrides.

The wizard:

1. Builds a fresh production frontend with `node scripts/build.mjs --skip-backend`.
2. Creates an allow-listed package of source code and generated web files. When available, Dioxus's release manifest selects the current hashed assets, excluding bundles left by older builds. Local databases, uploads, personnel keys, `.env` files, Git metadata, dependencies and build caches are excluded.
3. Connects over SSH and checks the server's host key. Verify a new fingerprint against the NAS before accepting it.
4. Uploads and verifies the package in a new `releases/<release-id>` directory. Transfers use SSH commands rather than requiring the NAS's SFTP subsystem.
5. Creates the private NAS `.env` on first deployment. It holds a generated database password and personnel encryption key; there is no administrator password. It also sets `SITEMONITOR_BIND_IP=127.0.0.1` (or the `--bind-ip` value), the trusted proxy ranges, and `SITEMONITOR_SECURE_COOKIES` (`1` with `--secure-cookies`). An existing `.env` is retained and never rewritten (corrected in the completion round).
6. Builds the Linux application image before replacing the running application, then starts the `sitemonitor` Compose project with persistent storage under the base directory.
7. Checks database readiness and the application page through the established SSH connection, inside the app container. This also works when only DSM's HTTPS proxy is publicly accessible. A failed build or failed verification exits with an error; staff-facing HTTPS access is checked separately.

The deployment never copies your PC's development database. A new NAS database starts with an empty estate. To move existing data, use SiteMonitor's encrypted backup/restore flow described below.

### First-time setup (the first administrator)

A new NAS database has **no accounts**. SiteMonitor opens on the **Set up SiteMonitor** screen, where the person installing it creates the first Office Admin (name, username and password), then adds everyone else on **People**.

1. Configure HTTPS first, as described in [HTTPS and WebSocket access](#https-and-websocket-access). In production, setup is refused over the plain `http://10.45.1.3:8737` address, so the password and setup code never cross the network unencrypted.
2. On the NAS, read the one-time setup code. The wizard prints this command at the end of a new deployment:

   ```bash
   sudo cat /volume1/docker/sitemonitor/data/setup-code.txt
   ```

   The code is never printed by the app, written to its log or stored in the database. It works once and lasts an hour; reopening the setup screen after that writes a new code to the same file.
3. Open the HTTPS address, enter the code, and create the administrator. The code file is then deleted and the setup screen never returns, not even after a restart or an update.

Existing NAS installations that already have accounts are unchanged by this release: they count as set up. `SITEMONITOR_ADMIN_PASSWORD` is no longer used. If an older `.env` still has it, it is ignored with a warning in the log, and you can delete the line. No demo or default account is ever created in production.

The direct HTTP address remains useful for troubleshooting. With the default `SITEMONITOR_BIND_IP=127.0.0.1`, it answers only on the NAS itself, for example `curl http://127.0.0.1:8737/api/ready` over SSH (corrected in the completion round).

## Prepare a package without connecting to the NAS

```powershell
python deploy-to-nas.py --prepare-only
```

Outputs:

- `dist/nas/`: a self-contained Docker build directory.
- `dist/sitemonitor-nas.tar.gz`: the same files as a transfer archive, without an enclosing directory.

This command builds the frontend and performs no SSH connection or NAS changes. It produces no passwords or keys. `--skip-frontend-build` explicitly reuses an existing production bundle; use it only when that bundle matches the source revision you intend to deploy.

Do not add `.env`, database files, uploads or encryption keys to the prepared package. Secret configuration is created on the NAS separately.

## Manual upload and launch

This path is useful when you want to inspect the prepared package or use File Station for the upload.

1. Run `python deploy-to-nas.py --prepare-only` on the PC.
2. In DSM File Station, create `/docker/sitemonitor` and upload the **contents** of `dist/nas/` there.
3. Copy `.env.nas.example` to `.env` in that directory. Replace every secret placeholder. Generate independent values on a trusted PC with:

   ```powershell
   python -c "import secrets; print('POSTGRES_PASSWORD=' + secrets.token_urlsafe(32)); print('SITEMONITOR_DATA_KEY=' + secrets.token_hex(32))"
   ```

   Use a URL-safe database password because it becomes part of `DATABASE_URL`. There is no administrator password in `.env`: the first administrator is created on the setup screen (corrected in the completion round). The encryption key must be exactly 64 hexadecimal characters. Keep `.env` private and outside Git.

4. SSH into the NAS and build the image before starting the project:

   ```sh
   cd /volume1/docker/sitemonitor
   chmod 600 .env
   DOCKER=/var/packages/ContainerManager/target/usr/bin/docker
   "$DOCKER" build --tag sitemonitor:local .
   "$DOCKER" compose --project-name sitemonitor --env-file .env config --quiet
   "$DOCKER" compose --project-name sitemonitor --env-file .env up -d
   ```

   Keep `SITEMONITOR_IMAGE=sitemonitor:local` for these commands. If Docker is on `PATH`, use `docker` in place of the full path. If the NAS has the standalone Compose command, replace `"$DOCKER" compose` with its `docker-compose` executable.

5. Check the containers and endpoints:

   ```sh
   "$DOCKER" compose --project-name sitemonitor --env-file .env ps
   curl --fail http://127.0.0.1:8737/api/ready
   curl --fail http://127.0.0.1:8737/api/health
   ```

   `/api/ready` checks PostgreSQL connectivity and returns HTTP 503 if unavailable. `/api/health` reports HTTP liveness and the application version.

You can manage this manual deployment in DSM **Container Manager > Project > Create**, selecting `/docker/sitemonitor` and its existing `docker-compose.yml`. Build `sitemonitor:local` first: the Compose project starts that image; the GUI does not create the Rust application image for you.

## Configuration and persistent storage

The NAS uses `.env.nas.example` as its configuration template. The development `.env.example` is for the local Windows/macOS/Linux launcher.

| Setting | Purpose |
| --- | --- |
| `POSTGRES_PASSWORD` | Password for the `sitemonitor` PostgreSQL role. Required; no shared development password is used. |
| `SITEMONITOR_DATA_KEY` | Stable 64-character hexadecimal personnel encryption key. Preserve it across deployments and restores. |
| `SITEMONITOR_IMAGE` | Application image tag. The wizard selects the newly built release image. |
| `SITEMONITOR_PORT` | NAS application port, normally `8737`. |
| `SITEMONITOR_BIND_IP` | NAS address on which the application port is published. Default `127.0.0.1` (D-19): only DSM's reverse proxy on the NAS reaches SiteMonitor, and staff use the HTTPS hostname. `0.0.0.0` also opens plain `http://<nas>:8737` to the LAN, where sign-ins travel unencrypted. Owner question O-32 asks whether to allow that. An older `.env` made with the previous default, `0.0.0.0`, keeps its value until you change it (corrected in the completion round). |
| `SITEMONITOR_SECURE_COOKIES` | `0` by default. Under decision D-18, requests that arrive over HTTPS through a trusted proxy get `Secure` cookies and HSTS (`max-age=15552000`, 180 days) anyway. `1` makes every cookie `Secure`, which also stops sign-in over plain `http://<nas>:8737` (corrected in the completion round). |
| `SITEMONITOR_TRUSTED_PROXIES` | Proxies whose `X-Forwarded-For` (last entry) and `X-Forwarded-Proto` SiteMonitor believes, as comma-separated addresses or CIDR ranges. Compose's default, `127.0.0.0/8,172.16.0.0/12`, covers DSM's reverse proxy reaching the container from Docker's bridge network. If the office LAN itself uses 172.16–172.31 addresses, list only the bridge's subnet. Without a trusted proxy, setup over HTTPS is refused, and every sign-in counts against the proxy's own address for the lockout. |
| `SITEMONITOR_ALLOWED_ORIGINS` | Empty by default. Under decision D-21, a browser's change (POST, PUT, PATCH, DELETE) or live-update connection must come from a page whose `Origin` matches the `Host` or `X-Forwarded-Host` it was sent to; anything else gets 403 "Changes can only be made from this site's own pages." List extra addresses here, written exactly as the browser shows them (`https://name[:port]`), only if the proxy changes the host name without sending `X-Forwarded-Host`. |
| `TZ` | Container timezone, default `Asia/Singapore`. |

Compose enables `SITEMONITOR_PRODUCTION=1`, disables demo mode, and supplies the internal PostgreSQL connection URL. Production startup validates its settings before touching the database. It also refuses the `reset-sample` and `seed-scale` commands, and saves a safety copy before Clear data and Load sample data (see [Safety copies](#safety-copies-before-clear-data-and-load-sample-data)) (corrected in the completion round).

| NAS location | Contents | Preserve during updates |
| --- | --- | --- |
| `.env` | Database password, personnel encryption key and the settings above; no administrator password (corrected in the completion round) | Yes |
| `postgres/` | PostgreSQL database files | Yes |
| `data/` | Uploaded photos, maps, any file-based application keys, and `data/backups/` with the safety copies | Yes |
| `releases/` | Uploaded source and web bundles | Keep the current and previous release for recovery |
| `.deployment-state.json` | Wizard's last successful release/image and previous image | Yes, for deployment operations |
| `.deployment-attempt.json` | Incomplete update and last successful fallback, if an update failed | Keep until successful deployment or rollback clears it |

The wizard's Compose commands use the base directory as `--project-directory`, so staged releases share the same `postgres/` and `data/` storage. Source uploads do not overwrite either directory.

Changing `POSTGRES_PASSWORD` in `.env` does not change the password inside an already initialized PostgreSQL database. Change the database role's password and `.env` together during maintenance. Changing `SITEMONITOR_DATA_KEY` makes existing encrypted personnel records unreadable; restore the original key instead of generating a new one.

## HTTPS and WebSocket access

Set up a DNS name that resolves to the NAS and a certificate trusted by staff devices. In DSM 7:

1. Open **Control Panel > Login Portal > Advanced > Reverse Proxy** and create a SiteMonitor rule.
2. Set the source to HTTPS, your SiteMonitor hostname, and port `443`.
3. Set the destination to HTTP, `127.0.0.1`, and port `8737`.
4. Under **Custom Header**, choose **Create > WebSocket**. SiteMonitor uses `/ws` for live updates; preserve the request paths through the proxy. Also choose **Create**, then add the header `X-Forwarded-Proto` with the value `https`, so SiteMonitor knows the request arrived over HTTPS. First-time setup requires it. SiteMonitor believes this header, and `X-Forwarded-For`, only from a trusted proxy (`SITEMONITOR_TRUSTED_PROXIES`; Compose's default covers DSM's proxy).
5. Assign the certificate to the SiteMonitor hostname under **Control Panel > Security > Certificate**.
6. Nothing else is needed for secure cookies. Requests that arrive through the proxy over HTTPS get `Secure` cookies and HSTS automatically (D-18). Set `SITEMONITOR_SECURE_COOKIES=1` in `/volume1/docker/sitemonitor/.env` only to stop sign-in over plain HTTP as well. Then recreate the app service using the same release's Compose command (corrected in the completion round).

HSTS lasts 180 days: a browser that has used the HTTPS hostname insists on HTTPS for it for that long. Keep the certificate in place for that hostname.

This guide has not checked, on this NAS, whether DSM's proxy sends `X-Forwarded-For` and `X-Forwarded-Host`. Without `X-Forwarded-For`, every sign-in counts against the proxy's address for the lockout. Without `X-Forwarded-Host`, changes are refused if the proxy rewrites the host name; list the HTTPS address in `SITEMONITOR_ALLOWED_ORIGINS` then.

These DSM controls are described in [Synology's reverse proxy documentation](https://kb.synology.com/en-global/DSM/help/DSM/AdminCenter/system_login_portal_advanced).

Use the HTTPS hostname for staff bookmarks and PWA installation. Service workers and browser encryption require a secure context on other devices; an HTTP LAN IP does not provide one. With the default `SITEMONITOR_BIND_IP=127.0.0.1`, the direct LAN port is not reachable, and staff use the reverse proxy hostname (corrected in the completion round).

Keep PostgreSQL internal to the project. Publish only the application access required by your office network.

## Update and rollback

Back up the database, encryption key and uploads before an update. Run the deployment wizard again from the updated source. It stages and builds a new image before updating the application, retains the NAS `.env`, and leaves persistent storage in place. The deployment state records the previous image for an application rollback.

To restore the last successful release after an incomplete update, or revert a completed deployment to the previous recorded release:

```powershell
python deploy-to-nas.py --rollback
```

The wizard uses `.deployment-attempt.json` to select the last successful fallback after a failed update; otherwise it selects the previous completed release. It does not rebuild the frontend and does not revert database migrations. Check schema compatibility and keep the matching database backup before using it.

To run maintenance commands against a wizard deployment, read `/volume1/docker/sitemonitor/.deployment-state.json` for the successful `compose_file`, then define a shell helper using that exact path:

```sh
BASE=/volume1/docker/sitemonitor
DOCKER=/var/packages/ContainerManager/target/usr/bin/docker
COMPOSE_FILE="$BASE/releases/REPLACE_WITH_RELEASE_ID/docker-compose.yml"
export SITEMONITOR_IMAGE=REPLACE_WITH_CURRENT_IMAGE_TAG
compose() {
    "$DOCKER" compose --project-name sitemonitor \
        --project-directory "$BASE" --env-file "$BASE/.env" \
        --file "$COMPOSE_FILE" "$@"
}
```

Take both the Compose file and current image tag from `.deployment-state.json`. For a manual deployment, use `COMPOSE_FILE="$BASE/docker-compose.yml"` and `SITEMONITOR_IMAGE=sitemonitor:local`. If necessary, adapt the helper to the standalone `docker-compose` executable. Keep the same Compose project name and base directory for every maintenance command.

The `SITEMONITOR_IMAGE` shell variable can override the image in `.env`. To manually roll back a completed update, first confirm the previous image is present, set its exact tag from the deployment state, then recreate only the app:

```sh
export SITEMONITOR_IMAGE=REPLACE_WITH_PREVIOUS_IMAGE_TAG
"$DOCKER" image inspect "$SITEMONITOR_IMAGE" >/dev/null
compose up -d --no-deps app
curl --fail http://127.0.0.1:8737/api/ready
```

Keep that image selection configured until you intentionally update again. Do not prune the last working image.

Database migrations run automatically at application startup. An older image refuses to start on a database that lists migrations it does not have. It stops with "Migration file of version '…' is missing, this migration has been applied but its file is missing", so reverting the image alone is not a database rollback (corrected in the completion round). When schema compatibility is uncertain, restore the matching pre-update database backup, original encryption key and uploads in a maintenance window. Do not remove the data directories or run `reset` to roll back.

### Upgrading to the completion-round code (2026-12-06)

This applies to any installation running code from before the completion round. That includes the office PC's live installation: its database is at migration `m20261212_000021_job_order_requests` (000021), and its server is still the build from before Phase 02. At the first restart on this code, six migrations apply in order, before the server answers anyone:

| Migration | Added in | What it changes |
| --- | --- | --- |
| `m20261213_000022_enum_checks` | Phase 02 | CHECK constraints on the 15 columns the server reads as enums. Each is added NOT VALID and validated only when every existing row passes; otherwise the migration logs a warning and leaves the rows as they are. |
| `m20261214_000023_idempotency_keys` | Phase 02 | A table for the replies to writes sent with an idempotency key (kept 7 days), so a save replayed after a timeout is not applied twice. |
| `m20261215_000024_roles_worker_link` | Phase 05 | The Office Staff and Maytungkulin roles, the account-to-worker link and personal notices. |
| `m20261216_000025_profile_requests` | Phase 06 | Profile changes a Maytungkulin asks for, sealed with the personnel key. |
| `m20261217_000026_job_order_status` | Completion round (WP6) | A CHECK on `job_order_requests.status` (Pending, Approved, Rejected), added the same way as in 22. It also deletes every kept write reply once, because the older ones were stored as plain text. |
| `m20261218_000027_maint_indexes` | Completion round (WP5) | Indexes for the maintenance lists, the alert sweep and the dashboard at Service 5 scale, and for the photo lookups `/uploads` makes. |

All six are additive. The only rows they remove are 26's kept replies, so a write still queued on a phone at that moment may be saved twice, once (D-30).

**Before the restart.**

1. Take the maintenance backup below (on the PC, a `pg_dump -Fc`).
2. Optionally run a read-only check:

   ```sh
   compose exec -T db psql --username=sitemonitor --dbname=sitemonitor \
       -c "SELECT status, count(*) FROM job_order_requests GROUP BY status;"
   ```

   Every status should be Pending, Approved or Rejected. Any other value does not stop the upgrade: migration 26 logs a warning and leaves its CHECK NOT VALID.

**After the restart.** `backend audit-data` should print every `_plain` count as 0 and "unreadable enum values: none". On the NAS: `compose exec -T app backend audit-data`.

**Rehearsed on a copy, 2026-12-06.** The restore drill took a copy of the live database at 000021 (`sitemonitor_restore_drill`, never the live or test database). `backend audit-data` applied 22 to 27 cleanly: 175 workers, every `_plain` count 0, "unreadable enum values: none". Then `backend verify-key` with the live key opened all 175 worker profiles, with 0 failed and 0 plain. This is the path the live database takes at its next restart, which waits for the owner's approval. The NAS commands in this subsection have not been run on the NAS.

**Rolling back.** Use only the paths that fit:

1. **Code only.**
   - On the office PC: `git checkout -- .`, then `git apply data/backups/pre-completion-phases00-06-20261206-0335/code-tracked.patch`, extract `code-untracked.tar`, and delete the files the round added. Compare `git status --short` with `git-state.txt` in the same folder.
   - On the NAS: `python deploy-to-nas.py --rollback`.

   An older build refuses to start while the database lists 26 or 27. The checkpoint code knows migrations up to 25; the build running live today knows only up to 21. So pair a code rollback with path 2 or 3.
2. **Database restore.** `pg_restore` the checkpoint dump (`sitemonitor.dump` in the same checkpoint folder, at 000021), or on the NAS the pre-update maintenance backup, as under [Backups and restoring data](#backups-and-restoring-data). It loses every write made since the checkpoint or backup, and needs the owner's approval.
3. **Targeted, for this round's migrations 26 and 27.** Drop their objects and delete their `seaql_migrations` rows, in a maintenance window with the app stopped. Prefer a forward corrective migration where one will do. The replies 26 deleted do not come back; nothing needs them. The database then matches the checkpoint code (migrations up to 25).

   ```sql
   ALTER TABLE job_order_requests DROP CONSTRAINT IF EXISTS job_order_requests_status_valid;
   DROP INDEX IF EXISTS decision_alerts_photo_url_idx, site_photos_image_url_idx, maint_inspections_encoded_idx,
       maint_work_orders_created_idx, maint_verifications_order_idx, maint_work_materials_order_idx,
       maint_inspections_supersedes_idx, maint_inspections_occurrence_idx, maint_pm_occ_open_idx,
       maint_pm_occ_plan_idx, maint_readings_retest_idx;
   DELETE FROM seaql_migrations
       WHERE version IN ('m20261217_000026_job_order_status', 'm20261218_000027_maint_indexes');
   ```

## Backups and restoring data

For normal exports and moving the local estate to the NAS, use **Settings > Backup DB > Download encrypted package**. Restore it through the NAS application's corresponding restore screen, using its passphrase. This transfers application records and uploads without copying the PC's development PostgreSQL files or overwriting the NAS encryption key.

After restoring existing accounts, review their active status and passwords before granting staff access. Production bootstrap initializes an empty database; it does not rewrite restored accounts.

For disaster recovery, preserve all three pieces together:

- A PostgreSQL logical dump.
- The NAS `.env`, including the original `SITEMONITOR_DATA_KEY`.
- The matching contents of `data/`, including uploads and any file-based keys.

Store these backups privately and copy them to a separate backup destination. A database dump alone cannot decrypt personnel records without the original key. Copying a live `postgres/` directory is not a substitute for a logical dump or a properly configured PostgreSQL-aware snapshot.

**Daily package (Phase 18, D-104).**
- **What and when:** in production the application also saves an encrypted package of the whole installation every day, at 01:30 by default in the container's `TZ`. The time and the count kept can be changed in **Settings > Backup DB**.
- **Where and how many:** each goes to `data/backups/daily-YYYYMMDD-HHMMSS.smpkg`, and the newest 14 are kept.
- **Its passphrase** is the personnel key, as 64 hex characters (the `SITEMONITOR_DATA_KEY` value), so a copy is useless without the key.
  - Copy `data/backups/` off the NAS with Hyper Backup or a DSM task.
  - Keep the `.env` separately.
- **Disk use:** each package holds the database and every upload, so the folder grows to about 14 times the size of the uploads. Check that the volume has room, or lower the count kept. The job doesn't skip when the disk is low.
- **Health:**
  - Administrators see a banner in the application when there is no daily package yet, the newest is over 48 hours old, or under 15 % of the data volume is free.
  - `/api/ready` does not report backups, so the container healthcheck stays healthy while a backup is late.

After defining the `compose` helper above, the following creates a consistent maintenance backup. The application is stopped while the database and uploads are captured and restarted when the block exits:

```sh
(
    set -eu
    STAMP=$(date +%Y%m%d-%H%M%S)
    BACKUP="$BASE/backups/$STAMP"
    umask 077
    mkdir -p "$BACKUP"
    compose stop app
    trap 'compose start app' EXIT
    compose exec -T db pg_dump --username=sitemonitor \
        --dbname=sitemonitor --format=custom > "$BACKUP/database.dump"
    cp "$BASE/.env" "$BACKUP/environment.env"
    if [ -f "$BASE/.deployment-state.json" ]; then
        cp "$BASE/.deployment-state.json" "$BACKUP/deployment-state.json"
    fi
    compose run --rm --no-deps -T --user 10001:10001 --entrypoint tar \
        app -czf - -C /app/data . > "$BACKUP/app-data.tar.gz"
)
```

Keep the successful release metadata and its image tag with the backup. Synology Hyper Backup or a scheduled DSM task can copy the resulting backup directory to your chosen backup destination.

For a full restore, first use an isolated recovery environment or a replacement installation with empty PostgreSQL storage and no running SiteMonitor application. Restore the matching `.env` privately, select the matching release image and Compose file, then:

1. Start only the database with `compose up -d db` and wait until it is healthy.
2. Restore the logical dump into the empty database:

   ```sh
   compose exec -T db pg_restore --exit-on-error --no-owner --no-privileges \
       --username=sitemonitor --dbname=sitemonitor < /path/to/database.dump
   ```

3. Restore uploads and file-based keys before starting the application:

   ```sh
   compose run --rm --no-deps -T --user 0 --entrypoint sh app -c \
       'tar -xzf - -C /app/data && chown -R 10001:10001 /app/data' \
       < /path/to/app-data.tar.gz
   ```

4. Start the application with `compose up -d app`, verify readiness, sign in, and open a restored photo and personnel record.

Do not restore over the running production database. When rehearsing a restore on the same NAS, isolate its project name, published port and storage from the live project.

## Deployment checks

Before sharing the NAS address with staff, verify:

- `app` and `db` are healthy in Container Manager.
- `/api/ready` and the homepage work through the HTTPS hostname.
- The bootstrap administrator can sign in and complete the password change; staff access has been configured.
- Upload a photo, restart the app, and confirm the photo and encrypted personnel records remain readable.
- Live changes reach another signed-in browser through WebSocket.
- An encrypted backup can be downloaded and restored in a separate test environment.
- A NAS/container restart brings the services back with the same records, uploads and key.

The repository provides the deployment package and verification tools. A successful local build or package preparation does not establish that a particular NAS is running the release; verify the actual NAS deployment using these checks.

The GitHub Actions workflow `.github/workflows/nas-container.yml` builds and smoke-tests the Linux container in an isolated environment. It exercises production bootstrap, database readiness and account persistence. This CI check is separate from verifying the NAS's network, proxy and storage configuration; inspect the workflow result for the release you deploy.

## Troubleshooting

| Problem | Check |
| --- | --- |
| SSH authentication or Docker permission failure | Enable SSH, verify the DSM account and host fingerprint, and grant only the Docker/directory access needed for deployment. |
| SFTP unavailable | The wizard uploads through SSH commands; no SFTP service is required. |
| Application port already in use | Choose a different `SITEMONITOR_PORT`; keep Service 5's `8105` unchanged. |
| Build exits with an out-of-memory error | Stop the build, free NAS resources or use a machine with more memory to build the Linux image, then transfer the image with Docker save/load. |
| `db` is unhealthy | Check `compose logs db`, storage permissions, free space and existing database credentials. |
| `app` is unhealthy or `/api/ready` returns 503 | Check `compose logs app` and confirm PostgreSQL is healthy. |
| Setup says "finish setup over HTTPS" | Open the HTTPS hostname, not the direct `http://` LAN address, and check that the reverse proxy sends `X-Forwarded-Proto: https`. |
| Setup says the code isn't right or has expired | Read the newest code with `sudo cat /volume1/docker/sitemonitor/data/setup-code.txt` (a new one is written an hour after the last). |
| Locked out of every administrator account | Run `backend set-password <username> <new password>` inside the app container. It also reactivates the account. |
| Sign-in stops working after enabling secure cookies | Use the HTTPS hostname; secure cookies are not sent over the direct HTTP LAN URL. |
| Live changes do not reach other browsers | Enable WebSocket headers on the DSM reverse proxy and verify `/ws` in the browser network panel. |
| Personnel records cannot be decrypted | Restore the original `SITEMONITOR_DATA_KEY` or matching personnel key file. Do not generate another key. |
| Records disappear after redeployment | Confirm the Compose project directory is the original base directory, and check the bind paths. Do not initialize a replacement database over the original storage. |
