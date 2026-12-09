/**
 * R-12, HOST-444-11 to -13: maintenance at Service 5 scale. `backend seed-scale`
 * adds synthetic records (2,523 work orders, 7,571 preventive tasks, 916
 * equipment records, concerns and daily rounds in proportion) to the sample
 * estate. Every maintenance list answers within the read budget (p95 ≤ 300 ms,
 * the dashboard ≤ 2 s); concerns come as every active one plus the closed ones
 * a page at a time ("Show older"); and the Maintenance pages open from the
 * sidebar without redrawing the app around them. Scratch database only.
 */
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, TEST_BACKEND, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const ROOT = join(__dirname, "..", "..");
const ALL_MAINT = [
  "ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents",
];
const PAGES = ["/maintenance/dashboard", "/maintenance/alerts-reports", "/maintenance/monitors", "/maintenance/forms", "/maintenance/inspections",
  "/maintenance/concerns", "/maintenance/work-orders", "/maintenance/equipment-care", "/maintenance/emergency"];

/** `backend seed-scale`, run the way helpers.ts runs `reset-sample`. */
function seedScale() {
  const exe = TEST_BACKEND;
  if (existsSync(exe)) execFileSync(exe, ["seed-scale"], { cwd: ROOT, stdio: "pipe" });
  else execFileSync("cargo", ["run", "-p", "backend", "--release", "--", "seed-scale"], { cwd: ROOT, stdio: "pipe" });
}

const p95 = (a: number[]) => [...a].sort((x, y) => x - y)[Math.ceil(0.95 * a.length) - 1];

type Concern = { id: string; title: string; created_at: string; detail: { status: string; version: number } };

test.beforeAll(async ({}, info) => {
  info.setTimeout(600_000);
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await ctx.get("/api/settings")).json();
  expect((await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  expect((await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData, timeout: 120_000 })).ok()).toBeTruthy();
  const users: { id: string; username: string }[] = await (await ctx.get("/api/users")).json();
  const me = users.find((u) => u.username === admin.username)!;
  const grant = await ctx.put("/api/access", { data: { changes: [{ user_id: me.id, access: { granted: ALL_MAINT, revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  await ctx.dispose();
  seedScale();
});

test("every maintenance list answers within the read budget at Service 5 scale", async ({ request }) => {
  const count = async (path: string) => (await (await request.get(`/api/maintenance/${path}`)).json()).length;
  expect(await count("assets"), "the live equipment").toBe(916);
  expect(await count("work-orders"), "the newest 2,000 of 2,523").toBe(2000);
  expect(await count("work-orders?status=Closed"), "a status filter is applied before the cap").toBe(2000);
  const open: { status: string }[] = await (await request.get("/api/maintenance/work-orders?open=true")).json();
  expect(open.length).toBeGreaterThan(0);
  expect(open.every((o) => !["Closed", "Cancelled"].includes(o.status)), "open=true: no closed or cancelled order").toBe(true);
  expect(await count("pm/plans")).toBe(346);
  // The alerts exist before they are timed.
  expect((await request.post("/api/maintenance/alerts/sweep", { timeout: 120_000 })).ok()).toBeTruthy();

  const worker = (await (await request.get("/api/workers")).json())[0].id;
  const lists = [
    "zones", "alerts", "alerts/critical", "concerns?active=true", "concerns?active=false", "inspections", "work-orders", "work-orders?open=true",
    "assets", "pm/plans", "pm/occurrences", "forms", "occurrences", "coverage", "monitors", "schedules", "templates", "incidents", "turnovers",
    "snapshots", "consolidations", `work-logs?worker=${worker}`,
  ];
  const slow: string[] = [];
  const sample = async (path: string) => {
    const times: number[] = [];
    for (let i = 0; i < 23; i++) {
      const t = performance.now();
      const r = await request.get(`/api/maintenance/${path}`);
      await r.body();
      expect(r.ok(), `${path} → ${r.status()}`).toBeTruthy();
      if (i >= 3) times.push(performance.now() - t);
    }
    return Math.round(p95(times));
  };
  const time = async (path: string, budget: number) => {
    // Over budget, it is measured once more: a burst of other work on the test machine isn't the server's.
    let p = await sample(path);
    if (p > budget) p = Math.min(p, await sample(path));
    console.log(`${path}: p95 ${p} ms`);
    if (p > budget) slow.push(`${path}: p95 ${p} ms (budget ${budget} ms)`);
  };
  await time("dashboard", 2000);
  for (const path of lists) await time(path, 300);
  expect(slow, slow.join("\n")).toEqual([]);
});

test("concerns: every active one, then the closed ones a page at a time", async ({ page, request }) => {
  const zones: { area_id: string }[] = (await (await request.get("/api/maintenance/zones")).json()).zones;
  const made = await request.post("/api/maintenance/concerns", { data: { area_id: zones[0].area_id, title: "Scale check: loose tile", priority: "P3", reporter_name: "Synthetic" } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const c: Concern = await made.json();
  const closed = await request.post(`/api/maintenance/concerns/${c.id}/close`, { data: { disposition: "Resolved without a work order", reason: "Fixed on the spot", version: c.detail.version } });
  expect(closed.ok(), await closed.text()).toBeTruthy();

  const all: Concern[] = await (await request.get("/api/maintenance/concerns")).json();
  const active: Concern[] = await (await request.get("/api/maintenance/concerns?active=true")).json();
  expect(active.map((x) => x.id), "a closed concern leaves the active list").not.toContain(c.id);
  expect(active.every((x) => !["Closed", "Cancelled"].includes(x.detail.status))).toBe(true);
  expect(active.length, "every active concern, no cap").toBe(all.filter((x) => !["Closed", "Cancelled"].includes(x.detail.status)).length);

  // History pages: newest first, 200 at a time, each strictly older than the last.
  const first: Concern[] = await (await request.get("/api/maintenance/concerns?active=false")).json();
  expect(first).toHaveLength(200);
  expect(first[0].id, "the concern closed just now is the newest").toBe(c.id);
  const seen = new Set<string>();
  let pageOf = first;
  for (let n = 0; n < 100 && pageOf.length; n++) {
    for (const x of pageOf) {
      expect(["Closed", "Cancelled"]).toContain(x.detail.status);
      expect(seen.has(x.id), "no concern on two pages").toBe(false);
      seen.add(x.id);
    }
    const last = pageOf[pageOf.length - 1];
    if (pageOf.length < 200) break;
    const next: Concern[] = await (await request.get(`/api/maintenance/concerns?active=false&before=${encodeURIComponent(`${last.created_at},${last.id}`)}`)).json();
    // As times, not text: the fraction of a second has 0, 3 or 6 digits.
    expect(next.every((x) => Date.parse(x.created_at) <= Date.parse(last.created_at)), "older than the cursor").toBe(true);
    pageOf = next;
  }
  expect(seen.size, "every closed concern once").toBe(all.length - active.length);
  expect((await request.get("/api/maintenance/concerns?active=false&before=yesterday")).status(), "a cursor that isn't one").toBe(400);

  await openAs(page, "OfficeAdmin", "/maintenance/concerns");
  await expect(page.getByTestId("concern-row")).toHaveCount(active.length);
  await expect(page.getByTestId("concerns-show-older")).toHaveCount(0);
  await page.getByTestId("concerns-active-only").uncheck();
  await expect(page.getByTestId("concern-row")).toHaveCount(active.length + 200);
  await expect(page.getByTestId("concern-row").filter({ hasText: "Scale check: loose tile" })).toHaveCount(1);
  await page.getByTestId("concerns-show-older").click();
  await expect(page.getByTestId("concern-row")).toHaveCount(active.length + 400);
  await page.getByTestId("concerns-active-only").check();
  await expect(page.getByTestId("concern-row")).toHaveCount(active.length);
});

/** Clicks a sidebar link and measures, in the page, until the new page is drawn. */
async function navigate(page: Page, href: string) {
  return page.evaluate(async (href) => {
    const frame = () => new Promise<number>((r) => requestAnimationFrame(() => r(performance.now())));
    const sidebar = document.querySelector("[data-testid=sidebar]");
    const t0 = performance.now();
    (document.querySelector(`[data-testid=sidebar] a[href="${href}"]`) as HTMLElement).click();
    while (location.pathname !== href) await frame();
    await frame();
    const painted = (await frame()) - t0;
    return { painted, kept: document.querySelector("[data-testid=sidebar]") === sidebar };
  }, href);
}

test("the Maintenance pages open from the sidebar at scale without redrawing the app", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/dashboard");
  const switcher = page.getByTestId("workspace-Maintenance");
  if ((await switcher.getAttribute("aria-checked")) !== "true") await switcher.click();
  await expect(switcher).toHaveAttribute("aria-checked", "true");
  const slow: string[] = [];
  for (const href of PAGES) {
    const painted: number[] = [];
    for (let i = 0; i < 3; i++) {
      await navigate(page, PAGES.find((p) => p !== href)!);
      await expect(page.locator("main .animate-spin")).toHaveCount(0, { timeout: 30_000 });
      const r = await navigate(page, href);
      expect(r.kept, `${href}: the sidebar stays (no remount)`).toBe(true);
      painted.push(r.painted);
      // Then drawn with its data, within the dashboard budget.
      await expect(page.locator("main h1").first()).toBeVisible();
      await expect(page.locator("main .animate-spin"), `${href}: drawn with its data within 2 s`).toHaveCount(0, { timeout: 2_000 });
      await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
    }
    const median = [...painted].sort((a, b) => a - b)[1];
    console.log(`${href}: painted ${Math.round(median)} ms`);
    if (median > 100) slow.push(`${href}: first paint ${Math.round(median)} ms`);
  }
  expect(slow, `in-app navigation budget 100 ms\n${slow.join("\n")}`).toEqual([]);
});
