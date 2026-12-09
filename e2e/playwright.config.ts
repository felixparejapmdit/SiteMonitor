import { resolve } from "node:path";
import { defineConfig, devices } from "@playwright/test";
import { checkEnv } from "./guard";

// The suite wipes its database, uploads and personnel key and builds its own backend, so it refuses
// to start with anything that could be a real installation's (R-05, D-10; guard.ts, README Tests).
const problems = checkEnv(process.env, resolve(__dirname, ".."), process.platform);
if (problems.length) {
  throw new Error(`Refused: the end-to-end tests must not touch a real installation.\n- ${problems.join("\n- ")}`);
}
const PORT = Number(process.env.SITEMONITOR_PORT);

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
    // Never test whatever already answers on the port: it may be an old build or a live database's backend.
    reuseExistingServer: false,
    // Demo mode exposes the seeded accounts the tests sign in with.
    env: { SITEMONITOR_DEMO: "1" },
    timeout: 300_000,
  },
});
