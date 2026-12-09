// Maintenance performance probe (R-12, HOST-444-11 to -13; 10_PERFORMANCE_REQUIREMENTS):
// API p50/p95 of the dashboard and every maintenance list, the alert sweep,
// in-app navigation to each Maintenance page (plain and with CPU throttling x4),
// frame timing while scrolling the largest lists, and one Chrome trace.
//
// Scratch server only, like playwright.config.ts: port 8738 and a database whose
// name ends in _e2e. Run it from e2e/ with the e2e environment (README, Tests)
// and the server already listening on 8738:
//   node perf/maint-probe.cjs <label> [--seed] [--workforce] [--no-browser]
// --seed: `backend reset-sample`, the sample data, every maintenance grant for the
// demo Office Admin, then `backend seed-scale` (Service 5 scale), through
// $SITEMONITOR_TEST_BACKEND as helpers.ts resets the database. It wipes that database.
// --workforce: afterwards, 1,000 synthetic workers (imported as spec 40 does), then
// navigation to Overview, Crew and Personnel, frame timing while scrolling Personnel
// and Crew, and while dragging the estate map.
// Writes data/e2e/perf/<label>.json and data/e2e/perf/<label>-trace.json (gitignored).
const { createRequire } = require("module");
const { execFileSync } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const PORT = Number(process.env.SITEMONITOR_PORT ?? 0);
const DB = (process.env.DATABASE_URL ?? "").replace(/[?#].*$/, "").split("/").pop() ?? "";
if (PORT !== 8738 || !DB.endsWith("_e2e")) {
  throw new Error(`Refused: the probe runs against the scratch server only (SITEMONITOR_PORT=8738, DATABASE_URL naming a database ending in _e2e; now port ${PORT}, database "${DB || "not set"}").`);
}
const E2E = path.resolve(__dirname, "..");
const ROOT = path.resolve(E2E, "..");
const { chromium, request } = createRequire(path.join(E2E, "package.json"))("@playwright/test");
const BASE = `http://localhost:${PORT}`;
const LABEL = process.argv[2];
if (!LABEL || !/^[\w.-]+$/.test(LABEL)) throw new Error("usage: node perf/maint-probe.cjs <label> [--seed] [--workforce] [--no-browser]");
const SEED = process.argv.includes("--seed");
const WORKFORCE = process.argv.includes("--workforce");
const BROWSER = !process.argv.includes("--no-browser");
const OUT_DIR = path.join(ROOT, "data", "e2e", "perf");
const DEMO = fs.readFileSync(path.join(E2E, "tests", "helpers.ts"), "utf8").match(/DEMO_PASSWORD = "([^"]+)"/)[1];
const spec34 = fs.readFileSync(path.join(E2E, "tests", "34-maintenance-pages.spec.ts"), "utf8");
const ALL_MAINT = [...spec34.split("const ALL_MAINT")[1].split("];")[0].matchAll(/"(\w+)"/g)].map((m) => m[1]);
const PAGES = [...spec34.split("const PAGES")[1].split("];")[0].matchAll(/path: "([^"]+)"/g)].map((m) => m[1]);
const SAMPLES = 30, WARM = 3, ROUNDS = 3;

const pct = (a, p) => { const s = [...a].sort((x, y) => x - y); return s.length ? Math.round(s[Math.min(s.length - 1, Math.ceil((p / 100) * s.length) - 1)] * 10) / 10 : null; };
const stats = (a) => ({ n: a.length, p50: pct(a, 50), p95: pct(a, 95), max: a.length ? Math.round(Math.max(...a) * 10) / 10 : null });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function signIn(anon) {
  const admin = (await (await anon.get("/api/auth/options")).json()).demo_accounts.find((a) => a.role === "OfficeAdmin");
  const res = await anon.post("/api/auth/login", { data: { username: admin.username, password: DEMO } });
  if (!res.ok()) throw new Error(`sign-in: ${res.status()}`);
  return { username: admin.username, token: (await res.json()).token };
}

async function seed(anon) {
  const exe = process.env.SITEMONITOR_TEST_BACKEND;
  if (!exe || !fs.existsSync(exe)) throw new Error("set SITEMONITOR_TEST_BACKEND to the test build of the backend");
  execFileSync(exe, ["reset-sample"], { cwd: ROOT, stdio: "pipe" });
  const { username, token } = await signIn(anon);
  const api = await request.newContext({ baseURL: BASE, extraHTTPHeaders: { authorization: `Bearer ${token}` } });
  const must = async (what, r) => { r = await r; if (!r.ok()) throw new Error(`${what}: ${r.status()} ${await r.text()}`); return r; };
  const settings = await (await api.get("/api/settings")).json();
  await must("workspaces on", api.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  await must("sample data", api.post("/api/settings/sample-data", { data: { confirm: "sample-data" }, timeout: 120_000 }));
  const me = (await (await api.get("/api/users")).json()).find((u) => u.username === username);
  await must("grants", api.put("/api/access", { data: { changes: [{ user_id: me.id, access: { granted: ALL_MAINT, revoked: [] } }] } }));
  await api.dispose();
  const out = execFileSync(exe, ["seed-scale"], { cwd: ROOT, encoding: "utf8" });
  // Let the first scheduler ticks (report snapshots, task generation) pass before timing.
  await sleep(70_000);
  return out.trim().split(/\r?\n/);
}

async function timeApi(api, p) {
  const times = [];
  let status = 0, bytes = 0, rows = null;
  for (let i = 0; i < WARM + SAMPLES; i++) {
    const t = performance.now();
    const r = await api.get("/api" + p);
    const b = await r.body();
    const dt = performance.now() - t;
    status = r.status();
    bytes = b.length;
    if (i === 0 && r.ok()) {
      const j = JSON.parse(b.toString("utf8"));
      rows = Array.isArray(j) ? j.length : Array.isArray(j.zones) ? j.zones.length : null;
    }
    if (i >= WARM) times.push(dt);
  }
  return { status, bytes, rows, ...stats(times) };
}

/** Runs in the page: clicks a sidebar link and measures until the page is drawn and quiet. */
async function navigate(page, href) {
  return page.evaluate(async (href) => {
    const link = document.querySelector(`[data-testid=sidebar] a[href="${href}"]`);
    if (!link) return null;
    const frame = () => new Promise((r) => requestAnimationFrame(() => r(performance.now())));
    const longs = [], shifts = [];
    const lo = new PerformanceObserver((l) => { for (const e of l.getEntries()) longs.push(e.duration); });
    lo.observe({ type: "longtask" });
    const so = new PerformanceObserver((l) => { for (const e of l.getEntries()) shifts.push(e.value); });
    so.observe({ type: "layout-shift" });
    let added = 0, removed = 0, commits = 0, last = performance.now();
    const mo = new MutationObserver((list) => {
      commits++;
      last = performance.now();
      for (const m of list) { added += m.addedNodes.length; removed += m.removedNodes.length; }
    });
    const sidebar = document.querySelector("[data-testid=sidebar]");
    mo.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
    const t0 = performance.now();
    link.click();
    while (location.pathname !== href) await frame();
    const url = performance.now() - t0;
    await frame();
    const painted = (await frame()) - t0;
    // Drawn with its data: no request in flight and no DOM change for 400 ms (given up after 20 s).
    const done = () => (window.__inflight === 0 && performance.now() - last > 400) || performance.now() - t0 > 20_000;
    await new Promise((res) => { const chk = () => (done() ? res() : setTimeout(chk, 25)); setTimeout(chk, 25); });
    mo.disconnect(); lo.disconnect(); so.disconnect();
    return {
      url, painted, settled: Math.max(painted, last - t0), capped: performance.now() - t0 > 20_000, longest_task: Math.max(0, ...longs), layout_shift: shifts.reduce((a, b) => a + b, 0),
      dom_added: added, dom_removed: removed, dom_commits: commits, sidebar_kept: document.querySelector("[data-testid=sidebar]") === sidebar,
      rows: document.querySelectorAll("main tbody tr").length,
    };
  }, href);
}

async function quiet(page) {
  await page.waitForFunction(() => window.__inflight === 0, null, { timeout: 120_000 });
  await page.waitForTimeout(500);
}

/** Scrolls the list's scroll container one step per frame and records the frame intervals. */
async function scrollFrames(page, rowSel = "main tbody tr", frames = 240) {
  return page.evaluate(async ([rowSel, frames]) => {
    let el = document.querySelector(rowSel) ?? document.querySelector("main");
    while (el && el !== document.body) {
      const s = getComputedStyle(el);
      if (/(auto|scroll)/.test(s.overflowY) && el.scrollHeight > el.clientHeight + 10) break;
      el = el.parentElement;
    }
    const scroller = el && el !== document.body ? el : document.scrollingElement;
    scroller.scrollTop = 0;
    const height = scroller.scrollHeight - scroller.clientHeight;
    const step = Math.max(8, Math.ceil(height / frames));
    const gaps = [];
    let prev = await new Promise((r) => requestAnimationFrame(r));
    for (let i = 0; i < frames; i++) {
      scroller.scrollTop = Math.min(height, scroller.scrollTop + step);
      const now = await new Promise((r) => requestAnimationFrame(r));
      gaps.push(now - prev);
      prev = now;
    }
    return { gaps, scroll_height: scroller.scrollHeight, rows: document.querySelectorAll(rowSel).length };
  }, [rowSel, frames]);
}

/** Drags the estate map round two circles, one pointer move per step, and records the frame intervals. */
async function panFrames(page, steps = 360) {
  const map = page.getByTestId("estate-map");
  await map.scrollIntoViewIfNeeded();
  const b = await map.boundingBox();
  const [cx, cy, rx, ry] = [b.x + b.width / 2, b.y + b.height / 2, b.width * 0.2, b.height * 0.2];
  await page.evaluate(() => {
    window.__gaps = [];
    window.__rec = true;
    let prev = null;
    const tick = (t) => { if (prev !== null) window.__gaps.push(t - prev); prev = t; if (window.__rec) requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
  });
  await page.mouse.move(cx + rx, cy);
  await page.mouse.down();
  for (let i = 1; i <= steps; i++) {
    const a = (i / steps) * 4 * Math.PI;
    await page.mouse.move(cx + rx * Math.cos(a), cy + ry * Math.sin(a));
  }
  await page.mouse.up();
  const gaps = await page.evaluate(() => { window.__rec = false; return window.__gaps; });
  return { gaps, rows: null, scroll_height: null };
}

// rAF intervals at 60 Hz read 16.6-16.8 ms, so "over 16.7 ms" allows 5% timer jitter
// (17.5 ms); "dropped" is an interval of 25 ms or more (at least one frame missed).
function frameStats(r) {
  const share = (n) => Math.round((n / r.gaps.length) * 1000) / 10 + "%";
  return {
    rows: r.rows, scroll_height: r.scroll_height, frames: r.gaps.length, ...stats(r.gaps),
    over_16_7ms: share(r.gaps.filter((g) => g > 17.5).length), dropped: share(r.gaps.filter((g) => g >= 25).length),
  };
}

/** Navigates to each page ROUNDS times, plain and with the CPU slowed x4, and summarizes each page. */
async function navigation(page, cdp, pages) {
  const out = {};
  for (const [mode, rate] of [["plain", 1], ["cpu_x4", 4]]) {
    await cdp.send("Emulation.setCPUThrottlingRate", { rate });
    const raw = {};
    for (let k = 0; k < ROUNDS; k++) {
      for (const href of pages) (raw[href] ??= []).push(await navigate(page, href));
    }
    out[mode] = {};
    for (const [href, rs] of Object.entries(raw)) {
      const ok = rs.filter(Boolean);
      out[mode][href] = ok.length
        ? {
            url: stats(ok.map((r) => r.url)), painted: stats(ok.map((r) => r.painted)), settled: stats(ok.map((r) => r.settled)),
            settle_capped: ok.some((r) => r.capped),
            longest_task: stats(ok.map((r) => r.longest_task)), layout_shift_max: Math.round(Math.max(...ok.map((r) => r.layout_shift)) * 1000) / 1000,
            dom_commits_p50: pct(ok.map((r) => r.dom_commits), 50), dom_added_p50: pct(ok.map((r) => r.dom_added), 50),
            dom_removed_p50: pct(ok.map((r) => r.dom_removed), 50), sidebar_kept: ok.every((r) => r.sidebar_kept), rows: ok[ok.length - 1].rows,
          }
        : "no sidebar link";
    }
  }
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: 1 });
  return out;
}

/** --workforce: Overview (the estate map), Crew and Personnel with 1,016 workers (1,000 synthetic, as spec 40 imports them). */
async function workforcePart(page, cdp, api, out) {
  const count = async () => (await (await api.get("/api/workers")).json()).filter((w) => !w.archived).length;
  if ((await count()) < 1000) {
    const workers = Array.from({ length: 1000 }, (_, i) => ({ aNumber: String(90000 + i), name: `Load Test ${String(i + 1).padStart(4, "0")}`, trade: "Mason", status: "Present" }));
    const r = await api.post("/api/workforce/import?file_name=load.json", {
      data: Buffer.from(JSON.stringify({ version: 11, workers })), headers: { "content-type": "application/octet-stream" }, timeout: 600_000,
    });
    if (!r.ok()) throw new Error(`worker import: ${r.status()} ${await r.text()}`);
  }
  out.workforce = { workers: await count() };
  await page.reload();
  await page.locator("body.app-ready").waitFor({ timeout: 60_000 });
  await quiet(page);
  out.workforce.navigation = await navigation(page, cdp, ["/", "/crew", "/personnel"]);
  out.workforce.frames = {};
  for (const [mode, rate] of [["plain", 1], ["cpu_x4", 4]]) {
    await cdp.send("Emulation.setCPUThrottlingRate", { rate });
    await navigate(page, "/personnel");
    out.workforce.frames[`personnel ${mode}`] = frameStats(await scrollFrames(page, "[data-testid=worker-row]"));
    await navigate(page, "/crew");
    out.workforce.frames[`crew ${mode}`] = frameStats(await scrollFrames(page, "main .card.divide-y > div"));
    await navigate(page, "/");
    out.workforce.frames[`estate map drag ${mode}`] = frameStats(await panFrames(page));
  }
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: 1 });
}

async function browserPart(out, username, api) {
  const browser = await chromium.launch();
  out.browser = `Chromium ${browser.version()} (Playwright, headless)`;
  const ctx = await browser.newContext({ baseURL: BASE, viewport: { width: 1440, height: 900 } });
  await ctx.addInitScript(() => {
    window.__inflight = 0;
    const f = window.fetch.bind(window);
    window.fetch = (...a) => {
      window.__inflight++;
      return f(...a).then(
        (r) => { r.clone().arrayBuffer().finally(() => window.__inflight--); return r; },
        (e) => { window.__inflight--; throw e; },
      );
    };
  });
  const page = await ctx.newPage();
  const res = await page.request.post("/api/auth/login", { data: { username, password: DEMO } });
  if (!res.ok()) throw new Error(`browser sign-in: ${res.status()}`);
  await page.goto("/maintenance/dashboard");
  await page.locator("body.app-ready").waitFor({ timeout: 60_000 });
  const sw = page.getByTestId("workspace-Maintenance");
  if ((await sw.getAttribute("aria-checked")) !== "true") await sw.click();
  await quiet(page);
  const cdp = await ctx.newCDPSession(page);
  out.navigation = await navigation(page, cdp, PAGES);
  // Frame timing while scrolling the two largest lists: equipment (every live record) and all work orders.
  out.frames = {};
  for (const [mode, rate] of [["plain", 1], ["cpu_x4", 4]]) {
    await cdp.send("Emulation.setCPUThrottlingRate", { rate });
    await navigate(page, "/maintenance/equipment-care");
    out.frames[`equipment-care ${mode}`] = frameStats(await scrollFrames(page));
    await navigate(page, "/maintenance/work-orders");
    await page.getByTestId("wo-filter-status").selectOption("all");
    await quiet(page);
    out.frames[`work-orders (All) ${mode}`] = frameStats(await scrollFrames(page));
  }
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: 1 });
  // One trace: navigating to the slowest page (by settled p50, plain).
  const slowest = Object.entries(out.navigation.plain).filter(([, v]) => typeof v === "object").sort((a, b) => b[1].settled.p50 - a[1].settled.p50)[0][0];
  const away = PAGES.find((p) => p !== slowest);
  await navigate(page, away);
  const tracePath = path.join(OUT_DIR, `${LABEL}-trace.json`);
  await browser.startTracing(page, { path: tracePath, screenshots: true });
  out.trace = { route: slowest, nav: await navigate(page, slowest), file: path.relative(ROOT, tracePath) };
  await browser.stopTracing();
  if (WORKFORCE) await workforcePart(page, cdp, api, out);
  await browser.close();
}

(async () => {
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const anon = await request.newContext({ baseURL: BASE });
  const out = {
    label: LABEL, when: new Date().toISOString(), base: BASE,
    host: { cpu: os.cpus()[0].model, cores: os.cpus().length, memory_gb: Math.round(os.totalmem() / 2 ** 30), os: `${os.type()} ${os.release()}`, node: process.version },
    cache: `server: ${WARM} discarded warm-up requests per endpoint, then ${SAMPLES} timed sequential requests on one keep-alive connection; browser: navigations after the app's first load, HTTP cache on`,
  };
  if (SEED) out.seed = await seed(anon);
  const { username, token } = await signIn(anon);
  const api = await request.newContext({ baseURL: BASE, extraHTTPHeaders: { authorization: `Bearer ${token}` } });
  const worker = (await (await api.get("/api/workers")).json())[0]?.id;
  const LISTS = [
    "/maintenance/dashboard", "/maintenance/zones", "/maintenance/alerts", "/maintenance/alerts/critical",
    "/maintenance/concerns", "/maintenance/concerns?active=true", "/maintenance/concerns?active=false",
    "/maintenance/inspections", "/maintenance/work-orders", "/maintenance/work-orders?open=true", "/maintenance/work-orders?status=Closed", "/maintenance/assets",
    "/maintenance/pm/plans", "/maintenance/pm/occurrences", "/maintenance/forms", "/maintenance/occurrences", "/maintenance/coverage",
    "/maintenance/monitors", "/maintenance/templates", "/maintenance/schedules", "/maintenance/incidents", "/maintenance/turnovers",
    "/maintenance/consolidations", "/maintenance/snapshots", `/maintenance/work-logs?worker=${worker}`,
  ];
  // The sweeps first, so the alert lists are timed with their alerts in place.
  out.sweep = [];
  for (let i = 0; i < 6; i++) {
    const t = performance.now();
    const r = await api.post("/api/maintenance/alerts/sweep");
    out.sweep.push({ ms: Math.round(performance.now() - t), status: r.status(), summary: r.ok() ? (await r.json()).summary : await r.text() });
    console.log("sweep", out.sweep[i]);
  }
  out.api = {};
  for (const p of LISTS) {
    out.api[p.replace(/worker=[\w-]+/, "worker=<first>")] = await timeApi(api, p);
    const v = out.api[p.replace(/worker=[\w-]+/, "worker=<first>")];
    console.log(`${p.slice(0, 48).padEnd(48)} ${v.status} rows=${String(v.rows).padStart(5)} ${String(v.bytes).padStart(9)}B p50=${v.p50} p95=${v.p95} max=${v.max}`);
  }
  out.dataset = Object.fromEntries(Object.entries(out.api).filter(([, v]) => v.rows !== null).map(([k, v]) => [k, v.rows]));
  if (BROWSER) await browserPart(out, username, api);
  const file = path.join(OUT_DIR, `${LABEL}.json`);
  fs.writeFileSync(file, JSON.stringify(out, null, 1));
  console.log(JSON.stringify({ navigation: out.navigation, frames: out.frames, trace: out.trace, workforce: out.workforce }, null, 1));
  console.log(`written: ${path.relative(ROOT, file)}`);
})().catch((e) => { console.error(e); process.exit(1); });
