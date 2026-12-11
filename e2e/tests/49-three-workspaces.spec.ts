/**
 * Phase 07: three workspace entries in the existing shell. Financial entry is
 * explicit, never exposes operational records, and adds no financial CRUD.
 * Workforce records and Operations belong to Construction (D-43): the other workspaces leave them out.
 * Synthetic accounts and the guarded, disposable sample database only.
 */
import { APIRequestContext, Browser, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, openAs, pngBuffer, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const FIRST = "first-password-2026";
const OWN = "three workspace passphrase 2026";
const ENTRIES = ["AccessConstruction", "AccessMaintenance", "AccessFinancial"];
const SHARED = ["ManageWorkforce", "ManageDuty", "PrintWorkforce"];
type Design = "Classic" | "GoldenGate";

let office: APIRequestContext;
let admin: User, vip: User, monitor: User, bare: User, finance: User, three: User, revocable: User, downgrade: User, worker: User;
let repair: { id: string; title: string; area_id: string; personnel: unknown };
let photoUrl: string;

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

async function account(username: string, role: string, assigned_area_ids: string[] = []): Promise<User> {
  const made = await office.post("/api/users", {
    data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids, is_active: true, initial_password: FIRST },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400) {
      problems.push(`${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`);
    }
  });
  page.on("requestfailed", (r) => {
    // A navigation or reload cancels the page's own requests; real failures still show as HTTP errors above.
    if (new URL(r.url()).pathname.startsWith("/api/") && r.failure()?.errorText !== "net::ERR_ABORTED") {
      problems.push(`failed ${r.method()} ${new URL(r.url()).pathname}: ${r.failure()?.errorText}`);
    }
  });
  page.on("request", (r) => {
    if (/fonts\.(googleapis|gstatic)\.com/.test(r.url())) problems.push(`remote font: ${new URL(r.url()).hostname}`);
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

async function open(browser: Browser, u: User, design: Design, path = "/", mobile = false) {
  const appearance = await call(u, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
  expect(appearance.status, appearance.text).toBe(204);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: mobile ? { width: 390, height: 844 } : { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  let live = false;
  page.on("websocket", (ws) => ws.on("framereceived", (f) => {
    if (String(f.payload).includes("Hello")) live = true;
  }));
  const signed = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(signed.ok(), await signed.text()).toBeTruthy();
  await page.goto(path);
  await ready(page);
  await expect(page.locator("html")).toHaveAttribute("data-design", design === "Classic" ? "classic" : "golden-gate");
  return { context, page, problems, live: () => live };
}

const remember = async (u: User, domain: string) => {
  const r = await call(u, "PUT", "/api/auth/workspace", { domain });
  expect(r.status, r.text).toBe(204);
};
const lastWorkspace = async (u: User) => {
  const r = await call(u, "GET", "/api/auth/me");
  expect(r.status, r.text).toBe(200);
  return (r.json().user ?? r.json()).last_workspace;
};

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  vip = await userFor(undefined as unknown as APIRequestContext, "VipClient");
  monitor = await userFor(undefined as unknown as APIRequestContext, "SiteMonitor", "Ana");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  bare = await account("workspace.bare", "OfficeStaff");
  finance = await account("workspace.finance", "OfficeStaff");
  three = await account("workspace.three", "OfficeStaff", monitor.assigned_area_ids);
  revocable = await account("workspace.revoke", "OfficeStaff");
  downgrade = await account("workspace.downgrade", "OfficeStaff", monitor.assigned_area_ids);
  worker = await account("workspace.worker", "Maytungkulin");
  await grant(finance, ["AccessFinancial"]);
  await grant(three, [...ENTRIES, ...SHARED]);
  await grant(revocable, ["AccessConstruction", "AccessFinancial"]);
  await grant(downgrade, ["AccessConstruction"]);
  const items = await (await office.get("/api/work-items")).json();
  repair = items.find((w: { title: string }) => w.title === "Elevator 2 Repair");
  expect(repair?.id, "sample unclassified repair").toBeTruthy();
  const photo = await office.post("/api/photos", {
    data: { work_item_id: repair.id, caption: "Workspace isolation test", image_data_url: `data:image/png;base64,${pngBuffer(64, 36).toString("base64")}` },
  });
  expect(photo.ok(), await photo.text()).toBeTruthy();
  photoUrl = (await photo.json()).image_url;
});

test.afterAll(async () => office?.dispose());

test("Financial entry starts off for every role, including the administrator; Maytungkulin cannot receive it", async () => {
  for (const u of [admin, vip, monitor, bare, worker]) {
    const me = await call(u, "GET", "/api/auth/me");
    const person = me.json().user ?? me.json();
    expect(person.permissions, u.role).not.toContain("AccessFinancial");
    expect((await call(u, "GET", "/api/financial")).status, u.role).toBe(403);
  }
  await grant(worker, ["AccessFinancial"]);
  const me = await call(worker, "GET", "/api/auth/me");
  expect((me.json().user ?? me.json()).permissions).toEqual([]);
  expect((await call(worker, "PUT", "/api/auth/workspace", { domain: "Financial" })).status).toBe(403);
  expect((await call(bare, "PUT", "/api/auth/workspace", { domain: "Financial" })).status).toBe(403);
  await grant(admin, ["AccessFinancial"]);
  const entered = await call(admin, "GET", "/api/financial");
  expect(entered.status, entered.text).toBe(200);
  expect(entered.json()).toEqual({ domain: "Financial" });
  await grant(vip, ["AccessFinancial"]);
  const ownerEntry = await call(vip, "GET", "/api/financial");
  expect(ownerEntry.status, ownerEntry.text).toBe(200);
  expect(ownerEntry.json()).toEqual({ domain: "Financial" });
});

test("Financial alone exposes no operational map, equipment, shared or unclassified records, or uploads", async () => {
  expect((await call(finance, "GET", "/api/financial")).json()).toEqual({ domain: "Financial" });
  for (const path of ["/api/estate/map", "/api/assets", "/api/workers", photoUrl]) {
    expect((await call(finance, "GET", path)).status, path).toBe(403);
  }
  for (const path of ["/api/work-items", "/api/work-items?domain=Financial", "/api/decisions", "/api/callouts/open"]) {
    const r = await call(finance, "GET", path);
    expect(r.status, `${path}: ${r.text}`).toBe(200);
    expect(r.json(), path).toEqual([]);
  }
  const agenda = await call(finance, "GET", "/api/agenda");
  expect(agenda.status, agenda.text).toBe(200);
  expect(agenda.json()).toEqual({ items: [], reservations: [], equipment_conflicts: [] });
  expect((await call(finance, "GET", `/api/work-items/${repair.id}`)).status).toBe(404);
});

test("Financial cannot classify or create an operational repair", async () => {
  const classified = await office.post("/api/workspaces/classify", {
    data: { table_name: "work_items", record_id: repair.id, domain: "Financial", reason: "Workspace isolation test" },
  });
  expect(classified.status(), await classified.text()).toBe(400);
  const created = await office.post("/api/work-items", {
    data: { domain: "Financial", area_id: repair.area_id, stream: "ReactiveRepair", title: "Invalid financial repair", description: "Test only",
      status: "Planning", target_deadline: new Date(Date.now() + 86_400_000).toISOString(), personnel: repair.personnel, phases: [] },
  });
  expect(created.status(), await created.text()).toBe(400);
  const items = await (await office.get("/api/work-items")).json();
  expect(items.find((w: { id: string }) => w.id === repair.id).domain).toBeNull();
  expect(items.some((w: { title: string }) => w.title === "Invalid financial repair")).toBe(false);
});

for (const design of ["Classic", "GoldenGate"] as Design[]) {
  test(`${design}: three entries, remembered Financial selection, and Workforce and Operations only in Construction`, async ({ browser }) => {
    await remember(three, "Construction");
    const { context, page, problems } = await open(browser, three, design);
    const sidebar = page.getByTestId("sidebar");
    for (const domain of ["Construction", "Maintenance", "Financial"]) {
      await expect(sidebar.getByTestId(`workspace-${domain}`)).toBeVisible();
      await sidebar.getByTestId(`workspace-${domain}`).click();
      await expect(sidebar.getByTestId(`workspace-${domain}`)).toHaveAttribute("aria-checked", "true");
      if (domain === "Financial") {
        await expect(page.getByTestId("financial-empty")).toBeVisible();
        await expect(page).toHaveURL(/\/financial$/);
      }
      if (domain === "Maintenance") {
        // The workspace list scrolls with the pages, so a page never sits under the wrong workspace.
        const size = page.viewportSize()!;
        await page.setViewportSize({ width: size.width, height: 480 });
        const switcher = sidebar.getByTestId("workspace-switcher");
        const scroller = switcher.locator("xpath=..");
        await expect(scroller.locator('nav[aria-label="Main"]')).toHaveCount(1);
        await scroller.evaluate((el) => el.scrollTo(0, el.scrollHeight));
        const listBottom = await switcher.evaluate((el) => el.getBoundingClientRect().bottom);
        const scrollerTop = await scroller.evaluate((el) => el.getBoundingClientRect().top);
        expect(listBottom, "the workspace list scrolled away with the pages").toBeLessThanOrEqual(scrollerTop);
        await scroller.evaluate((el) => el.scrollTo(0, 0));
        await page.setViewportSize(size);
      }
      for (const path of ["/workforce", "/operations"]) {
        if (domain !== "Construction") {
          await expect(sidebar.locator(`a[href="${path}"]`), `${domain} leaves ${path} to Construction`).toHaveCount(0);
          continue;
        }
        await sidebar.locator(`a[href="${path}"]`).first().click();
        await expect(page).toHaveURL(new RegExp(`${path}$`));
        await ready(page);
        await expect(sidebar.getByTestId("workspace-Construction")).toHaveAttribute("aria-checked", "true");
      }
    }
    await expect.poll(() => lastWorkspace(three)).toBe("Financial");
    await page.goto("/financial");
    await expect(page.getByTestId("financial-empty")).toBeVisible();
    await page.reload();
    await expect(page.getByTestId("financial-empty")).toBeVisible();
    await expect(sidebar.getByTestId("workspace-Financial")).toHaveAttribute("aria-checked", "true");
    expect(problems, problems.join("\n")).toEqual([]);
    await context.close();
  });

  test(`${design}: Financial works on a phone and the drawer switches between all three workspaces`, async ({ browser }) => {
    await remember(three, "Financial");
    const { context, page, problems } = await open(browser, three, design, "/financial", true);
    await expect(page.getByTestId("financial-empty")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    // A switch that navigates (leaving or entering /financial) closes the drawer, so each one is checked on the top bar.
    const drawer = page.getByTestId("mobile-drawer");
    await page.getByTestId("menu-open").click();
    await drawer.getByTestId("workspace-Construction").click();
    await expect(drawer).toHaveCount(0);
    await expect(page.getByTestId("workspace-chip")).toContainText("Construction");
    await page.getByTestId("menu-open").click();
    await drawer.getByTestId("workspace-Maintenance").click();
    await expect(drawer.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
    await drawer.getByTestId("workspace-Financial").click();
    await expect(drawer).toHaveCount(0);
    await expect(page.getByTestId("workspace-chip")).toContainText("Financial");
    await expect(page.getByTestId("financial-empty")).toBeVisible();
    expect(problems, problems.join("\n")).toEqual([]);
    await context.close();
  });
}

test("a Financial-only account opens its empty workspace cleanly; an unauthorized direct link shows an explanation", async ({ browser }) => {
  const only = await open(browser, finance, "Classic", "/financial");
  await expect(only.page.getByTestId("financial-empty")).toBeVisible();
  await expect(only.page.getByTestId("sidebar").getByTestId("workspace-label")).toContainText("Financial");
  for (const path of ["/workforce", "/operations", "/equipment", "/agenda", "/decisions"]) {
    await expect(only.page.getByTestId("sidebar").locator(`a[href="${path}"]`)).toHaveCount(0);
  }
  expect(only.problems, only.problems.join("\n")).toEqual([]);
  await only.context.close();
  const denied = await open(browser, bare, "Classic", "/financial");
  await expect(denied.page.locator("main")).toContainText("The Financial workspace isn't open to you");
  await expect(denied.page.getByTestId("financial-empty")).toHaveCount(0);
  expect(denied.problems, denied.problems.join("\n")).toEqual([]);
  await denied.context.close();
});

test("revoking remembered Financial access falls back to an allowed workspace without a failed page request", async ({ browser }) => {
  await remember(revocable, "Financial");
  const { context, page, problems, live } = await open(browser, revocable, "Classic", "/financial");
  await expect(page.getByTestId("financial-empty")).toBeVisible();
  await expect.poll(live, { message: "access changes can reach the open tab", timeout: 15_000 }).toBe(true);
  await grant(revocable, ["AccessConstruction"]);
  await expect(page.getByTestId("sidebar").getByTestId("workspace-label")).toContainText("Construction");
  await expect(page.getByTestId("workspace-Financial")).toHaveCount(0);
  await expect(page.getByTestId("financial-empty")).toHaveCount(0);
  await page.goto("/");
  await ready(page);
  await expect(page.getByTestId("sidebar").getByTestId("workspace-label")).toContainText("Construction");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("changing operational access to Financial clears the open project's data and cached uploads", async ({ browser }) => {
  const path = `/projects/${repair.id}`;
  const { context, page, problems, live } = await open(browser, downgrade, "Classic", path);
  await expect(page.locator("main")).toContainText(repair.title);
  await expect.poll(live, { message: "the open project receives access changes", timeout: 15_000 }).toBe(true);
  // Seed a real authorized upload in CacheStorage, like the service worker's offline copy.
  await page.evaluate(async (url) => {
    const image = await fetch(url);
    if (!image.ok) throw new Error(`could not load the authorized test photo: ${image.status}`);
    const cache = await caches.open("phase07-upload-boundary");
    await cache.put(url, image);
  }, photoUrl);
  expect(await page.evaluate(async (url) => !!(await caches.match(url)), photoUrl)).toBe(true);
  await grant(downgrade, ["AccessFinancial"]);
  await expect(page.getByTestId("financial-empty")).toBeVisible({ timeout: 30_000 });
  await expect(page.locator("main")).not.toContainText(repair.title);
  await expect.poll(() => page.evaluate(async (url) => !!(await caches.match(url)), photoUrl)).toBe(false);
  // The old bookmark can't revive a page-local detail loaded under the old grants.
  await page.goto(path);
  await ready(page);
  await expect(page.locator("main")).toContainText(/workspace|access/i);
  await expect(page.locator("main")).not.toContainText(repair.title);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("Maytungkulin keeps the personal portal with no Financial shell or workspace switcher", async ({ browser }) => {
  const { context, page, problems } = await open(browser, worker, "GoldenGate", "/financial");
  await expect(page.getByTestId("portal-unlinked")).toBeVisible();
  for (const id of ["sidebar", "workspace-switcher", "financial-workspace", "menu-open"]) await expect(page.getByTestId(id)).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("D-45: GET /api/financial answers 403 while the Workspaces switch is off", async () => {
  const setWorkspaces = async (on: boolean) => {
    const settings = await (await office.get("/api/settings")).json();
    expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: on } })).ok()).toBeTruthy();
  };
  await setWorkspaces(false);
  try {
    expect((await call(finance, "GET", "/api/financial")).status, "switch off").toBe(403);
  } finally {
    await setWorkspaces(true);
  }
  expect((await call(finance, "GET", "/api/financial")).status, "switch on").toBe(200);
});

test("D-46: a VIP granted Financial keeps the unfiltered Showcase and sees one Financial entry", async ({ browser }) => {
  const ids = async () => (await call(vip, "GET", "/api/work-items")).json().map((w: { id: string }) => w.id).sort();
  const before = await ids();
  await grant(vip, ["AccessFinancial"]);
  expect(await ids(), "the grant doesn't filter the list").toEqual(before);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openAs(page, "VipClient", "/");
  await expect(page.getByTestId("workspace-switcher")).toHaveCount(0);
  await expect(page.getByTestId("sidebar").locator('a[href="/financial"]')).toHaveCount(1);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("D-47: granting a permission updates an open tab in place; revoking one reloads it", async ({ browser }) => {
  const watcher = await account("workspace.reload", "OfficeStaff");
  await grant(watcher, ["AccessConstruction"]);
  const { context, page, live } = await open(browser, watcher, "Classic", "/");
  await expect.poll(live, { message: "the open tab receives access changes", timeout: 15_000 }).toBe(true);
  await page.evaluate(() => {
    (window as any).__kept = true;
  });
  // /api/access replaces a person's grants, so a pure widening keeps AccessConstruction.
  await grant(watcher, ["AccessConstruction", "AccessMaintenance"]);
  await expect(page.getByTestId("workspace-Maintenance")).toBeVisible({ timeout: 15_000 });
  expect(await page.evaluate(() => (window as any).__kept), "widening doesn't reload").toBe(true);
  const revoked = await office.put("/api/access", { data: { changes: [{ user_id: watcher.id, access: { granted: [], revoked: ["AccessMaintenance"] } }] } });
  expect(revoked.ok(), await revoked.text()).toBeTruthy();
  await expect.poll(() => page.evaluate(() => (window as any).__kept ?? null).catch(() => "reloading"), { message: "revoking reloads the tab", timeout: 15_000 }).toBeNull();
  await context.close();
});

test("D-48: Financial alone lists only its own account and no estate-work notices", async () => {
  const people = await call(finance, "GET", "/api/users");
  expect(people.status, people.text).toBe(200);
  expect(people.json().map((u: { id: string }) => u.id), "only itself").toEqual([finance.id]);
  const notices = await call(finance, "GET", "/api/notifications");
  expect(notices.status, notices.text).toBe(200);
  expect(notices.json().filter((n: { work_item_id: string | null }) => n.work_item_id), "no estate-work notices").toEqual([]);
});

test("P07-labels: the Access matrix group reads Workforce; Maintenance's Residential signpost is disabled and reads Residential Maintenance", async ({ browser }) => {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/access");
  await ready(page);
  await expect(page.getByText("Workforce", { exact: true }).first()).toBeVisible();
  await expect(page.locator("main")).not.toContainText("Workforce (Service 5)");
  // The default Office Admin holds no maintenance permission (O-30), and the signpost sits on the maintenance pages.
  await grant(admin, ["AccessFinancial", "ViewMaintenance"]);
  await page.goto("/maintenance/dashboard");
  await ready(page);
  await expect(page.getByRole("button", { name: "Residential Maintenance" })).toBeDisabled();
  await grant(admin, ["AccessFinancial"]);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});
