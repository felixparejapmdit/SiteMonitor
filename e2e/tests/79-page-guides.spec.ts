/**
 * Page guides (onboarding, batch 2): every page a workspace's sidebar offers has a Page guide whose tour
 * spotlights that page's own controls; record pages too. The User Guide library lists the guides, starts them
 * and marks the finished ones. Tours save nothing. Synthetic accounts and the guarded, disposable sample
 * database only.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, expect, openAs, resetDatabase, setClinic, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(1_200_000);

const GRANTS = [
  "ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents",
  "AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial", "ViewResidential", "ManageResidential", "WorkResidential", "ManageResidentialAlerts",
  "ViewInfractions", "RecordInfractions", "ViewRepeatInfractions", "ManageInfractionSettings", "ViewInfractionEvidence", "ViewConstructionProgress", "PublishProgressReports",
];

let records: { name: string; path: string }[] = [];

test.beforeAll(async () => {
  resetDatabase();
  await setClinic(true);
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await ctx.get("/api/settings")).json();
  expect((await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const users = await (await ctx.get("/api/users")).json();
  const marco = users.find((u: { username: string }) => u.username === "marco").id;
  const granted = await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: GRANTS, revoked: [] } }] } });
  expect(granted.ok(), await granted.text()).toBeTruthy();
  // Record pages, with ids from the API (as spec 36 does).
  const items = await (await ctx.get("/api/work-items")).json();
  const capital = items.find((i: { stream: string; domain: string | null }) => i.stream === "CapitalProject" && i.domain === "Construction");
  const area = (await (await ctx.get("/api/estate/map")).json()).areas[0].area.id;
  const residential = await (await ctx.get("/api/maintenance/residential/overview")).json();
  const zone = residential.zones.find((z: { id: string | null }) => z.id).id;
  const order = await (await ctx.post("/api/maintenance/residential/work-orders", { data: { zone_id: zone, task_labels: ["Synthetic check"] } })).json();
  const equipment = (await (await ctx.get("/api/maintenance/residential/equipment?retired=false&limit=1")).json()).items[0];
  const replacement = await (await ctx.post("/api/maintenance/residential/replacements", { data: { device_id: equipment.id, scope: "Whole", reason: "Synthetic check" } })).json();
  const project = (await (await ctx.get("/api/financial/projects")).json()).items[0];
  // An Infractions case with a tagged person and a statement, for their record pages.
  const category = await (await ctx.post("/api/infractions/categories", { data: { name: "Synthetic guide check", description: "", default_severity: "Light", active: true } })).json();
  const made = await ctx.post("/api/infractions/cases", { data: { incident_date: "2026-12-01", reported_date: "2026-12-01", location: "Synthetic gate",
    category_id: category.id, severity: "Light", reporter: "Synthetic check", description: "Synthetic check", remarks: "" } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const infraction = await made.json();
  // The sample has no workers: a synthetic one, as spec 36 makes.
  const hired = await ctx.post("/api/workers", { data: { name: "Guide Check Worker", a_number: "99079", phone: "0917 000 7979", trade: "Mason",
    department: "Job-site Construction", area: "", project_group: "", group_role: "Member", status: "Present", archived: false } });
  expect(hired.ok(), await hired.text()).toBeTruthy();
  const worker = await hired.json();
  expect((await ctx.post(`/api/infractions/cases/${infraction.id}/people`, { data: { worker_id: worker.id, role: "Respondent" } })).ok()).toBeTruthy();
  const statement = await (await ctx.post(`/api/infractions/cases/${infraction.id}/statements`, { data: { case_person_id: null, title: "Synthetic statement", statement_date: "2026-12-01" } })).json();
  await ctx.dispose();
  records = [
    { name: "zone", path: `/zones/${area}` },
    { name: "project", path: `/projects/${capital.id}` },
    // A project held for sign-off has its handover report (the sample completes one).
    { name: "handover", path: `/handover/${(items.find((i: { status: string }) => i.status === "PendingSignOff") ?? items[0]).id}` },
    { name: "infraction case", path: `/infractions/cases/${infraction.id}` },
    { name: "infraction statement", path: `/infractions/statements/${statement.id}` },
    { name: "infraction person", path: `/infractions/people/${worker.id}` },
    { name: "construction day", path: `/construction/projects/${capital.id}/daily/2026-12-01` },
    { name: "schedule", path: `/construction/projects/${capital.id}/schedule` },
    { name: "residential zone", path: `/maintenance/residential/zones/${zone}` },
    { name: "residential records", path: "/maintenance/residential/items?kpi=unverified&zone=unmapped&window=7d" },
    { name: "residential work order", path: `/maintenance/residential/work/${order.id}` },
    { name: "residential equipment item", path: `/maintenance/residential/equipment/${equipment.id}` },
    { name: "replacement", path: `/maintenance/residential/replacements/${replacement.id}` },
    { name: "financial project", path: `/financial/projects/${project.id}` },
    { name: "costing", path: `/financial/projects/${project.id}/costing` },
  ];
});

/** Every request that could change data (anything but GET), minus the workspace choice. */
function writes(page: Page): string[] {
  const out: string[] = [];
  page.on("request", (r) => {
    const path = new URL(r.url()).pathname;
    if (path.startsWith("/api/") && r.method() !== "GET" && path !== "/api/auth/workspace") out.push(`${r.method()} ${path}`);
  });
  return out;
}

/** Runs the open tour to its end; returns the titles of the steps whose control was spotlighted. */
async function run(page: Page): Promise<string[]> {
  const guide = page.getByTestId("guide");
  const count = page.getByTestId("guide-count");
  await expect(guide).toBeVisible();
  const lit: string[] = [];
  for (let n = 0; n < 30; n++) {
    // A step either spotlights its control or, when the control isn't on screen, moves on by itself.
    const state = await Promise.race([
      page.getByTestId("guide-spot").waitFor({ state: "visible", timeout: 20_000 }).then(() => "lit"),
      guide.waitFor({ state: "detached", timeout: 20_000 }).then(() => "gone"),
    ]).catch(() => "timeout");
    if (state !== "lit") break;
    lit.push(await page.locator("#guide-title").innerText());
    if (await page.getByTestId("guide-finish").isVisible()) {
      await page.getByTestId("guide-finish").click();
      break;
    }
    const before = await count.innerText();
    await page.getByTestId("guide-next").click();
    await expect.poll(async () => (await guide.count()) === 0 || (await count.innerText().catch(() => "")) !== before).toBe(true);
  }
  await expect(guide).toHaveCount(0, { timeout: 20_000 });
  return lit;
}

/** Starts the open page's guide from the sidebar and checks it lights the intro and at least one control, writing nothing. */
async function tourOf(page: Page, sent: string[], label: string): Promise<string> {
  const button = page.getByTestId("sidebar").getByTestId("page-guide-open");
  await expect(button, `${label} has a Page guide`).toBeVisible({ timeout: 20_000 });
  const before = sent.length;
  await button.click();
  const lit = await run(page);
  expect(lit.length, `${label}: the guide spotlights the page's own controls (${lit.join(" | ")})`).toBeGreaterThanOrEqual(2);
  expect(sent.slice(before), `${label}: the guide saves nothing`).toEqual([]);
  return `${label}: ${lit.length} lit [${lit.join(" | ")}]`;
}

test("every page in each workspace's sidebar has a Page guide that spotlights its own controls and saves nothing", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/");
  const sent = writes(page);
  const sidebar = page.getByTestId("sidebar");
  const seen = new Set<string>();
  const report: string[] = [];
  for (const domain of ["Construction", "Maintenance", "Financial"]) {
    await page.goto("/");
    const switcher = sidebar.getByTestId(`workspace-${domain}`);
    if ((await switcher.getAttribute("aria-checked")) !== "true") await switcher.click();
    await expect(switcher).toHaveAttribute("aria-checked", "true");
    const paths: string[] = await sidebar.locator("a[href]").evaluateAll((links) =>
      [...new Set(links.map((a) => { const u = new URL((a as HTMLAnchorElement).href); return u.pathname + u.search; }))]);
    expect(paths.length, `${domain} lists pages`).toBeGreaterThan(3);
    // Shared pages appear in every workspace; each is toured once.
    for (const path of paths.filter((p) => !seen.has(p))) {
      seen.add(path);
      await page.goto(path);
      await expect(page.locator("#main-content")).toBeVisible();
      report.push(await tourOf(page, sent, `${domain} ${path}`));
    }
  }
  console.log(report.join("\n"));
});

test("record pages have their own Page guide", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/");
  const sent = writes(page);
  const report: string[] = [];
  for (const r of records) {
    await page.goto(r.path);
    await expect(page.locator("#main-content")).toBeVisible();
    report.push(await tourOf(page, sent, r.name));
  }
  console.log(report.join("\n"));
});

test("the User Guide library lists the workspace's guides, starts one on its page, and marks it done", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/financial");
  const sent = writes(page);
  const open = page.getByTestId("sidebar").getByTestId("guide-open");
  await open.click();
  const library = page.getByTestId("guide-library");
  await expect(library).toBeVisible();
  await expect(library.getByTestId("guide-lib-welcome")).toBeVisible();
  expect(await library.getByTestId("guide-lib-group").count()).toBeGreaterThan(0);
  // Search narrows the list; record pages say how to open them.
  await library.getByTestId("guide-lib-search").fill("audit");
  await expect(library.getByTestId("guide-lib-financial-audit")).toBeVisible();
  await expect(library.getByTestId("guide-lib-financial-review")).toHaveCount(0);
  await library.getByTestId("guide-lib-search").fill("");
  await expect(library.locator("[data-testid='guide-lib-item'][data-id='financial-project']")).toContainText("Open a project");
  // Start a guide: the library closes, its page opens and the tour runs to the end.
  await library.getByTestId("guide-lib-financial-review").click();
  await expect(library).toHaveCount(0);
  await expect(page).toHaveURL(/\/financial\/review/);
  expect((await run(page)).length).toBeGreaterThanOrEqual(2);
  // Finished guides are marked in the library.
  await open.click();
  await expect(library.locator("[data-testid='guide-lib-item'][data-id='financial-review']").getByTestId("guide-lib-done")).toBeVisible();
  await expect(library.locator("[data-testid='guide-lib-item'][data-id='financial-audit']").getByTestId("guide-lib-done")).toHaveCount(0);
  // Escape leaves a guide started from the library and returns to User Guide.
  await library.getByTestId("guide-lib-financial-audit").click();
  await expect(page.getByTestId("guide-spot")).toBeVisible({ timeout: 20_000 });
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("guide")).toHaveCount(0);
  await expect(open).toBeFocused();
  expect(sent).toEqual([]);
});

test("on a phone the Page guide sits in the top bar and its card stays on screen", async ({ browser }) => {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 375, height: 740 } });
  const page = await context.newPage();
  await openAs(page, "OfficeAdmin", "/maintenance/work-orders");
  // The sidebar is hidden on a phone, so the visible button is the top bar's.
  const button = page.locator("[data-testid='page-guide-open']:visible");
  await expect(button).toHaveCount(1);
  await expect(button).toHaveAccessibleName("Page guide");
  await button.click();
  await expect(page.getByTestId("guide-spot")).toBeVisible({ timeout: 20_000 });
  const tip = (await page.getByTestId("guide-tip").boundingBox())!;
  expect(tip.x).toBeGreaterThanOrEqual(0);
  expect(tip.x + tip.width).toBeLessThanOrEqual(375);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.getByTestId("guide-dismiss").click();
  await expect(page.getByTestId("guide")).toHaveCount(0);
  await context.close();
});
