/**
 * Every Maintenance page, opened from the sidebar on the sample estate with a
 * little maintenance work in it: each page and each of its tabs shows its
 * heading without a script error, a console error, a failed request or an
 * error message. The Office Admin sees all nine pages, a Site Monitor the
 * eight without incident access (her own zones only), and the owner none.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const ALL_MAINT = [
  "ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents",
];
const MONITOR = ["ViewMaintenance", "ReviewInspections", "VerifyWork"];
const NIL = "00000000-0000-0000-0000-000000000000";

/** Sidebar label (also the page heading) and address. */
const PAGES = [
  { label: "Dashboard", path: "/maintenance/dashboard" },
  { label: "Alerts & reports", path: "/maintenance/alerts-reports" },
  { label: "Monitor assignments", path: "/maintenance/monitors" },
  { label: "Paper forms", path: "/maintenance/forms" },
  { label: "Inspections", path: "/maintenance/inspections" },
  { label: "Concerns", path: "/maintenance/concerns" },
  { label: "Work orders", path: "/maintenance/work-orders" },
  { label: "Equipment care", path: "/maintenance/equipment-care" },
  { label: "Emergency response", path: "/maintenance/emergency" },
];
/** Pages both workspaces share; in Maintenance they list maintenance work. */
const SHARED = ["Issues", "Schedule", "History", "Crew"];

const today = () => {
  const d = new Date();
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const plus = (day: string, n: number) => {
  const d = new Date(`${day}T12:00:00Z`);
  d.setUTCDate(d.getUTCDate() + n);
  return d.toISOString().slice(0, 10);
};

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

type Node = { area: { id: string; name: string }; children: Node[] };
const flatten = (nodes: Node[], out: Node["area"][] = []): Node["area"][] => {
  for (const n of nodes) {
    out.push(n.area);
    flatten(n.children, out);
  }
  return out;
};

test.beforeAll(async () => {
  resetDatabase();
  const ctx = await admin();
  const ok = async (what: string, res: Promise<{ ok(): boolean; text(): Promise<string>; json(): Promise<any> }>) => {
    const r = await res;
    expect(r.ok(), `${what}: ${await r.text()}`).toBeTruthy();
    return r.json().catch(() => null);
  };
  const settings = await (await ctx.get("/api/settings")).json();
  await ok("workspaces on", ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  await ok("sample estate", ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData }));
  const users: { id: string; username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const id = (u: string) => users.find((x) => x.username === u)!.id;
  await ok("grants", ctx.put("/api/access", {
    data: { changes: [{ user_id: id("marco"), access: { granted: ALL_MAINT, revoked: [] } }, { user_id: id("ana"), access: { granted: MONITOR, revoked: [] } }] },
  }));

  // A little of everything, in Ana's zone so her pages have rows too.
  const area = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  const areas = flatten((await (await ctx.get("/api/estate/map")).json()).areas);
  const workers: { id: string }[] = await (await ctx.get("/api/workers")).json();
  const garden = areas.find((a) => a.name === "Grand Garden")!.id;
  await ok("zone monitor", ctx.post("/api/maintenance/monitors", { data: { id: NIL, worker_id: workers[0].id, area_id: garden, role: "ZoneMonitor", effective_from: today() } }));
  const tpl = (await (await ctx.get("/api/maintenance/templates")).json())[0];
  await ok("publish SM-F01", ctx.post(`/api/maintenance/templates/${tpl.id}/publish`));
  await ok("schedule", ctx.post("/api/maintenance/schedules", {
    data: { id: NIL, template_slug: tpl.slug, area_id: area, frequency: "Daily", due_time: "16:55", starts_on: today(), assignee_worker_id: workers[0].id },
  }));
  await ok("generate", ctx.post("/api/maintenance/occurrences/generate", { data: { from: today(), to: plus(today(), 3) } }));
  const occ = await (await ctx.get(`/api/maintenance/occurrences?from=${today()}&to=${plus(today(), 3)}`)).json();
  await ok("issue forms", ctx.post("/api/maintenance/forms/issue", { data: { occurrence_ids: occ.map((o: { id: string }) => o.id) } }));
  const concern = await ok("concern", ctx.post("/api/maintenance/concerns", { data: { area_id: area, title: "Leaking tap in the pantry", priority: "P2", reporter_name: "R. Santos" } }));
  await ok("work order", ctx.post("/api/maintenance/work-orders", {
    data: { issue_ids: [concern.id], title: "Pantry fixes", lead_worker_id: workers[1].id, assignees: [workers[2].id] },
  }));
  const assets = (await (await ctx.get("/api/assets")).json()).assets.filter((a: { is_retired: boolean }) => !a.is_retired);
  await ok("equipment profile", ctx.put(`/api/maintenance/assets/${assets[0].id}/profile`, { data: { asset_id: assets[0].id, kind: "Pool", indoor: false, contractor: "Pool contractor", version: 0 } }));
  await ok("incident", ctx.post("/api/maintenance/incidents", {
    data: { occurred_at: new Date(Date.now() - 3_600_000).toISOString(), area_id: area, description: "Burst pipe in the pantry", priority: "P2", reporter_name: "Night guard", category: "Water leak" },
  }));
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

/** Collects everything that would mean a page is broken. */
function watch(page: Page, allowStatus: number[] = []) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") problems.push(`console error: ${m.text()}`);
  });
  page.on("response", (r) => {
    if (r.url().includes("/api/") && r.status() >= 400 && !allowStatus.includes(r.status())) problems.push(`${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`);
  });
  return problems;
}

async function settle(page: Page) {
  // Wait for the selected page's loading indicators, independently of live
  // background traffic: networkidle can otherwise consume the whole test.
  const main = page.locator("main").first();
  await expect(main).toBeVisible();
  await expect(main.locator("svg.animate-spin, [aria-busy=true]")).toHaveCount(0);
  await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
}

async function toMaintenance(page: Page) {
  const switcher = page.getByTestId("workspace-Maintenance");
  if ((await switcher.getAttribute("aria-checked")) !== "true") await switcher.click();
  await expect(switcher).toHaveAttribute("aria-checked", "true");
}

/** Opens a page from the sidebar, checks its heading, then every tab on it. */
async function visit(page: Page, label: string, path: string) {
  const sidebar = page.getByTestId("sidebar");
  await sidebar.getByRole("link", { name: label, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`${path}$`));
  await expect(page.locator("main h1").first()).toHaveText(label);
  await settle(page);
  const tabs = page.locator("main [role=tab]");
  for (let i = 0; i < (await tabs.count()); i++) {
    await tabs.nth(i).click();
    await expect(tabs.nth(i)).toHaveAttribute("aria-selected", "true");
    await settle(page);
  }
  return tabs.count();
}

test("the Office Admin opens all nine Maintenance pages and every tab on them", async ({ page }) => {
  const problems = watch(page);
  await openAs(page, "OfficeAdmin");
  await toMaintenance(page);
  const sidebar = page.getByTestId("sidebar");
  for (const p of PAGES) await expect(sidebar.getByRole("link", { name: p.label, exact: true })).toBeVisible();
  const opened: string[] = [];
  for (const p of PAGES) {
    const tabs = await visit(page, p.label, p.path);
    opened.push(`${p.label}${tabs ? ` (${tabs} tabs)` : ""}`);
  }
  // The records made above show up where they belong.
  await sidebar.getByRole("link", { name: "Concerns", exact: true }).click();
  await expect(page.locator("main")).toContainText("Leaking tap in the pantry");
  await sidebar.getByRole("link", { name: "Work orders", exact: true }).click();
  await expect(page.locator("main")).toContainText("Pantry fixes");
  await sidebar.getByRole("link", { name: "Emergency response", exact: true }).click();
  // The page keeps the tab last open (Turnover, from the walk above); the sidebar's sub-item opens Incidents.
  await sidebar.getByTestId("nav-tab-Incidents").click();
  await expect(page.getByTestId("er-tab-Incidents")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("main")).toContainText("Burst pipe in the pantry");
  await settle(page);
  console.log(`opened: ${opened.join(", ")}`);
  expect(problems, problems.join("\n")).toEqual([]);
});

type Zone = { area_id: string; parent_id: string | null; name: string; monitor: string | null; concerns: number[]; repairs: number[]; due_today: number };
type Board = { zones: Zone[]; incidents_open: number | null };

test("the Maintenance dashboard sits below Overview and shows each zone's work, worst first", async ({ page }) => {
  const ctx = await admin();
  const users: { username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const area = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  const board: Board = await (await ctx.get("/api/maintenance/zones")).json();
  await ctx.dispose();
  const mine = board.zones.find((z) => z.area_id === area)!;
  expect(mine.concerns[1], "the P2 concern counts in its zone").toBe(1);
  expect(mine.repairs.reduce((a, b) => a + b, 0), "its work order is in the pipeline").toBe(1);
  expect(mine.due_today, "today's issued form is due").toBe(1);
  expect(board.zones.find((z) => z.name === "Grand Garden")!.monitor, "the garden has its monitor").not.toBeNull();
  expect(board.incidents_open).toBe(1);
  // The row on screen is the zone's top-level ancestor, which carries its sub-zones' work.
  let top = mine;
  while (top.parent_id && board.zones.some((z) => z.area_id === top.parent_id)) top = board.zones.find((z) => z.area_id === top.parent_id)!;

  const problems = watch(page);
  await openAs(page, "OfficeAdmin");
  await toMaintenance(page);
  const labels = (await page.getByTestId("sidebar").getByRole("link").allInnerTexts()).map((t) => t.trim());
  expect(labels[labels.indexOf("Overview") + 1], `sidebar: ${labels.join(" | ")}`).toBe("Dashboard");
  await visit(page, "Dashboard", "/maintenance/dashboard");
  await expect(page.getByTestId("mx-kpi")).toHaveCount(5);
  await expect(page.getByTestId("mx-kpis")).toContainText("Open incidents");
  await expect(page.locator('[data-testid="mx-stage"]')).toHaveCount(9);
  const row = page.locator(`[data-testid="mx-zone"][data-zone="${top.name}"]`).first();
  await expect(row).toHaveAttribute("data-health", "Attention");
  await expect(page.getByTestId("mx-zone").first(), "red zones come first").toHaveAttribute("data-health", "Attention");
  await row.getByTestId("mx-zone-concerns").first().click();
  await expect(page).toHaveURL(/\/maintenance\/concerns$/);
  await expect(page.getByTestId("zone-filter")).toContainText(top.name);
  await expect(page.locator("main")).toContainText("Leaking tap in the pantry");
  await page.getByTestId("zone-filter-clear").click();
  await expect(page.getByTestId("zone-filter")).toHaveCount(0);
  await settle(page);
  expect(problems, problems.join("\n")).toEqual([]);
});

test("a Site Monitor's dashboard counts only her zones and leaves incidents out", async ({ page }) => {
  const ana = await userFor(undefined as unknown as APIRequestContext, "SiteMonitor", "Ana");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${ana.token}` } });
  const hers: Board = await (await ctx.get("/api/maintenance/zones")).json();
  await ctx.dispose();
  const all: Board = await (async () => {
    const a = await admin();
    const b = await (await a.get("/api/maintenance/zones")).json();
    await a.dispose();
    return b;
  })();
  expect(hers.zones.length).toBeGreaterThan(0);
  expect(hers.zones.length, "only the zones she covers").toBeLessThan(all.zones.length);
  expect(hers.incidents_open, "incidents need their own permission").toBeNull();

  const problems = watch(page);
  await openAs(page, "SiteMonitor", "/", "Ana");
  await toMaintenance(page);
  await visit(page, "Dashboard", "/maintenance/dashboard");
  await expect(page.getByTestId("mx-kpi")).toHaveCount(4);
  await expect(page.getByTestId("mx-kpis")).not.toContainText("Open incidents");
  expect(problems, problems.join("\n")).toEqual([]);
});

test("the shared pages open in the Maintenance workspace too", async ({ page }) => {
  const problems = watch(page);
  await openAs(page, "OfficeAdmin");
  await toMaintenance(page);
  const sidebar = page.getByTestId("sidebar");
  for (const label of ["Overview", ...SHARED]) {
    await sidebar.getByRole("link", { name: label, exact: true }).click();
    await expect(page.locator("main h1").first()).toBeVisible();
    await settle(page);
  }
  expect(problems, problems.join("\n")).toEqual([]);
});

test("a Site Monitor opens the eight pages her grants allow, her zone's records included", async ({ page }) => {
  const problems = watch(page);
  await openAs(page, "SiteMonitor", "/", "Ana");
  await toMaintenance(page);
  const sidebar = page.getByTestId("sidebar");
  await expect(sidebar.getByRole("link", { name: "Emergency response", exact: true }), "incidents need their own permission").toHaveCount(0);
  for (const p of PAGES.filter((p) => p.label !== "Emergency response")) await visit(page, p.label, p.path);
  await sidebar.getByRole("link", { name: "Concerns", exact: true }).click();
  await expect(page.locator("main")).toContainText("Leaking tap in the pantry");
  expect(problems, problems.join("\n")).toEqual([]);
});

test("the owner sees no Maintenance pages, and a direct link shows no records", async ({ page }) => {
  // The server refusing her (403) is the expected answer, not a fault.
  const problems = watch(page, [403]);
  await openAs(page, "VipClient");
  const sidebar = page.getByTestId("sidebar");
  for (const p of PAGES) await expect(sidebar.getByRole("link", { name: p.label, exact: true })).toHaveCount(0);
  await page.goto("/maintenance/concerns");
  await expect(page.locator("main")).toBeVisible();
  await settle(page);
  await expect(page.locator("main")).not.toContainText("Leaking tap in the pantry");
  expect(problems, problems.join("\n")).toEqual([]);
});
