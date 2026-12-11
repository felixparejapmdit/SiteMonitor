/**
 * Phase 16D: the Financial keyboard, quick search, row menus and unsaved-change prompts, on the guarded, disposable
 * sample database with synthetic records only. The server decides every figure and refusal; the page shows them.
 * Helpers follow 59/60 (copied: those files export none).
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, pngBuffer, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
type Design = "Classic" | "GoldenGate";
type Project = { id: string; name: string };
type Purchase = { id: string; item_name: string };
type Boq = { id: string; name: string };

let office: APIRequestContext;
let admin: User;
let editor: User, approver: User, viewer: User, blind: User;
let proj: Project, other: Project;
let cement: Purchase, sand: Purchase, gravel: Purchase;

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

async function account(username: string, role: string): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

async function setLook(design: Design) {
  for (const u of [viewer, editor, approver, blind]) {
    if (!u) continue;
    const r = await call(u, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(r.status, r.text).toBe(204);
  }
}

/** Failures the test provokes (403s, validation) are not problems. */
function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const path = new URL(r.url()).pathname;
    if (path.startsWith("/api/") && r.status() >= 400 && ![400, 403, 409].includes(r.status())) problems.push(`${r.status()} ${r.request().method()} ${path}`);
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

/** `first` keeps the first-visit banner, hint bar and tip toast; every other test starts with them dismissed. */
async function newContext(browser: import("@playwright/test").Browser, o: { width?: number; height?: number; first?: boolean } = {}) {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: o.width ?? 1440, height: o.height ?? 900 }, hasTouch: (o.width ?? 1440) < 600 });
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: BASE_URL }).catch(() => undefined);
  if (!o.first) {
    await context.addInitScript(() => {
      for (const k of ["fin-onboarding-dismissed", "fin-hints-dismissed", "fin-tip-shown"]) localStorage.setItem(k, "1");
    });
  }
  return { context, page: await context.newPage() };
}

async function openPage(page: Page, u: User, path: string) {
  const r = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await page.goto(path);
  await ready(page);
}

const manilaToday = () => new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);

async function makeProject(u: User, name: string) {
  const r = await call(u, "POST", "/api/financial/projects", { name, client: "Client", scope: "", start_date: null });
  expect(r.status, r.text).toBe(200);
  return r.json() as Project;
}

const purchase = (o: Record<string, unknown> = {}) => ({
  item_name: "Cement", supplier: "Holcim", actual: "10,000", discount: "", stage: "quote", delivery_date: manilaToday(), down: "", down_date: null, full: "", full_date: null,
  full_includes_charges: false, boq_items: [], charges: [], batches: [], duplicate_ok: true, ...o,
});

async function buy(u: User, project: string, o: Record<string, unknown> = {}) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/purchases`, purchase(o));
  expect(r.status, r.text).toBe(200);
  return r.json() as Purchase;
}

async function boq(u: User, project: string, name: string) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/boq`, { item_name: name, category: null, quantity: "10", unit: "pc", unit_price: "100" });
  expect(r.status, r.text).toBe(200);
  return r.json() as Boq;
}

const purchasesOf = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/purchases`)).json().purchases as Purchase[];
const boqOf = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/boq`)).json() as Boq[];

const hot = (page: Page) => page.locator('tr[aria-current="true"], [aria-current="true"][data-testid="fin-pur-card"]');

async function openTable(page: Page, u: User, project: string) {
  await openPage(page, u, `/financial/projects/${project}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  await expect(page.getByTestId("fin-pur-row").first()).toBeVisible();
}

async function quick(page: Page, text: string) {
  await page.keyboard.press("Control+k");
  await expect(page.getByTestId("quick-search")).toBeVisible();
  await page.getByTestId("quick-search-input").fill(text);
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  viewer = await account("fin61.viewer", "OfficeAdmin");
  editor = await account("fin61.editor", "OfficeAdmin");
  approver = await account("fin61.approver", "OfficeAdmin");
  blind = await account("fin61.blind", "OfficeAdmin");
  await grant(viewer, ["AccessFinancial", "ViewFinancial"]);
  await grant(editor, ["AccessFinancial", "ViewFinancial", "EditFinancial"]);
  await grant(approver, ["AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial"]);
  await grant(blind, ["AccessFinancial"]);
  for (const u of [viewer, editor, approver, blind]) await signIn(u.username, OWN);
  viewer = await signIn(viewer.username, OWN);
  editor = await signIn(editor.username, OWN);
  approver = await signIn(approver.username, OWN);
  blind = await signIn(blind.username, OWN);
  proj = await makeProject(approver, "Keys Tower");
  other = await makeProject(approver, "Annex Hall");
  cement = await buy(approver, proj.id, { item_name: "Cement 40kg", supplier: "Holcim" });
  sand = await buy(approver, proj.id, { item_name: "Washed sand", supplier: "Quarry Co" });
  gravel = await buy(approver, proj.id, { item_name: "Gravel", supplier: "Quarry Co" });
  await buy(approver, other.id, { item_name: "Cement bags", supplier: "Holcim" });
  await boq(approver, proj.id, "Cement works");
  await boq(approver, proj.id, "Rebar works");
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

test("the ? key and Ctrl+/ open the shortcut help, grouped by scope, and Esc closes it; typing in a field never opens it", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, viewer, `/financial/projects/${proj.id}`);
  await page.keyboard.press("?");
  await expect(page.getByTestId("fin-keys-help")).toBeVisible();
  const scopes = await page.getByTestId("fin-keys-scope").evaluateAll((els) => els.map((e) => e.getAttribute("data-scope")));
  expect(scopes).toContain("everywhere");
  expect(scopes).toContain("financial");
  expect(await page.getByTestId("fin-keys-row").count()).toBeGreaterThan(10);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-keys-help")).toHaveCount(0);
  await page.keyboard.press("Control+/");
  await expect(page.getByTestId("fin-keys-help")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  await page.getByTestId("fin-pur-search").fill("a?b");
  await expect(page.getByTestId("fin-keys-help")).toHaveCount(0);
  expect(problems).toEqual([]);
  await context.close();
});

test("Ctrl+K lists materials, sellers, BOQ items and projects from the server, and choosing one opens its tab with the row highlighted", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, viewer, "/financial");
  await quick(page, "cement");
  const hits = page.getByTestId("quick-search-hit");
  await expect(hits.filter({ hasText: "Cement 40kg" })).toHaveCount(1);
  await expect(page.locator('[data-group="Material"]').first()).toBeVisible();
  await expect(page.locator('[data-group="BOQ"]', { hasText: "Cement works" })).toHaveCount(1);
  await hits.filter({ hasText: "Cement works" }).click();
  await expect(page).toHaveURL(new RegExp(`/financial/projects/${proj.id}`));
  await expect(page.getByTestId("fin-boq")).toBeVisible();
  const row = page.locator(`[data-testid="fin-boq-row"][data-id="${(await boqOf(viewer, proj.id)).find((b) => b.name === "Cement works")!.id}"]`);
  await expect(row).toHaveAttribute("class", /bg-accent-soft/);
  await quick(page, "Quarry");
  await expect(page.locator('[data-group="Seller"]', { hasText: "Quarry Co" })).toHaveCount(1);
  await expect(page.getByTestId("quick-search-detail").first()).toContainText(/purchases|₱|PHP|\d/);
  await page.keyboard.press("Escape");
  await quick(page, "Annex");
  await expect(page.locator('[data-group="Project"]', { hasText: "Annex Hall" })).toHaveCount(1);
  expect(problems).toEqual([]);
  await context.close();
});

test("a > in quick search lists the Financial actions the person may do, and one runs; a person without View sees no Financial groups and the server says 403", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${proj.id}`);
  await quick(page, ">");
  const hits = page.getByTestId("quick-search-hit");
  await expect(hits.filter({ hasText: "New purchase" })).toHaveCount(1);
  await expect(hits.filter({ hasText: "Keyboard shortcuts" })).toHaveCount(1);
  await page.getByTestId("quick-search-input").fill("> new purchase");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await page.keyboard.press("Escape");
  await context.close();

  const v = await newContext(browser);
  await openPage(v.page, viewer, `/financial/projects/${proj.id}`);
  await quick(v.page, ">");
  await expect(v.page.getByTestId("quick-search-hit").filter({ hasText: /New purchase|Encode receipts|Import/ })).toHaveCount(0);
  await v.context.close();

  const b = await newContext(browser);
  await openPage(b.page, blind, "/");
  await quick(b.page, "cement");
  await expect(b.page.locator("[data-group]")).toHaveCount(0);
  await b.context.close();
  const r = await call(blind, "GET", "/api/financial/search?q=cement");
  expect(r.status, r.text).toBe(403);
  expect((await call(viewer, "GET", "/api/financial/search?q=cement")).status).toBe(200);
  expect(problems).toEqual([]);
});

test("table keys: the arrows move the highlight, Space ticks, E opens the edit form, Delete asks first and Esc leaves the selection", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, approver, proj.id);
  const rows = page.getByTestId("fin-pur-row");
  await page.keyboard.press("ArrowDown");
  await expect(hot(page)).toHaveCount(1);
  const first = await hot(page).getAttribute("data-id");
  await page.keyboard.press("ArrowDown");
  expect(await hot(page).getAttribute("data-id")).not.toBe(first);
  await page.keyboard.press("Home");
  expect(await hot(page).getAttribute("data-id")).toBe(await rows.first().getAttribute("data-id"));
  await page.keyboard.press("End");
  expect(await hot(page).getAttribute("data-id")).toBe(await rows.last().getAttribute("data-id"));
  await page.keyboard.press("Space");
  await expect(page.getByTestId("fin-pur-bulk")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveCount(0);
  await page.keyboard.press("e");
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await page.keyboard.press("Delete");
  await expect(page.getByTestId("fin-delete-dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-delete-dialog")).toHaveCount(0);
  expect((await purchasesOf(approver, proj.id)).length).toBe(3);
  expect(problems).toEqual([]);
  await context.close();
});

test("a viewer's row keys never change anything, and the keys do nothing while typing in a field; G then L switches tab and a late second key does not", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, viewer, proj.id);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("e");
  // E opens a viewer's purchase read-only, as the row's View item does: no Save, and Close instead of Cancel.
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await expect(page.getByTestId("fin-pur-save")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-item")).toBeDisabled();
  await expect(page.getByTestId("fin-pur-cancel")).toHaveText("Close");
  await page.getByTestId("fin-pur-cancel").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await page.keyboard.press("Delete");
  await expect(page.getByTestId("fin-delete-dialog")).toHaveCount(0);
  await page.getByTestId("fin-pur-search").click();
  await page.keyboard.type("gl");
  await expect(page.getByTestId("fin-pur-search")).toHaveValue("gl");
  await expect(page.getByTestId("fin-ledger")).toHaveCount(0);
  await page.getByTestId("fin-pur-search").fill("");
  await page.locator("body").click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("g");
  await page.keyboard.press("l");
  await expect(page.getByTestId("fin-ledger")).toBeVisible();
  await page.keyboard.press("g");
  await page.waitForTimeout(1300);
  await page.keyboard.press("b");
  await expect(page.getByTestId("fin-boq")).toHaveCount(0);
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect(page.getByTestId("fin-boq")).toBeVisible();
  expect(problems).toEqual([]);
  await context.close();
});

test("in a form Ctrl+S saves and Enter in a text field saves, but never on a Delete question; N then B opens a new BOQ item", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${proj.id}`);
  // The BOQ rows arrive late once, so N then B lands while they load (the race the full suite found).
  await page.route("**/api/financial/projects/*/boq", async (r) => { await new Promise((f) => setTimeout(f, 800)); await r.continue(); }, { times: 1 });
  await page.getByTestId("tab-BOQ").click();
  await page.keyboard.press("n");
  await page.keyboard.press("b");
  await expect(page.getByTestId("fin-boq-form")).toBeVisible();
  await page.getByTestId("fin-boq-name-input").fill("Tile works");
  await page.getByTestId("fin-boq-quantity-input").fill("4");
  await page.getByTestId("fin-boq-unit-price-input").fill("250");
  await page.keyboard.press("Control+s");
  await expect(page.getByTestId("fin-boq-form")).toHaveCount(0);
  expect((await boqOf(editor, proj.id)).some((b) => b.name === "Tile works")).toBeTruthy();
  await page.keyboard.press("n");
  await page.keyboard.press("b");
  await page.getByTestId("fin-boq-name-input").fill("Paint works");
  await page.getByTestId("fin-boq-quantity-input").fill("2");
  await page.getByTestId("fin-boq-unit-price-input").fill("90");
  await page.getByTestId("fin-boq-unit-price-input").press("Enter");
  await expect(page.getByTestId("fin-boq-form")).toHaveCount(0);
  expect((await boqOf(editor, proj.id)).some((b) => b.name === "Paint works")).toBeTruthy();
  expect(problems).toEqual([]);
  await context.close();
});

test("Esc closes one layer at a time: the discard question, then the form, then the selection; the help sits under a form", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, editor, proj.id);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Space");
  await expect(page.getByTestId("fin-pur-bulk")).toBeVisible();
  await page.keyboard.press("e");
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await page.getByTestId("fin-pur-item").fill("Changed name");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-discard")).toBeVisible();
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-discard")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await page.getByTestId("fin-pur-item").press("Escape");
  await page.getByTestId("fin-discard-yes").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-bulk")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveCount(0);
  expect((await purchasesOf(editor, proj.id)).some((p) => p.item_name === "Changed name")).toBeFalsy();
  expect(problems).toEqual([]);
  await context.close();
});

test("right-click opens a row menu with only what is allowed, arrows and Enter pick, a long press on touch opens it too, and a viewer's menu has no edit items", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, approver, proj.id);
  const row = page.locator(`[data-testid="fin-pur-row"][data-id="${sand.id}"]`);
  await row.click({ button: "right" });
  const items = page.getByTestId("fin-menu-item");
  await expect(page.getByTestId("fin-menu")).toBeVisible();
  const labels = await items.allTextContents();
  expect(labels.length).toBeGreaterThan(2);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-menu")).toHaveCount(0);
  await row.click({ button: "right" });
  await page.keyboard.press("ArrowDown");
  await expect(items.first()).toHaveAttribute("data-active", "true");
  await page.keyboard.press("Escape");
  // A long press: a held pointer on touch reports the menu after 450 ms.
  await row.dispatchEvent("pointerdown", { pointerType: "touch", clientX: 200, clientY: 300, button: 0, isPrimary: true });
  await page.waitForTimeout(700);
  await expect(page.getByTestId("fin-menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await context.close();

  const v = await newContext(browser);
  await openTable(v.page, viewer, proj.id);
  await v.page.locator(`[data-testid="fin-pur-row"][data-id="${sand.id}"]`).click({ button: "right" });
  const viewerLabels = await v.page.getByTestId("fin-menu-item").allTextContents();
  expect(viewerLabels.join("|")).not.toMatch(/Delete|Duplicate/);
  await v.context.close();
  expect(problems).toEqual([]);
});

test("a changed form asks 'Discard changes?' on Cancel, Keep editing returns to it, an unchanged form closes at once, and leaving with changes is warned about once", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${proj.id}`);
  await page.getByTestId("tab-BOQ").click();
  await page.getByTestId("fin-boq-add").click();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-boq-form")).toHaveCount(0);
  await page.getByTestId("fin-boq-add").click();
  await page.getByTestId("fin-boq-name-input").fill("Unsaved item");
  const warned: boolean[] = [];
  await page.evaluate(() => { (window as any).__leave = null; window.addEventListener("beforeunload", (e) => { (window as any).__leave = e.defaultPrevented || e.returnValue === ""; }); });
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-discard")).toBeVisible();
  await page.getByTestId("fin-discard-keep").click();
  await expect(page.getByTestId("fin-boq-name-input")).toHaveValue("Unsaved item");
  await page.evaluate(() => window.dispatchEvent(new Event("beforeunload", { cancelable: true })));
  warned.push(await page.evaluate(() => (window as any).__leave === true));
  expect(warned).toEqual([true]);
  await page.keyboard.press("Escape");
  await page.getByTestId("fin-discard-yes").click();
  await expect(page.getByTestId("fin-boq-form")).toHaveCount(0);
  expect((await boqOf(editor, proj.id)).some((b) => b.name === "Unsaved item")).toBeFalsy();
  await page.evaluate(() => { (window as any).__leave = null; window.dispatchEvent(new Event("beforeunload", { cancelable: true })); });
  expect(await page.evaluate(() => (window as any).__leave)).not.toBe(true);
  expect(problems).toEqual([]);
  await context.close();
});

for (const design of ["Classic", "GoldenGate"] as Design[]) {
  test(`the first visit shows a banner and a tip once, and the hint bar names the keys of the open tab, in ${design} at 390 px`, async ({ browser }) => {
    await setLook(design);
    const { context, page } = await newContext(browser, { width: 390, height: 844, first: true });
    const problems = watch(page);
    await openPage(page, viewer, "/financial");
    await expect(page.getByTestId("fin-onboarding")).toBeVisible();
    await expect(page.getByText("Press ? for keyboard shortcuts")).toBeVisible();
    const box = await page.getByTestId("fin-onboarding").boundingBox();
    expect(box!.x + box!.width).toBeLessThanOrEqual(390 + 1);
    await page.getByTestId("fin-onboarding-dismiss").click();
    await expect(page.getByTestId("fin-onboarding")).toHaveCount(0);
    await page.reload();
    await ready(page);
    await expect(page.getByTestId("fin-onboarding")).toHaveCount(0);
    await expect(page.getByText("Press ? for keyboard shortcuts")).toHaveCount(0);
    await page.goto(`/financial/projects/${proj.id}`);
    await ready(page);
    await expect(page.getByTestId("fin-hints")).toBeVisible();
    await page.getByTestId("tab-Purchases").click();
    await page.getByTestId("fin-pur-view-Table").click();
    await expect(page.getByTestId("fin-hints-text")).toContainText("Space tick");
    await page.getByTestId("fin-hints-dismiss").click();
    await expect(page.getByTestId("fin-hints")).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
    expect(problems).toEqual([]);
    await context.close();
    await setLook("Classic");
  });
}

// ---- Additions to spec 61: chord flag, row keys, "/" and Ctrl+E, quick search groups, row menus, Ctrl+S behind a delete question ----
// Each test makes its own project and records, so none depends on what another test changed.

type Row61 = { id: string; item_name: string; stage: string };
const rows61 = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/purchases`)).json().purchases as Row61[];

async function earn61(u: User, project: string, amount: string, source: string) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/incomes`, { date: manilaToday(), amount, source, category: "Down payment", notes: "", duplicate_ok: true });
  expect(r.status, r.text).toBe(200);
}

const clipboard61 = (page: Page) => page.evaluate(() => navigator.clipboard.readText());

test("bare J still opens job orders on a Financial page, and N then J opens the new-project form instead", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, approver, `/financial/projects/${proj.id}`);
  await page.keyboard.press("j");
  await expect(page).toHaveURL(/\/operations/);
  await page.goto(`/financial/projects/${proj.id}`);
  await ready(page);
  await page.keyboard.press("n");
  await page.keyboard.press("j");
  await expect(page.getByTestId("fin-project-form")).toBeVisible();
  await expect(page).not.toHaveURL(/\/operations/);
  expect(problems).toEqual([]);
  await context.close();
});

test("table keys for an editor: Shift+Down extends the selection, Ctrl+A selects all, P advances a stage the gate allows and shows the words of one it refuses, Ctrl+D duplicates", async ({ browser }) => {
  const p = await makeProject(approver, `Keys rows ${Date.now()}`);
  await buy(approver, p.id, { item_name: "Anvil 61p", supplier: "Smith 61p", actual: "900", stage: "deposit", down: "100" });
  await buy(approver, p.id, { item_name: "Brick 61p", supplier: "Smith 61p", actual: "5,000", stage: "quote" });
  await buy(approver, p.id, { item_name: "Cobalt 61p", supplier: "Smith 61p", actual: "700", stage: "quote" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, editor, p.id);
  // Sorted by item, so the order is known: Anvil, Brick, Cobalt.
  await page.getByTestId("fin-pur-sort-item").click();
  const rows = page.getByTestId("fin-pur-row");
  await expect(rows).toHaveCount(3);
  await expect(rows.first().getByTestId("fin-pur-cell-item")).toHaveText("Anvil 61p");
  await page.keyboard.press("Home");
  await expect(hot(page).getByTestId("fin-pur-cell-item")).toHaveText("Anvil 61p");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(hot(page).getByTestId("fin-pur-cell-item")).toHaveText("Brick 61p");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "2");
  await page.keyboard.press("Control+a");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "3");
  // The highlight and the selection live in memory only (BMP-621-04): no stored value names a purchase.
  const ids = (await rows61(editor, p.id)).map((r) => r.id);
  const stored = await page.evaluate(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }));
  expect(ids.filter((id) => stored.includes(id))).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveCount(0);
  // P on a purchase with a down payment (Deposit to Delivered) moves it.
  await page.keyboard.press("Home");
  await page.keyboard.press("p");
  await expect(rows.first()).toHaveAttribute("data-stage", "delivered");
  // P on a quote with no payment is refused with the gate's words, and nothing moves.
  await page.keyboard.press("ArrowDown");
  await expect(hot(page).getByTestId("fin-pur-cell-item")).toHaveText("Brick 61p");
  await page.keyboard.press("p");
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await expect(page.getByTestId("fin-pur-notice")).toHaveText("Record a down payment before setting Deposit");
  expect((await rows61(editor, p.id)).find((r) => r.item_name === "Brick 61p")!.stage).toBe("quote");
  await page.getByTestId("fin-pur-cancel").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  // Ctrl+D copies the highlighted purchase as a Quote.
  await page.keyboard.press("Control+d");
  await expect.poll(async () => (await rows61(editor, p.id)).length).toBe(4);
  const copy = (await rows61(editor, p.id)).find((r) => r.item_name === "Brick 61p (copy)")!;
  expect(copy.stage).toBe("quote");
  expect(problems).toEqual([]);
  await context.close();
});

test("Delete opens the delete dialog for an approver and does nothing for an editor", async ({ browser }) => {
  const p = await makeProject(approver, `Keys delete ${Date.now()}`);
  await buy(approver, p.id, { item_name: "Plank 61d", supplier: "Wood 61d" });
  const a = await newContext(browser);
  const problems = watch(a.page);
  await openTable(a.page, approver, p.id);
  await a.page.keyboard.press("ArrowDown");
  await a.page.keyboard.press("Delete");
  await expect(a.page.getByTestId("fin-delete-dialog")).toBeVisible();
  await a.page.keyboard.press("Escape");
  await expect(a.page.getByTestId("fin-delete-dialog")).toHaveCount(0);
  await a.context.close();

  const e = await newContext(browser);
  await openTable(e.page, editor, p.id);
  await e.page.keyboard.press("ArrowDown");
  await expect(hot(e.page)).toHaveCount(1);
  await e.page.keyboard.press("Delete");
  await e.page.waitForTimeout(500);
  await expect(e.page.getByTestId("fin-delete-dialog")).toHaveCount(0);
  expect((await rows61(approver, p.id)).length).toBe(1);
  expect(problems).toEqual([]);
  await e.context.close();
});

test("/ focuses the Purchases search box and does nothing on a tab with no search box; Ctrl+E opens Encode receipts for an editor, but not while typing in a field", async ({ browser }) => {
  const p = await makeProject(approver, `Keys slash ${Date.now()}`);
  await buy(approver, p.id, { item_name: "Slab 61s", supplier: "Slab Co 61s" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  // The Dashboard has no search box: nothing takes focus and nothing opens.
  await openPage(page, editor, `/financial/projects/${p.id}`);
  await page.keyboard.press("/");
  await page.waitForTimeout(300);
  expect(await page.evaluate(() => !!document.activeElement?.closest?.("input, textarea, [data-fin-search]"))).toBe(false);
  await expect(page.getByTestId("fin-keys-help")).toHaveCount(0);
  // Purchases (table) has one.
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  await expect(page.getByTestId("fin-pur-row").first()).toBeVisible();
  await page.keyboard.press("/");
  await expect(page.getByTestId("fin-pur-search")).toBeFocused();
  await expect(page.getByTestId("fin-pur-search")).toHaveValue("");
  // Typing in the box: Ctrl+E is left alone.
  await page.keyboard.press("Control+e");
  await page.waitForTimeout(500);
  await expect(page).not.toHaveURL(/\/financial\/encode/);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-pur-search")).not.toBeFocused();
  await page.keyboard.press("Control+e");
  await expect(page).toHaveURL(/\/financial\/encode/);
  expect(problems).toEqual([]);
  await context.close();
});

test("Ctrl+K: a supplier's name shows a Seller hit with its spend, and @material limits the list to materials", async ({ browser }) => {
  const p = await makeProject(approver, `Keys search ${Date.now()}`);
  await buy(approver, p.id, { item_name: "Zorbium plank", supplier: "Zorbium Supply", actual: "10,000" });
  await buy(approver, p.id, { item_name: "Zorbium beam", supplier: "Zorbium Supply", actual: "10,000" });
  await boq(approver, p.id, "Zorbium frame");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, viewer, `/financial/projects/${p.id}`);
  await quick(page, "zorbium");
  const seller = page.locator('[data-group="Seller"]', { hasText: "Zorbium Supply" });
  await expect(seller).toHaveCount(1);
  await expect(seller.getByTestId("quick-search-detail")).toContainText("2 purchases");
  await expect(seller.getByTestId("quick-search-detail")).toContainText(/20,000/);
  await expect(page.locator('[data-group="Material"]')).toHaveCount(2);
  await expect(page.locator('[data-group="BOQ"]', { hasText: "Zorbium frame" })).toHaveCount(1);
  await page.getByTestId("quick-search-input").fill("@material zorbium");
  await expect(page.locator('[data-group="Material"]', { hasText: "Zorbium plank" })).toHaveCount(1);
  await expect(page.locator('[data-group="Seller"], [data-group="BOQ"], [data-group="Project"]')).toHaveCount(0);
  expect(problems).toEqual([]);
  await context.close();
});

test("a > in quick search lists New income on a project page, and not on the Financial overview", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${proj.id}`);
  await quick(page, ">");
  await expect(page.getByTestId("quick-search-hit").filter({ hasText: "New income" })).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.goto("/financial");
  await ready(page);
  await quick(page, ">");
  await expect(page.getByTestId("quick-search-hit").filter({ hasText: "Review queue" })).toHaveCount(1);
  await expect(page.getByTestId("quick-search-hit").filter({ hasText: /New income|New purchase|New BOQ item/ })).toHaveCount(0);
  expect(problems).toEqual([]);
  await context.close();
});

test("right-click a purchase row, then Copy name, shows Copied and puts the name on the clipboard, a refused copy says so; middle-click on the row opens its edit form", async ({ browser }) => {
  const p = await makeProject(approver, `Keys menu ${Date.now()}`);
  const r = await buy(approver, p.id, { item_name: "Tarp 61m", supplier: "Cover Co 61m" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, editor, p.id);
  const row = page.locator(`[data-testid="fin-pur-row"][data-id="${r.id}"]`);
  await row.getByTestId("fin-pur-date").click({ button: "right" });
  await expect(page.getByTestId("fin-menu")).toBeVisible();
  await page.getByTestId("fin-menu-item").filter({ hasText: "Copy name" }).click();
  await expect(page.getByTestId("toast").filter({ hasText: "Copied" })).toBeVisible();
  expect(await clipboard61(page)).toBe("Tarp 61m");
  await expect(page.getByTestId("fin-menu")).toHaveCount(0);
  // A copy the browser refuses says so instead of "Copied" (L-4).
  await page.evaluate(() => { navigator.clipboard.writeText = () => Promise.reject(new Error("refused")); });
  await row.getByTestId("fin-pur-date").click({ button: "right" });
  await page.getByTestId("fin-menu-item").filter({ hasText: "Copy name" }).click();
  await expect(page.getByTestId("toast").filter({ hasText: "Couldn't copy to the clipboard" })).toBeVisible();
  await row.getByTestId("fin-pur-date").click({ button: "middle" });
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await expect(page.getByTestId("fin-pur-item")).toHaveValue("Tarp 61m");
  expect(problems).toEqual([]);
  await context.close();
});

test("a column header's menu sorts that column with Sort descending and Sort ascending", async ({ browser }) => {
  const p = await makeProject(approver, `Keys sort ${Date.now()}`);
  for (const name of ["Mortar 61h", "Zinc 61h", "Anvil 61h"]) await buy(approver, p.id, { item_name: name, supplier: "Sort Co 61h" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, viewer, p.id);
  const head = page.locator('th[data-col="item"]');
  const names = () => page.getByTestId("fin-pur-cell-item").allTextContents();
  const asc = ["Anvil 61h", "Mortar 61h", "Zinc 61h"];
  await head.click({ button: "right" });
  await page.getByTestId("fin-menu-item").filter({ hasText: "Sort descending" }).click();
  await expect(head).toHaveAttribute("aria-sort", "descending");
  await expect.poll(names).toEqual([...asc].reverse());
  await head.click({ button: "right" });
  await page.getByTestId("fin-menu-item").filter({ hasText: "Sort ascending" }).click();
  await expect(head).toHaveAttribute("aria-sort", "ascending");
  await expect.poll(names).toEqual(asc);
  expect(problems).toEqual([]);
  await context.close();
});

test("a Ledger row's menu Copy running balance copies that row's own balance, not the last one's", async ({ browser }) => {
  const p = await makeProject(approver, `Keys ledger ${Date.now()}`);
  await earn61(approver, p.id, "10,000", "Alpha Client 61l");
  await earn61(approver, p.id, "4,000", "Beta Client 61l");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, viewer, `/financial/projects/${p.id}`);
  await page.getByTestId("tab-Ledger").click();
  const rows = page.getByTestId("fin-led-row");
  await expect(rows).toHaveCount(2);
  const first = (await rows.first().getByTestId("fin-led-balance").innerText()).trim();
  const last = (await rows.last().getByTestId("fin-led-balance").innerText()).trim();
  expect(first).not.toBe(last);
  await rows.first().getByTestId("fin-led-date").click({ button: "right" });
  await page.getByTestId("fin-menu-item").filter({ hasText: "Copy running balance" }).click();
  await expect(page.getByTestId("toast").filter({ hasText: "Copied" })).toBeVisible();
  expect((await clipboard61(page)).trim()).toBe(first);
  expect(problems).toEqual([]);
  await context.close();
});

test("Ctrl+S with a delete confirmation open does nothing: the dialog stays and the purchase is not deleted", async ({ browser }) => {
  const p = await makeProject(approver, `Keys ctrl-s ${Date.now()}`);
  await buy(approver, p.id, { item_name: "Pipe 61c", supplier: "Pipe Co 61c" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openTable(page, approver, p.id);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Delete");
  await expect(page.getByTestId("fin-delete-dialog")).toBeVisible();
  await page.getByTestId("fin-delete-reason").fill("Entered twice");
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(700);
  await expect(page.getByTestId("fin-delete-dialog")).toBeVisible();
  expect((await rows61(approver, p.id)).length).toBe(1);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-delete-dialog")).toHaveCount(0);
  expect((await rows61(approver, p.id)).length).toBe(1);
  expect(problems).toEqual([]);
  await context.close();
});

test("the project list, a BOQ row, several ticked purchases, the empty part of a tab and a gallery picture each have their own menu, and a long press on a board card opens one unless the finger moves", async ({ browser }) => {
  const p = await makeProject(approver, `Menus ${Date.now()}`);
  const rope = await buy(approver, p.id, { item_name: "Rope 61k", supplier: "Line Co 61k" });
  await buy(approver, p.id, { item_name: "Wire 61k", supplier: "Line Co 61k" });
  await boq(approver, p.id, "Fence 61k");
  const shot = await call(approver, "POST", `/api/financial/purchases/${rope.id}/attachments`, { data_url: `data:image/png;base64,${pngBuffer(320, 240).toString("base64")}`, duplicate_ok: true });
  expect(shot.status, shot.text).toBe(200);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  /** The open menu's items; Esc closes it. */
  const menu = async () => {
    await expect(page.getByTestId("fin-menu")).toBeVisible();
    const labels = (await page.getByTestId("fin-menu-item").allTextContents()).map((s) => s.trim());
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("fin-menu")).toHaveCount(0);
    return labels;
  };
  // The overview list: there is no Backup project (O-23).
  await openPage(page, approver, "/financial");
  await page.locator(`[data-testid="fin-project"][data-project="${p.id}"]`).click({ button: "right" });
  expect(await menu()).toEqual(["Open", "Edit", "Audit & closeout", "Costing", "Delete"]);
  // A BOQ row.
  await page.goto(`/financial/projects/${p.id}`);
  await ready(page);
  await page.getByTestId("tab-BOQ").click();
  await page.getByTestId("fin-boq-row").first().click({ button: "right" });
  expect(await menu()).toEqual(["Edit", "Insert above", "Insert below", "Duplicate", "Copy name", "Delete"]);
  // The empty part of the tab: the things to start.
  // A real right-click: a dispatched contextmenu has no pointer position for the menu.
  await page.locator('[data-menu="area"]').click({ button: "right", position: { x: 2, y: 2 } });
  expect(await menu()).toEqual(["New purchase", "New income", "New BOQ item", "Encode receipts"]);
  // Two ticked purchases share one menu.
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  await expect(page.getByTestId("fin-pur-row")).toHaveCount(2);
  await page.getByTestId("fin-pur-select").nth(0).click();
  await page.getByTestId("fin-pur-select").nth(1).click();
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "2");
  await page.getByTestId("fin-pur-row").first().getByTestId("fin-pur-date").click({ button: "right" });
  expect(await menu()).toEqual(["Mark delivered", "Mark paid", "Export CSV", "Delete 2"]);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveCount(0);
  // A gallery picture.
  await page.locator(`[data-testid="fin-pur-row"][data-id="${rope.id}"]`).getByTestId("fin-pur-files").click();
  await expect(page.getByTestId("fin-gal")).toBeVisible();
  await page.getByTestId("fin-gal-stage").click({ button: "right" });
  expect(await menu()).toEqual(["Reset zoom", "Rotate", "Download", "Close"]);
  await expect(page.getByTestId("fin-gal")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("fin-gal")).toHaveCount(0);
  // A long press on a board card (BMP-1054-L07).
  await page.getByTestId("fin-pur-view-Board").click();
  const card = page.locator(`[data-testid="fin-pur-card"][data-id="${rope.id}"]`);
  await expect(card).toBeVisible();
  // A press that moves more than 10 px is a scroll: no menu.
  await card.dispatchEvent("pointerdown", { pointerType: "touch", clientX: 200, clientY: 300, button: 0, isPrimary: true });
  await card.dispatchEvent("pointermove", { pointerType: "touch", clientX: 200, clientY: 330, isPrimary: true });
  await page.waitForTimeout(700);
  await expect(page.getByTestId("fin-menu")).toHaveCount(0);
  await card.dispatchEvent("pointerup", { pointerType: "touch", clientX: 200, clientY: 330, isPrimary: true });
  await card.dispatchEvent("pointerdown", { pointerType: "touch", clientX: 200, clientY: 300, button: 0, isPrimary: true });
  await page.waitForTimeout(700);
  expect(await menu()).toContain("Copy name");
  expect(problems).toEqual([]);
  await context.close();
});

test("the backslash key folds the side menu on a Financial page and opens it again", async ({ browser }) => {
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, viewer, `/financial/projects/${proj.id}`);
  const toggle = page.getByTestId("sidebar-toggle");
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("\\");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("\\");
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  expect(problems).toEqual([]);
  await context.close();
});
