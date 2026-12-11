/**
 * Phase 10: the Residential dashboard, zones and rooms over the imported (synthetic) history.
 * Both new permissions start off for every role; the VIP and a Maytungkulin can never hold them.
 * Every count opens exactly the records it counts; room labels and people appear only on a zone page.
 * Synthetic accounts and the guarded, disposable sample database only (the sample estate includes the
 * Phase 09 synthetic Residential export).
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, DEMO_PASSWORD, User, expect, openAs, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const FIRST = "first-password-2026";
const OWN = "residential passphrase 2026";
const API = "/api/maintenance/residential";
type Design = "Classic" | "GoldenGate";

let office: APIRequestContext;
let admin: User, vip: User, ana: User, worker: User;
let area: string;

async function call(u: User, method: "GET" | "POST" | "PUT", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

async function grant(u: User, granted: string[]) {
  const r = await office.put("/api/access", { data: { changes: [{ user_id: u.id, access: { granted, revoked: [] } }] } });
  expect(r.ok(), await r.text()).toBeTruthy();
}

async function ok(p: ReturnType<APIRequestContext["get"]>) {
  const r = await p;
  expect(r.ok(), await r.text()).toBeTruthy();
  return r.json();
}

async function account(username: string, role: string, extra: Record<string, unknown> = {}): Promise<User> {
  await ok(office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, ...extra } }));
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

async function setLook(design: Design) {
  const r = await office.put("/api/auth/appearance", { data: { design, color: "Light", window: "FullScreen" } });
  expect(r.status(), await r.text()).toBe(204);
}

function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400) problems.push(`${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`);
  });
  return problems;
}

async function ready(page: Page) {
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  const main = page.locator("main").first();
  await expect(main).toBeVisible();
  await expect(main.locator("svg.animate-spin, [aria-busy=true]")).toHaveCount(0);
  await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
}

const overview = async (u: User, window = "7d") => (await call(u, "GET", `${API}/overview?window=${window}`)).json();
const zoneIdOf = async (name: string): Promise<string> => (await overview(admin)).zones.find((z: { name: string }) => z.name === name).id;

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  vip = await userFor(office, "VipClient");
  ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  const w = await ok(office.post("/api/workers", {
    data: { name: "Residential Worker", a_number: "99531", phone: "", trade: "Mason", department: "Job-site Construction", area: "", work_area_id: area, project_group: "", group_role: "Member", status: "Present", archived: false },
  }));
  worker = await account("residential.worker", "Maytungkulin", { worker_id: w.id });
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

test("default denial: 403 on the API for every role, and the Residential signpost stays disabled", async ({ browser }) => {
  for (const [who, u] of [["office admin", admin], ["site monitor", ana], ["vip", vip], ["maytungkulin", worker]] as const) {
    for (const path of ["/overview", "/items?kpi=blocked", "/review"]) expect((await call(u, "GET", `${API}${path}`)).status, `${who} ${path}`).toBe(403);
  }
  expect((await call(admin, "POST", `${API}/review/${"0".repeat(8)}-0000-0000-0000-${"0".repeat(12)}/resolve`, { resolution: "x" })).status).toBe(403);
  const me = await call(admin, "GET", "/api/auth/me");
  expect(me.json().permissions).not.toContain("ViewResidential");
  // The page itself is open to a Maintenance reader, but Residential stays a disabled signpost.
  await grant(admin, ["ViewMaintenance"]);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/maintenance/dashboard");
  await ready(page);
  await expect(page.getByRole("button", { name: "Residential Maintenance" })).toBeDisabled();
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

for (const design of ["Classic", "GoldenGate"] as const) {
  test(`after a grant the overview, counts, zones, rooms and work read honestly (${design})`, async ({ browser }) => {
    await setLook(design);
    await grant(admin, ["ViewMaintenance", "ViewResidential", "ManageResidential"]);
    const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    const problems = watch(page);
    await openAs(page, "OfficeAdmin", "/maintenance/dashboard");
    await ready(page);
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    // The signpost is now a real link.
    await page.getByTestId("category-residential").click();
    await expect(page).toHaveURL(/\/maintenance\/residential$/);
    await ready(page);

    // Freshness; since Phase 11 every count is tracked, Critical and Monitoring due included.
    await expect(page.getByTestId("res-freshness")).toContainText("Snapshot exported");
    await expect(page.getByTestId("res-freshness")).toContainText("imported");
    for (const key of ["critical", "monitoring_due"]) {
      const card = page.locator(`[data-testid=res-kpi][data-kpi=${key}]`);
      await expect(card).not.toContainText("Not tracked yet");
      await expect(card).not.toHaveAttribute("data-count", "none");
    }

    // Every card opens a list as long as the card says.
    const cards = page.locator("[data-testid=res-kpi]:not([data-count=none])");
    const n = await cards.count();
    expect(n).toBe(8);
    for (let i = 0; i < n; i++) {
      const card = page.locator("[data-testid=res-kpi]:not([data-count=none])").nth(i);
      const count = Number(await card.getAttribute("data-count"));
      await card.click();
      await expect(page.getByTestId("res-items-total")).toHaveAttribute("data-total", String(count));
      await expect(page.getByTestId("res-item")).toHaveCount(Math.min(count, 50));
      await page.getByTestId("res-back").click();
      await ready(page);
    }

    // The window is remembered, and the matrix opens a zone.
    await page.getByTestId("res-window-30d").click();
    await expect(page.getByTestId("res-window-30d")).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByTestId("res-matrix")).toContainText("Unmapped / historical");
    const row = page.locator("[data-testid=res-zone-row][data-zone='Zone One']");
    await row.getByTestId("res-zone-open").click();
    await expect(page.getByTestId("res-zone-name")).toHaveText("Zone One");
    await page.getByTestId("tab-Rooms").click();
    await expect(page.getByTestId("res-room").first()).toContainText("R-10");
    await page.getByTestId("tab-Work").click();
    await expect(page.getByTestId("res-order").first()).toContainText("Imported, not verified");
    await page.getByTestId("tab-History").click();
    await expect(page.getByTestId("res-event").first()).toBeVisible();
    // The overview itself names no room and no person.
    await page.getByTestId("res-back").click();
    await ready(page);
    await expect(page.getByTestId("res-overview")).not.toContainText(/R-10\d|Tech A|Guard B/);
    expect(problems, problems.join("\n")).toEqual([]);
    await context.close();
  });
}

test("the overview counts: zone rows plus the bucket equal each global count", async () => {
  const o = await overview(admin, "30d");
  const tracked = o.kpis.filter((k: { count: number | null }) => k.count !== null);
  expect(tracked.map((k: { key: string }) => k.key)).toEqual(["due", "past_date_plans", "blocked", "unverified", "asset_exceptions", "data_quality", "critical", "monitoring_due"]);
  for (const k of tracked) {
    const sum = o.zones.reduce((s: number, z: { counts: Record<string, number> }) => s + z.counts[k.key], 0);
    expect(sum, k.key).toBe(k.count);
    const items = (await call(admin, "GET", `${API}/items?kpi=${k.key}&window=30d&limit=200`)).json();
    expect(items.total, k.key).toBe(k.count);
    expect(items.items, k.key).toHaveLength(k.count);
  }
  expect(o.kpis.filter((k: { count: number | null }) => k.count === null)).toHaveLength(0);
  expect((await call(admin, "GET", `${API}/overview?window=1y`)).status).toBe(400);
});

test("a zone-scoped Site Monitor sees only linked zones; linking a zone makes it appear", async ({ browser }) => {
  await setLook("Classic");
  await grant(ana, ["ViewResidential"]);
  ana = await signIn(ana.username, DEMO_PASSWORD); // saving access may end the old session
  const before = await overview(ana);
  expect(before.zones, "no zone is linked to a map zone yet").toEqual([]);
  const one = await zoneIdOf("Zone One");
  expect((await call(ana, "GET", `${API}/zones/${one}`)).status, "an unlinked zone is hidden like any record").toBe(404);
  expect((await call(ana, "PUT", `${API}/zones/${one}/area`, { spatial_area_id: area, reason: "x" })).status, "linking needs ManageResidential").toBe(403);

  // Linking needs a reason, and a live map zone.
  expect((await call(admin, "PUT", `${API}/zones/${one}/area`, { spatial_area_id: area, reason: "  " })).status).toBe(400);
  expect((await call(admin, "PUT", `${API}/zones/${one}/area`, { spatial_area_id: "00000000-0000-0000-0000-000000000000", reason: "Wrong id" })).status).toBe(400);
  const linked = await call(admin, "PUT", `${API}/zones/${one}/area`, { spatial_area_id: area, reason: "Zone One is the garden cottage" });
  expect(linked.status, linked.text).toBe(200);

  const after = await overview(ana);
  expect(after.zones.map((z: { name: string }) => z.name)).toEqual(["Zone One"]);
  expect(after.zones.some((z: { id: string | null }) => z.id === null), "no bucket for a zone-scoped person").toBe(false);
  const detail = (await call(ana, "GET", `${API}/zones/${one}`)).json();
  expect(detail.rooms.length).toBeGreaterThan(0);
  expect(detail.timeline.every((t: { actor: string }) => t.actor === "Restricted"), "people are named only for those who set Residential up").toBe(true);
  const two = await zoneIdOf("Zone Two");
  expect((await call(ana, "GET", `${API}/zones/${two}`)).status).toBe(404);
  const items = (await call(ana, "GET", `${API}/items?kpi=unverified&limit=200`)).json();
  expect(items.items.length).toBeGreaterThan(0);
  expect(items.items.every((i: { zone_id: string }) => i.zone_id === one)).toBe(true);
  // The office sees the people.
  const full = (await call(admin, "GET", `${API}/zones/${one}`)).json();
  expect(full.timeline.map((t: { actor: string }) => t.actor).join(" ")).toContain("Tech A");

  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openAs(page, "SiteMonitor", "/maintenance/residential", "Ana");
  await ready(page);
  await expect(page.getByTestId("res-zone-row")).toHaveCount(1);
  await expect(page.locator("[data-testid=res-zone-row]").first()).toHaveAttribute("data-zone", "Zone One");
  // Unlinking is audited and takes the zone away again.
  expect((await call(admin, "PUT", `${API}/zones/${one}/area`, { spatial_area_id: null, reason: "Test cleanup" })).status).toBe(200);
  expect((await overview(ana)).zones).toEqual([]);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("the zone page links a zone to the map with a reason (the control needs ManageResidential)", async ({ browser }) => {
  await setLook("Classic");
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  const three = await zoneIdOf("Zone Three");
  await openAs(page, "OfficeAdmin", `/maintenance/residential/zones/${three}`);
  await ready(page);
  await page.getByTestId("res-link").click();
  await expect(page.getByTestId("res-link-save"), "a reason is required").toBeDisabled();
  await page.getByTestId("res-area").selectOption({ index: 1 });
  await page.getByTestId("res-reason").fill("Matches the map");
  await page.getByTestId("res-link-save").click();
  await expect(page.getByTestId("res-zone-area")).not.toContainText("Not linked");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("resolving a review item needs a reason and removes it from the open queue", async ({ browser }) => {
  await setLook("Classic");
  const open = async () => (await call(admin, "GET", `${API}/review?status=Open`)).json();
  const before = await open();
  expect(before.length).toBeGreaterThan(0);
  expect((await call(admin, "POST", `${API}/review/${before[0].id}/resolve`, { resolution: " " })).status, "a reason is required").toBe(400);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/maintenance/residential/review");
  await ready(page);
  await expect(page.getByTestId("res-review-item")).toHaveCount(before.length);
  await page.getByTestId("res-filter-rule").selectOption(before[0].rule);
  await page.getByTestId("res-resolve").first().click();
  await expect(page.getByTestId("res-resolve-save")).toBeDisabled();
  await page.getByTestId("res-resolution").fill("Checked against the paper record");
  await page.getByTestId("res-resolve-save").click();
  await expect.poll(async () => (await open()).length).toBe(before.length - 1);
  const resolved = (await call(admin, "GET", `${API}/review?status=Resolved`)).json();
  expect(resolved.map((r: { resolution: string }) => r.resolution)).toContain("Checked against the paper record");
  expect((await call(admin, "POST", `${API}/review/${resolved[0].id}/resolve`, { resolution: "again" })).status, "already resolved").toBe(409);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("the owner and a Maytungkulin get 403 even when the permissions are ticked", async () => {
  await grant(vip, ["ViewResidential", "ManageResidential"]);
  const owner = await signIn(vip.username, DEMO_PASSWORD);
  expect((await call(owner, "GET", "/api/auth/me")).json().permissions).not.toContain("ViewResidential");
  expect((await call(owner, "GET", `${API}/overview`)).status).toBe(403);
  const one = await zoneIdOf("Zone One");
  expect((await call(owner, "PUT", `${API}/zones/${one}/area`, { spatial_area_id: null, reason: "x" })).status).toBe(403);
  await grant(worker, ["ViewResidential", "ManageResidential"]);
  const w = await signIn("residential.worker", OWN);
  expect((await call(w, "GET", `${API}/overview`)).status).toBe(403);
});
