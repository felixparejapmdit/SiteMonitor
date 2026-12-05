import { defineConfig, devices } from "@playwright/test";

const PORT = Number(process.env.SITEMONITOR_PORT ?? 8737);
// The suite wipes whatever database DATABASE_URL names (helpers.ts resetDatabase), so refuse
// anything that could be a real installation: the live port, or a database not named *_e2e.
const DB = (process.env.DATABASE_URL ?? "").replace(/[?#].*$/, "").split("/").pop() ?? "";
if (PORT === 8737 || !DB.endsWith("_e2e")) {
  throw new Error(
    `Refused: the end-to-end tests wipe their database. Set SITEMONITOR_PORT and PORT to a test port (not 8737) ` +
      `and DATABASE_URL to a database whose name ends in _e2e (now: port ${PORT}, database "${DB || "not set"}").`,
  );
}

export default defineConfig({
  testDir: "./tests",
  // Tests share one database, so they run one file at a time.
  fullyParallel: false,
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: [["list"], ["html", { open: "never" }]],
  use: {
    baseURL: `http://localhost:${PORT}`,
    viewport: { width: 1440, height: 900 },
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } } },
    // Safari's engine: print set-ups and the screens they print from (tests tagged @safari).
    { name: "webkit", grep: /@safari/, use: { ...devices["Desktop Safari"], viewport: { width: 1440, height: 900 } } },
  ],
  webServer: {
    command: "cargo run -p backend --release",
    cwd: "..",
    url: `http://localhost:${PORT}/api/health`,
    reuseExistingServer: true,
    // Demo mode exposes the seeded accounts the tests sign in with.
    env: { SITEMONITOR_DEMO: "1" },
    timeout: 300_000,
  },
});
