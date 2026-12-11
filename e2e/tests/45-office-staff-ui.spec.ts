/**
 * Office Staff in the browser (audit p05#13 and cross#9; integration plan D-01).
 * Two accounts made through the admin API on the sample estate: one with no
 * grants, and one with the Construction workspace, one zone and "Move crew
 * between jobs". In SiteMonitor Classic and in macOS Golden Gate the sidebar
 * lists only the pages each account may open, and every one of them opens
 * without a script error or a refused or failed request, with an empty state
 * where there is nothing to show.
 *
 * Then a session ended elsewhere (a 401) leaves nothing of that person on the
 * tab for whoever signs in next (p06#5). Synthetic accounts only.
 */
import { APIRequestContext, Browser, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "office staff passphrase 2026";

type Design = "Classic" | "GoldenGate";

/** The sidebar of each account (everyone has Settings, for their own Appearance). */
const SIDEBAR = {
  bare: ["Today", "Settings"],
  crew: ["Today", "Report", "Schedule", "Equipment", "History", "Crew", "Assignments", "Personnel", "Settings"],
};

let office: APIRequestContext;
let bare: User, crew: User, monitor: User;

/** One account, signed in with its own password (new accounts must change the first one). */
async function account(username: string, role: string, extra: Record<string, unknown> = {}): Promise<User> {
  const made = await office.post("/api/users", {
    data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, ...extra },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const c = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${first.token}` } });
  const changed = await c.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  await c.dispose();
  return signIn(username, OWN);
}

/** The account's own Appearance, as Settings → Appearance saves it. */
async function setDesign(u: User, design: Design) {
  const c = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const res = await c.put("/api/auth/appearance", { data: { design, color: "Light", window: "FullScreen" } });
  expect(res.status(), await res.text()).toBe(204);
  await c.dispose();
}

/** Problems on the page: script errors, console errors, refused or failed responses. */
function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && problems.push(`console error: ${m.text()}`));
  page.on("response", (r) => r.status() >= 400 && problems.push(`${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`));
  return problems;
}

async function settle(page: Page) {
  // Some pages keep a request going (the live connection): don't wait for idle forever.
  await page.waitForLoadState("networkidle", { timeout: 5_000 }).catch(() => {});
  await expect(page.locator("main").first()).toBeVisible();
  await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
}

/** A window of its own, signed in as `u` (password sign-in, like the sign-in page), on the overview. */
async function open(browser: Browser, u: User) {
  const ctx = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await ctx.newPage();
  const problems = watch(page);
  const res = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(res.ok(), `sign-in as ${u.username} → ${res.status()}`).toBeTruthy();
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await settle(page);
  return { page, problems, close: () => ctx.close() };
}

const mainNav = (page: Page) => page.locator('[data-testid="sidebar"] nav[aria-label="Main"]');

/** The sidebar's pages, in order (a count badge is not part of the name). */
async function sidebar(page: Page): Promise<string[]> {
  const names = await mainNav(page).locator("a[aria-label]").evaluateAll((els) => els.map((e) => e.getAttribute("aria-label") ?? ""));
  return names.map((n) => n.replace(/, \d+ new$/, ""));
}

/** Opens each sidebar entry in turn. */
async function visitAll(page: Page, labels: string[]) {
  for (const label of labels) {
    await mainNav(page).locator(`a[aria-label="${label}"]`).click();
    await settle(page);
  }
}

function designOf(page: Page) {
  return page.evaluate(() => document.documentElement.dataset.design);
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const ana = (await (await office.get("/api/users")).json()).find((u: { username: string }) => u.username === "ana");
  expect(ana?.assigned_area_ids?.length, "the sample estate gives Ana zones").toBeGreaterThan(0);
  bare = await account("office.bare", "OfficeStaff");
  crew = await account("office.crew", "OfficeStaff", { assigned_area_ids: [ana.assigned_area_ids[0]] });
  const grant = await office.put("/api/access", {
    data: { changes: [{ user_id: crew.id, access: { granted: ["AccessConstruction", "ManageCrew"], revoked: [] } }] },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  monitor = await account("field.monitor", "SiteMonitor", { assigned_area_ids: ana.assigned_area_ids });
});

test.afterAll(async () => office?.dispose());

for (const design of ["Classic", "GoldenGate"] as Design[]) {
  test(`${design}: Office Staff with no grants sees Today and Settings, and every page it reaches opens cleanly`, async ({ browser }) => {
    await setDesign(bare, design);
    const { page, problems, close } = await open(browser, bare);
    expect(await designOf(page)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    expect(await sidebar(page)).toEqual(SIDEBAR.bare);
    // No workspace: the overview says how to get one instead of waiting for a map it can't have.
    await expect(page.getByTestId("no-workspace")).toBeVisible();
    await visitAll(page, SIDEBAR.bare);
    await expect(page.getByTestId("appearance-settings")).toBeVisible();

    // The estate's pages from a link or a bookmark: an explanation, not a refused request.
    for (const path of ["/decisions", "/agenda", "/equipment", "/archive", "/map-studio"]) {
      await page.goto(path);
      await settle(page);
      await expect(page.getByText("You don't have a workspace yet"), path).toBeVisible();
    }
    await page.goto("/crew");
    await settle(page);
    await expect(page.getByText("You don't have access to Crew")).toBeVisible();

    // Quick search offers its pages without asking for the workers list it may not read.
    const asked: string[] = [];
    page.on("request", (r) => asked.push(new URL(r.url()).pathname));
    await page.keyboard.press("Control+k");
    await page.getByTestId("quick-search-input").fill("sett");
    await expect(page.getByTestId("quick-search-hit").filter({ hasText: "Settings" }).first()).toBeVisible();
    await page.keyboard.press("Escape");
    expect(asked.filter((p) => p.startsWith("/api/workers")), "no workers list for quick search").toEqual([]);

    expect(problems, problems.join("\n")).toEqual([]);
    await close();
  });

  test(`${design}: Office Staff with a workspace, a zone and the crew permission sees just those pages, and each opens cleanly`, async ({ browser }) => {
    await setDesign(crew, design);
    const { page, problems, close } = await open(browser, crew);
    expect(await designOf(page)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    expect(await sidebar(page)).toEqual(SIDEBAR.crew);
    await expect(page.getByTestId("no-workspace")).toHaveCount(0);
    await expect(page.getByTestId("no-zones"), "it has a zone").toHaveCount(0);
    await visitAll(page, SIDEBAR.crew);
    expect(problems, problems.join("\n")).toEqual([]);
    await close();
  });
}

test("a session ended elsewhere leaves nothing of that person on the tab for the next one", async ({ browser }) => {
  // A notice for every Site Monitor, from the office.
  const note = `Hydraulic leak under the lift (spec 45, ${Date.now()})`;
  const assets: { id: string; is_retired: boolean }[] = (await (await office.get("/api/assets")).json()).assets;
  const asset = assets.find((a) => !a.is_retired)!;
  const reported = await office.post(`/api/assets/${asset.id}/report-issue`, {
    data: { health: "NeedsMaintenance", impact: "NoImpact", note, repair_eta: null, work_item_id: null, days_delayed: null },
  });
  expect(reported.ok(), await reported.text()).toBeTruthy();

  const ctx = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await ctx.newPage();
  const res = await page.request.post("/api/auth/login", { data: { username: monitor.username, password: OWN } });
  expect(res.ok(), `sign-in as ${monitor.username} → ${res.status()}`).toBeTruthy();
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.getByTestId("notice-row").filter({ hasText: note })).toBeVisible();
  await page.evaluate(() => ((window as unknown as { before?: string }).before = "the monitor's page"));

  // The office resets the password, which ends every session of the account.
  const reset = await office.post(`/api/users/${monitor.id}/reset-password`);
  expect(reset.ok(), await reset.text()).toBeTruthy();
  // The tab's next request is refused (unless the live update about the reset got there first).
  await page.getByRole("button", { name: "Dismiss notice" }).first().click({ timeout: 2_000 }).catch(() => {});
  // A fresh sign-in page: the page before is gone, with everything it held.
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { before?: string }).before ?? "gone").catch(() => "reloading"), { timeout: 15_000 })
    .toBe("gone");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.getByTestId("login-form")).toBeVisible();

  // The next person signs in on the same tab. Their notices can't load, so any notice shown would be left over.
  await page.route("**/api/notifications", (r) => r.abort());
  await page.getByTestId("login-username").fill(bare.username);
  await page.getByTestId("login-password").fill(OWN);
  await page.getByTestId("login-submit").click();
  await expect(page.getByTestId("signed-in-as")).toHaveText(bare.name);
  await expect(page.getByTestId("no-workspace")).toBeVisible();
  await expect(page.getByText(note)).toHaveCount(0);
  await expect(page.getByTestId("notice-row")).toHaveCount(0);
  await ctx.close();
});
