/**
 * Phase 27 / B2: the Construction Projects page, on the guarded sample database.
 * - `GET /api/construction/portfolio` lists exactly the projects a person reaches (grant, zone, team), in one request.
 * - Favourites and saved views are per account, versioned (a stale save is refused), and survive a reload.
 * - A new project can start from a template: its phases must match, and it needs "Plan activities & templates".
 * - The page: category tabs, search, a row that opens in place (its own button, not the project link),
 *   later-batch figures shown as "Not available yet", and the Projects link only for people with the grant.
 * Helpers follow 72-construction-foundation.spec.ts.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "portfolio passphrase 2026";

let office: APIRequestContext;
let admin: User, planner: User, reader: User, member: User, outsider: User, vip: User;
let area: string, personnel: unknown;
let teamed: string, renovation: string;

async function call(u: User, method: "GET" | "POST" | "PUT" | "DELETE", path: string, data?: unknown) {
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

async function account(username: string, role: string, assigned_area_ids: string[] = []): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids, is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

const form = (o: Record<string, unknown> = {}) => ({
  domain: "Construction", area_id: area, stream: "CapitalProject", title: "B2 project", description: "Synthetic", status: "InProgress",
  target_deadline: new Date(Date.now() + 30 * 86_400_000).toISOString(), personnel,
  phases: [{ id: null, phase_name: "Excavation", weight_percentage: 40 }, { id: null, phase_name: "Concrete", weight_percentage: 60 }],
  ...o,
});

const ids = (rows: { id: string }[]) => rows.map((r) => r.id);

async function openPage(page: Page, path: string) {
  const res = await page.request.post("/api/auth/login", { data: { username: planner.username, password: OWN } });
  expect(res.ok(), await res.text()).toBeTruthy();
  await page.goto(path);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  planner = await account("cp73.planner", "OfficeAdmin");
  reader = await account("cp73.reader", "OfficeStaff", [area]);
  member = await account("cp73.member", "OfficeStaff", [area]);
  outsider = await account("cp73.outsider", "OfficeStaff", [area]);
  vip = await userFor(office, "VipClient");
  await grant(planner, ["ViewConstructionProgress", "ManageConstructionSchedule", "ViewProgressAudit"]);
  await grant(reader, ["AccessConstruction", "ViewConstructionProgress"]);
  await grant(member, ["AccessConstruction", "ViewConstructionProgress"]);
  await grant(outsider, ["AccessConstruction"]);
  [planner, reader, member, outsider] = await Promise.all([planner, reader, member, outsider].map((u) => signIn(u.username, OWN)));

  const a = await office.post("/api/work-items", { data: form({ title: "B2 teamed slab" }) });
  expect(a.ok(), await a.text()).toBeTruthy();
  teamed = (await a.json()).id;
  const b = await office.post("/api/work-items", { data: form({ title: "B2 chapel renovation", category: "Renovation" }) });
  expect(b.ok(), await b.text()).toBeTruthy();
  renovation = (await b.json()).id;
  const team = await call(planner, "POST", `/api/construction/projects/${teamed}/members`, { user_id: member.id, role: "Viewer" });
  expect(team.status, team.text).toBe(200);
});

test("the list shows exactly the projects each person reaches", async () => {
  const all = await call(planner, "GET", "/api/construction/portfolio");
  expect(all.status, all.text).toBe(200);
  const rows = all.json().rows;
  expect(ids(rows)).toEqual(expect.arrayContaining([teamed, renovation]));
  expect(rows.every((r: { category: string }) => ["Construction", "Renovation", "Remediation"].includes(r.category))).toBeTruthy();
  const slab = rows.find((r: { id: string }) => r.id === teamed);
  expect(slab).toMatchObject({ title: "B2 teamed slab", phases_total: 2, phases_done: 0, current_phase: "Excavation", progress: 0 });
  expect(JSON.stringify(slab), "no prices in a row (D3)").not.toMatch(/price|cost|amount/i);

  const theirs = ids((await call(reader, "GET", "/api/construction/portfolio")).json().rows);
  expect(theirs, "without a team, the zone decides").toContain(renovation);
  expect(theirs, "with a team, only its members").not.toContain(teamed);
  for (const id of theirs) {
    expect((await call(reader, "GET", `/api/construction/projects/${id}/activities`)).status, "every listed project opens").toBe(200);
  }
  expect(ids((await call(member, "GET", "/api/construction/portfolio")).json().rows)).toEqual(expect.arrayContaining([teamed, renovation]));
  expect((await call(outsider, "GET", "/api/construction/portfolio")).status, "the workspace alone is not enough").toBe(403);
  expect((await call(vip, "GET", "/api/construction/portfolio")).status, "not the owner yet (D9)").toBe(403);
  expect((await call(admin, "GET", "/api/construction/portfolio")).status, "off until granted").toBe(403);
});

test("favourites and saved views are per account and versioned", async () => {
  const before = (await call(reader, "GET", "/api/construction/portfolio")).json().prefs;
  expect(before).toEqual({ favorites: [], views: [], version: 0 });
  const saved = await call(reader, "PUT", "/api/construction/portfolio/prefs", {
    favorites: [renovation, renovation], views: [{ name: " Renovations ", category: "Renovation", query: "", sort: "Name", show: "Active", favorites_only: false }], version: 0,
  });
  expect(saved.status, saved.text).toBe(200);
  expect(saved.json()).toMatchObject({ favorites: [renovation], version: 1 });
  expect(saved.json().views[0].name).toBe("Renovations");
  const stale = await call(reader, "PUT", "/api/construction/portfolio/prefs", { favorites: [], views: [], version: 0 });
  expect(stale.status, "another device's newer save wins").toBe(409);
  const twice = await call(reader, "PUT", "/api/construction/portfolio/prefs", { favorites: [], views: [{ name: "A" }, { name: "a" }], version: 1 });
  expect(twice.status, twice.text).toBe(400);
  expect((await call(member, "GET", "/api/construction/portfolio")).json().prefs.favorites, "someone else's are their own").toEqual([]);
  expect((await call(reader, "GET", "/api/construction/portfolio")).json().prefs.version).toBe(1);
});

test("a new project starts from a template only with matching phases and the planning grant", async () => {
  const slug = `b2-house-${Date.now()}`;
  const items = [
    { phase_name: "Ground", phase_weight: 30, code: "EXC", name: "Excavate", unit: "m3", method: "Quantity", planned: 500_000, weight_e4: 500_000 },
    { phase_name: "Ground", phase_weight: 30, code: "BKF", name: "Backfill", unit: "", method: "Milestone", planned: 10_000, weight_e4: 500_000 },
    { phase_name: "Frame", phase_weight: 70, code: "COL", name: "Columns", unit: "pcs", method: "Quantity", planned: 120_000, weight_e4: 1_000_000 },
  ];
  const t = await call(planner, "POST", "/api/construction/templates", { slug, name: "B2 house", category: "Renovation", items });
  expect(t.status, t.text).toBe(200);
  const template = t.json();
  const phases = [{ id: null, phase_name: "Ground", weight_percentage: 30 }, { id: null, phase_name: "Frame", weight_percentage: 70 }];

  const wrong = await call(planner, "POST", "/api/work-items", form({ title: "B2 from template", phases: [{ id: null, phase_name: "Ground", weight_percentage: 50 }, { id: null, phase_name: "Frame", weight_percentage: 50 }], template_id: template.id }));
  expect(wrong.status, "the phases must match the template").toBe(400);
  const noGrant = await office.post("/api/work-items", { data: form({ title: "B2 from template", phases, template_id: template.id }) });
  expect(noGrant.status(), "applying a template writes a plan").toBe(403);

  const made = await call(planner, "POST", "/api/work-items", form({ title: "B2 from template", category: "Renovation", phases, template_id: template.id }));
  expect(made.status, made.text).toBe(200);
  const plan = (await call(planner, "GET", `/api/construction/projects/${made.json().id}/activities`)).json();
  expect(plan.mode, "still counted by phases until it is switched").toBe("Phases");
  expect(plan.phases.map((p: { activities: { source: string }[] }) => p.activities.filter((a) => a.source === "Plan").length)).toEqual([2, 1]);
  const trail = await call(planner, "GET", `/api/construction/projects/${made.json().id}/audit`);
  expect(trail.status, trail.text).toBe(200);
  expect(trail.json().some((e: { action: string }) => e.action === "applied")).toBeTruthy();
});

test("the Projects page: tabs, search, a row that opens in place, favourites", async ({ page }) => {
  await openPage(page, "/");
  await page.getByRole("link", { name: "Projects", exact: true }).first().click();
  await expect(page).toHaveURL(/\/construction\/projects$/);
  await expect(page.getByRole("navigation", { name: "Breadcrumb" })).toContainText("Projects");
  const list = page.getByTestId("project-list");
  await expect(list).toBeVisible();
  const slab = list.getByTestId("project-row").filter({ hasText: "B2 teamed slab" });
  await expect(slab).toHaveCount(1);
  await expect(slab.getByRole("progressbar")).toHaveAttribute("aria-label", /B2 teamed slab: 0% complete/);

  await page.getByTestId("tab-Renovation").click();
  await expect(list.getByTestId("project-row").filter({ hasText: "B2 chapel renovation" })).toHaveCount(1);
  await expect(list.getByTestId("project-row").filter({ hasText: "B2 teamed slab" })).toHaveCount(0);
  await page.getByTestId("tab-All").click();
  await page.getByTestId("project-search").fill("teamed");
  await expect(list.getByTestId("project-row")).toHaveCount(1);

  const toggle = slab.getByTestId("disclosure");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(page, "opening a row does not navigate").toHaveURL(/\/construction\/projects$/);
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  const details = slab.getByTestId("project-details");
  await expect(details.getByTestId("detail-phase")).toHaveCount(2);
  await expect(details.getByTestId("not-available")).toHaveCount(3);
  await expect(details).not.toContainText(/ETA|days left/i);

  const star = slab.getByTestId("project-favourite");
  await expect(star).toHaveAttribute("aria-pressed", "false");
  const saved = page.waitForResponse((r) => r.url().includes("/portfolio/prefs") && r.request().method() === "PUT");
  await star.click();
  await expect(star).toHaveAttribute("aria-pressed", "true");
  expect((await saved).status()).toBe(200);
  await page.reload();
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await page.getByTestId("project-favourites-only").check();
  await expect(page.getByTestId("project-list").getByTestId("project-row")).toHaveCount(1);
  await expect(page.getByTestId("project-list")).toContainText("B2 teamed slab");

  await page.getByTestId("save-view").click();
  await page.getByTestId("view-name").fill("Starred");
  await page.getByTestId("view-save").click();
  await expect(page.getByTestId("saved-view").filter({ hasText: "Starred" })).toHaveCount(1);

  await page.getByTestId("project-list").getByTestId("project-open").first().click();
  await expect(page).toHaveURL(new RegExp(`/projects/${teamed}$`));
});

test("the page and its link stay hidden without the grant", async ({ page }) => {
  const res = await page.request.post("/api/auth/login", { data: { username: outsider.username, password: OWN } });
  expect(res.ok()).toBeTruthy();
  await page.goto("/construction/projects");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.getByText("You can't see construction progress yet")).toBeVisible();
  await expect(page.getByRole("link", { name: "Projects", exact: true })).toHaveCount(0);
});

test("the skip link jumps to the page", async ({ page }) => {
  await openPage(page, "/construction/projects");
  await page.keyboard.press("Tab");
  const skip = page.getByTestId("skip-link");
  await expect(skip).toBeFocused();
  await skip.press("Enter");
  await expect(page.locator("main#main-content")).toBeFocused();
});
