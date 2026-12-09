/**
 * Every page at desktop, tablet and phone sizes with no console or runtime
 * errors; the phone's slide-out menu and the bottom bar's "More" sheet (same
 * categories as the sidebar); and "Load sample data" bringing in a workforce
 * that is linked to the sample estate.
 */
import { Page } from "@playwright/test";
import { request as pwRequest } from "@playwright/test";
import { BASE_URL, Role, expect, openAs, resetDatabase, signInPage, test, userFor, workItemByTitle, setClinic } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(10 * 60_000);
test.beforeAll(() => resetDatabase());

const SIZES = { desktop: { width: 1440, height: 900 }, tablet: { width: 820, height: 1180 }, phone: { width: 390, height: 844 } };

function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`pageerror: ${e.message}`));
  page.on("console", (m) => { if (m.type() === "error") problems.push(`console: ${m.text()}`); });
  page.on("response", (r) => { if (r.url().includes("/api/") && r.status() >= 400 && r.status() !== 401) problems.push(`api ${r.status()}: ${r.url()}`); });
  return problems;
}

async function pagesFor(page: Page, role: Role): Promise<string[]> {
  const parking = (await workItemByTitle(page.request, "Parking Conversion to Multi-Purpose Hall")).id;
  const shared = ["/", "/agenda", "/archive", `/projects/${parking}`];
  if (role === "VipClient") return shared;
  const staff = [...shared, "/crew", "/equipment", "/decisions", "/personnel"];
  return role === "OfficeAdmin" ? [...staff, "/map-studio", "/access", "/people", "/settings", "/workforce", "/operations", "/clinic"] : staff;
}

for (const [size, viewport] of Object.entries(SIZES)) {
  for (const role of ["OfficeAdmin", "SiteMonitor", "VipClient"] as Role[]) {
    test(`${role} on ${size}: every page loads with no errors`, async ({ browser }) => {
      const ctx = await browser.newContext({ viewport });
      const page = await ctx.newPage();
      await signInPage(page, "OfficeAdmin");
      const paths = await pagesFor(page, role);
      const problems = watch(page);
      await openAs(page, role, "/", role === "SiteMonitor" ? "Jun" : undefined);
      for (const p of paths) {
        await page.goto(p);
        await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
        await expect(page.locator("main")).not.toBeEmpty();
        await page.waitForLoadState("networkidle");
        // The menu is reachable at every size: the sidebar on wide screens, the menu button on phones.
        if (size === "phone") {
          await expect(page.getByTestId("sidebar")).toBeHidden();
          await expect(page.getByTestId("menu-open")).toBeVisible();
          await expect(page.getByTestId("bottom-more")).toBeVisible();
        } else {
          await expect(page.getByTestId("sidebar")).toBeVisible();
          await expect(page.getByTestId("bottom-bar")).toBeHidden();
        }
        // Nothing spills sideways.
        expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${p} scrolls sideways`).toBeLessThanOrEqual(1);
      }
      expect(problems, problems.join("\n")).toEqual([]);
      await ctx.close();
    });
  }
}

test("phone: the slide-out menu has the sidebar's categories and tabs, and closes after a pick", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: SIZES.phone });
  const page = await ctx.newPage();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/");
  await page.getByTestId("menu-open").click();
  const drawer = page.getByTestId("mobile-drawer");
  await expect(drawer).toBeVisible();
  for (const g of ["Estate command", "Workforce & crew", "Operations & duty", "System & admin"]) {
    await expect(drawer.getByTestId("nav-group").filter({ hasText: g })).toBeVisible();
  }
  await page.screenshot({ path: "test-results/phone-drawer.png" });
  // D-110: Tab stays inside the drawer (the topmost dialog) and Escape returns focus to the menu button.
  const inDrawer = () => page.evaluate(() => {
    const all = document.querySelectorAll("[role=dialog]");
    const d = all[all.length - 1];
    const n = d.querySelectorAll("a[href], button, input, select, textarea").length;
    return { inside: d.contains(document.activeElement), n };
  });
  const { n } = await inDrawer();
  for (let i = 0; i < n + 2; i++) {
    await page.keyboard.press("Tab");
    expect((await inDrawer()).inside, `Tab ${i + 1} stays inside the drawer`).toBe(true);
  }
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await expect(page.getByTestId("menu-open"), "Escape returns focus to the menu button").toBeFocused();

  await page.getByTestId("menu-open").click();
  await drawer.getByRole("link", { name: "Personnel" }).click();
  await expect(page).toHaveURL(/\/personnel$/);
  await expect(drawer).toHaveCount(0);

  // A tab picked in the menu opens that tab on the page.
  await page.getByTestId("menu-open").click();
  const ops = drawer.locator("li", { has: page.getByRole("link", { name: "Operations", exact: true }) }).first();
  await ops.getByTestId("nav-expand").click();
  await ops.getByTestId("nav-tab-OT Entries").click();
  await expect(page).toHaveURL(/\/operations$/);
  await expect(page.getByTestId("tab-OT Entries")).toHaveAttribute("aria-selected", "true");
  await expect(drawer).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
  await ctx.close();
});

test("phone: the bottom bar ends with More, which lists every page by category", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: SIZES.phone });
  const page = await ctx.newPage();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/");
  const bar = page.getByTestId("bottom-bar");
  await expect(bar.locator("a, button")).toHaveCount(5);
  await expect(bar.locator("a, button").last()).toHaveText("More");
  await page.getByTestId("bottom-more").click();
  const sheet = page.getByTestId("more-sheet");
  await expect(sheet).toBeVisible();
  const groups = await sheet.getByTestId("more-group").locator("p").allInnerTexts();
  expect(groups.map((g) => g.trim().toLowerCase())).toEqual(["start", "estate command", "workforce & crew", "operations & duty", "system & admin"]);
  await page.screenshot({ path: "test-results/phone-more.png" });
  await sheet.getByRole("link", { name: "Settings" }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(sheet).toHaveCount(0);
  await expect(page.getByTestId("bottom-more")).toHaveClass(/active/); // Settings lives under More
  expect(problems, problems.join("\n")).toEqual([]);
  await ctx.close();
});

// D-112: Financial and Residential on a phone. The account is set up as spec 36 does (Marco, the Office Admin).
const MAINT = [
  "ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents",
];
const ids = { project: "", order: "", replacement: "" };

async function noSideways(page: Page, what: string) {
  const w = await page.evaluate(() => ({ doc: document.scrollingElement!.scrollWidth, main: document.querySelector("main")!.scrollWidth, view: window.innerWidth }));
  expect(w.doc, `${what}: the page scrolls sideways`).toBeLessThanOrEqual(w.view + 1);
  expect(w.main, `${what}: the main area scrolls sideways`).toBeLessThanOrEqual(w.view + 1);
}

test.describe("phone: Financial and Residential (D-112)", () => {
  let workspacesWere = false;
  test.afterAll(async () => {
    const office = await userFor(undefined as never, "OfficeAdmin");
    const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${office.token}` } });
    const settings = await (await ctx.get("/api/settings")).json();
    await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: workspacesWere } });
    await ctx.dispose();
  });
  test.beforeAll(async () => {
    const office = await userFor(undefined as never, "OfficeAdmin");
    const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${office.token}` } });
    // The Maintenance workspace is off by default; spec 36 turns it on the same way, and afterAll puts it back.
    const settings = await (await ctx.get("/api/settings")).json();
    workspacesWere = settings.workspaces_enabled;
    await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
    const users = await (await ctx.get("/api/users")).json();
    const marco = users.find((u: { username: string }) => u.username === "marco").id;
    const grant = await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: [...MAINT, "AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial", "ViewResidential", "ManageResidential", "WorkResidential", "ManageResidentialAlerts"], revoked: [] } }] } });
    expect(grant.ok(), `access grant → ${grant.status()} ${await grant.text()}`).toBeTruthy();
    const res = await ctx.get("/api/maintenance/residential/overview");
    expect(res.ok(), `residential overview → ${res.status()} ${await res.text()}`).toBeTruthy();
    const overview = await res.json();
    const zone = overview.zones.find((z: { id: string | null }) => z.id).id;
    ids.order = (await (await ctx.post("/api/maintenance/residential/work-orders", { data: { zone_id: zone, task_labels: ["Synthetic check"] } })).json()).id;
    const equipment = (await (await ctx.get("/api/maintenance/residential/equipment?retired=false&limit=1")).json()).items[0];
    ids.replacement = (await (await ctx.post("/api/maintenance/residential/replacements", { data: { device_id: equipment.id, scope: "Whole", reason: "Synthetic check" } })).json()).id;
    ids.project = (await (await ctx.get("/api/financial/projects")).json()).items[0].id;
    await ctx.dispose();
  });

  // `tab` opens a page tab first; `dialog` is the test id of a button that opens a dialog this role is offered.
  const cases: { name: string; path: () => string; tab?: string; dialog?: string }[] = [
    { name: "Financial list", path: () => "/financial", dialog: "fin-new-project" },
    { name: "Financial project", path: () => `/financial/projects/${ids.project}` },
    { name: "Financial project, Purchases tab", path: () => `/financial/projects/${ids.project}`, tab: "Purchases", dialog: "fin-pur-add" },
    { name: "Financial review", path: () => "/financial/review" },
    { name: "Residential overview", path: () => "/maintenance/residential" },
    { name: "Residential work orders", path: () => "/maintenance/residential/work", dialog: "res-new-order" },
    { name: "Residential work order", path: () => `/maintenance/residential/work/${ids.order}` },
    { name: "Residential replacement", path: () => `/maintenance/residential/replacements/${ids.replacement}` },
  ];
  for (const c of cases) {
    test(`phone: ${c.name} has no sideways scroll, reachable tabs and dialogs that fit`, async ({ browser }) => {
      const ctx = await browser.newContext({ viewport: SIZES.phone });
      const page = await ctx.newPage();
      const problems = watch(page);
      await openAs(page, "OfficeAdmin", c.path());
      await page.waitForLoadState("networkidle").catch(() => {});
      await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
      await noSideways(page, c.name);
      // Every page tab can be scrolled into view and clicked.
      const tabs = page.locator("main [role=tablist] [role=tab]");
      const n = await tabs.count();
      for (let i = 0; i < n; i++) {
        const tab = tabs.nth(i);
        const label = (await tab.textContent())?.trim();
        await tab.scrollIntoViewIfNeeded();
        await tab.click();
        await expect(tab, `tab ${label} opens`).toHaveAttribute("aria-selected", "true");
        await noSideways(page, `${c.name}, tab ${label}`);
      }
      if (c.tab) {
        await page.getByTestId(`tab-${c.tab}`).click();
        await noSideways(page, `${c.name}, tab ${c.tab}`);
      }
      if (c.dialog) {
        await page.getByTestId(c.dialog).click();
        const dialog = page.locator("[role=dialog]").last();
        await expect(dialog).toBeVisible();
        await page.waitForTimeout(400); // the dialog's entrance animation
        const box = (await dialog.boundingBox())!;
        expect(box.x, `${c.name}: dialog left edge`).toBeGreaterThanOrEqual(-1);
        expect(box.x + box.width, `${c.name}: dialog right edge`).toBeLessThanOrEqual(SIZES.phone.width + 1);
        // The panel inside it (the dialog itself is the full-screen frame) fits too, with nothing sideways.
        const panel = (await dialog.locator("> div.relative").boundingBox())!;
        expect(panel.x, `${c.name}: dialog panel left edge`).toBeGreaterThanOrEqual(-1);
        expect(panel.x + panel.width, `${c.name}: dialog panel right edge`).toBeLessThanOrEqual(SIZES.phone.width + 1);
        expect(await dialog.locator("> div.relative").evaluate((e) => e.scrollWidth - e.clientWidth), `${c.name}: dialog scrolls sideways`).toBeLessThanOrEqual(1);
      }
      expect(problems, problems.join("\n")).toEqual([]);
      await ctx.close();
    });
  }
});

test("Load sample data brings a workforce linked to the sample estate", async ({ page, request }) => {
  await openAs(page, "OfficeAdmin", "/settings");
  await page.getByTestId("tab-Estate data").click();
  await page.getByTestId("load-sample").click();
  await page.getByTestId("reset-word").fill("sample");
  await page.getByTestId("reset-confirm").click();
  await expect(page.getByText("Sample data loaded").first()).toBeVisible({ timeout: 60_000 });

  const workers = await (await request.get("/api/workers")).json();
  expect(workers.length).toBe(16);
  const jobs = await (await request.get("/api/work-items")).json();
  const links = await (await request.get("/api/workforce/records/group_links")).json();
  expect(links.length).toBe(4);
  for (const l of links) expect(jobs.some((j: any) => j.id === l.work_item_id), l.id).toBeTruthy();
  const map = await (await request.get("/api/estate/map")).json();
  const flat: any[] = [];
  const walk = (n: any) => { flat.push(n.area); n.children.forEach(walk); };
  map.areas.forEach(walk);
  for (const z of await (await request.get("/api/workforce/records/area_zones")).json()) expect(flat.some((a) => a.id === z.zone_id), z.id).toBeTruthy();
  await setClinic(true); // clinic records come with the sample; reading them needs the module on
  for (const c of ["duty_schedules", "ot_entries", "visitations", "signatories", "health_events", "attendance_log"]) {
    expect((await (await request.get(`/api/workforce/records/${c}`)).json()).length, c).toBeGreaterThan(0);
  }
  await setClinic(false);
  const snaps = await (await request.get("/api/workforce/snapshots")).json();
  expect(snaps.some((s: any) => s.reason === "before loading sample data")).toBeTruthy();

  // Every screen tells the same story: the Crew page shows the linked group's roster.
  await page.goto("/crew");
  await expect(page.getByTestId("crew-row").filter({ hasText: "Parking Conversion" }).getByTestId("crew-roster")).toContainText("present");
  await page.goto("/workforce/dashboard");
  await expect(page.getByTestId("wf-stale")).toContainText("days");
});
