import { existsSync, realpathSync } from "node:fs";
import { posix, win32 } from "node:path";

const LIVE_PORT = 8737;

/**
 * Why the end-to-end suite must not start with these settings (R-05, D-10); empty when it may.
 * The suite wipes its database, uploads and personnel key and builds its own backend, so none
 * of them may be a real installation's. Relative paths count from `root`, where the test
 * server and the helpers run.
 */
export function checkEnv(env: Record<string, string | undefined>, root: string, platform: string): string[] {
  const path = platform === "win32" ? win32 : posix;
  // Where a path really is: links followed as far as it exists, case-folded on Windows.
  const real = (p: string) => {
    let head = path.resolve(root, p);
    let tail = "";
    while (!existsSync(head) && path.dirname(head) !== head) {
      tail = path.join(path.basename(head), tail);
      head = path.dirname(head);
    }
    const full = path.dirname(head) !== head ? path.join(realpathSync.native(head), tail) : path.resolve(root, p);
    return platform === "win32" ? full.toLowerCase() : full;
  };
  const asDir = (p: string) => (p.endsWith(path.sep) ? p : p + path.sep);
  const overlap = (a: string, b: string) => asDir(a).startsWith(asDir(b)) || asDir(b).startsWith(asDir(a));
  const problems: string[] = [];

  // The server falls back to the live port when PORT isn't a number.
  const port = (v?: string) => (v && /^\d{1,5}$/.test(v) && +v > 0 && +v < 65536 ? +v : NaN);
  const serverPort = port(env.PORT);
  if (!(serverPort === port(env.SITEMONITOR_PORT)) || serverPort === LIVE_PORT) {
    problems.push(
      `PORT and SITEMONITOR_PORT must be the same test port, not ${LIVE_PORT} ` +
        `(now: PORT ${env.PORT || "not set"}, SITEMONITOR_PORT ${env.SITEMONITOR_PORT || "not set"}).`,
    );
  }
  // Only the database name is shown, never the URL with its password. The server connects to the path's
  // database unless a dbname query parameter overrides it (sqlx), so every name the URL gives must be _e2e.
  const names = (() => {
    try {
      const url = new URL(env.DATABASE_URL ?? "");
      return [url.pathname.split("/").pop() ?? "", ...url.searchParams.getAll("dbname")];
    } catch {
      return [];
    }
  })();
  const bad = names.find((n) => !n.endsWith("_e2e"));
  if (!names.length || bad !== undefined) {
    const now = !env.DATABASE_URL ? "not set" : bad && /^[\w.-]+$/.test(bad) ? `"${bad}"` : "no database name";
    problems.push(`DATABASE_URL must name a database whose name ends in _e2e (now: ${now}).`);
  }
  const liveWeb = "target/dx/frontend/release/web/public";
  if (!env.STATIC_DIR || real(env.STATIC_DIR) === real(liveWeb)) {
    problems.push(
      `STATIC_DIR must name the test build of the web app, not ${liveWeb}, which a running installation serves ` +
        `(now: ${env.STATIC_DIR || "not set"}).`,
    );
  }
  const liveData = ["data/uploads", "data/keys"].map(real);
  // The one-time setup code sits beside the uploads folder (setup.rs), so uploads directly in data/ would share the live file.
  const liveParent = real("data");
  for (const name of ["UPLOAD_DIR", "DATA_KEY_FILE"]) {
    const value = env[name];
    const beside = name === "UPLOAD_DIR" && !!value && real(path.dirname(path.resolve(root, value))) === liveParent;
    if (!value || beside || liveData.some((live) => overlap(real(value), live))) {
      problems.push(
        `${name} must be set to a test location outside data/uploads and data/keys, the live photos, maps and ` +
          `personnel key (now: ${value || "not set"}).`,
      );
    }
  }
  if (!env.CARGO_TARGET_DIR || real(env.CARGO_TARGET_DIR) === real("target")) {
    problems.push(
      `CARGO_TARGET_DIR must be a build folder of its own, not target, where building the test server would relink ` +
        `a running installation's backend (now: ${env.CARGO_TARGET_DIR || "not set"}).`,
    );
  }
  return problems;
}
