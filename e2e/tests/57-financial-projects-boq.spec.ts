/**
 * Phase 14B: the Financial project pages (the list, a project's dashboard and its BOQ) on the guarded, disposable
 * sample database with synthetic records only. The server decides every refusal; the pages show its words and
 * its figures. Helpers and fixtures follow 56-financial-records.spec.ts (copied here: that file exports none).
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
type Design = "Classic" | "GoldenGate";

type BoqRow = { id: string; version: number; origin: string; name: string; category: string | null; quantity: string | null; total: { cents: number; text: string } | null; status: string };
type Project = { id: string; name: string; version: number; status: string | null; origin: string; source_id: string | null };

let office: APIRequestContext;
let admin: User;
let editor: User, approver: User, viewer: User;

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

/** The design belongs to each person: set it for every account that opens a page. */
async function setLook(design: Design) {
  for (const u of [viewer, editor, approver]) {
    if (!u) continue;
    const r = await call(u, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(r.status, r.text).toBe(204);
  }
}

function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const line = `${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`;
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400) problems.push(line);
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

async function openPage(page: Page, u: User, path: string) {
  const r = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await page.goto(path);
  await ready(page);
}

async function newContext(browser: import("@playwright/test").Browser) {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  return { context, page: await context.newPage() };
}

/** Names carry markup (BMP C-4): every page must show them as text. */
const named = (tag: string) => `Riverside Works ${tag} <img src=x onerror=window.__xss=1>`;

const projectsOf = async (u: User, status = "all") => (await call(u, "GET", `/api/financial/projects?status=${status}`)).json().items as Project[];
const demoOf = async (u: User) => (await projectsOf(u)).find((p) => p.source_id === "proj_demo_1")!;
const boqOf = async (u: User, id: string) => (await call(u, "GET", `/api/financial/projects/${id}/boq`)).json() as BoqRow[];
const totalsOf = async (u: User, id: string) => (await call(u, "GET", `/api/financial/projects/${id}/totals`)).json();

/** Manila's today as YYYY-MM-DD (UTC+8, no daylight saving). */
const manilaToday = () => new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);

async function makeProject(u: User, name: string) {
  const r = await call(u, "POST", "/api/financial/projects", { name, client: "Client", scope: "", start_date: null });
  expect(r.status, r.text).toBe(200);
  return r.json() as Project;
}

async function addApi(u: User, id: string, name: string, quantity: string, unit_price: string, at?: number) {
  const r = await call(u, "POST", `/api/financial/projects/${id}/boq${at === undefined ? "" : `?at=${at}`}`, { item_name: name, category: null, quantity, unit: null, unit_price });
  expect(r.status, r.text).toBe(200);
  return r.json() as BoqRow;
}

const rowOf = (page: Page, id: string) => page.locator(`[data-testid="fin-boq-row"][data-id="${id}"]`);
const pageNames = (page: Page) => page.locator('[data-testid="fin-boq-row"] [data-testid="fin-boq-name"]').allInnerTexts();

/** Fills the BOQ form and saves it; the modal closes on success. */
async function fillItem(page: Page, name: string, quantity: string, unitPrice: string) {
  await page.getByTestId("fin-boq-name-input").fill(name);
  await page.getByTestId("fin-boq-quantity-input").fill(quantity);
  await page.getByTestId("fin-boq-unit-price-input").fill(unitPrice);
  await page.getByTestId("fin-boq-unit-price-input").press("Tab");
  await page.getByTestId("fin-boq-save").click();
  await expect(page.getByTestId("fin-boq-form")).toHaveCount(0);
}

const projectIdOf = (page: Page) => new RegExp("/financial/projects/([0-9a-f-]{36})").exec(page.url())![1];

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  viewer = await account("fin57.viewer", "OfficeAdmin");
  editor = await account("fin57.editor", "OfficeAdmin");
  approver = await account("fin57.approver", "OfficeAdmin");
  await grant(viewer, ["AccessFinancial", "ViewFinancial"]);
  await grant(editor, ["AccessFinancial", "ViewFinancial", "EditFinancial"]);
  await grant(approver, ["AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial"]);
  viewer = await signIn(viewer.username, OWN);
  editor = await signIn(editor.username, OWN);
  approver = await signIn(approver.username, OWN);
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

test("an editor creates a project, edits it, and a stale edit is refused after another change", async ({ browser }) => {
  await setLook("Classic");
  const tag = `${Date.now()}`;
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, "/financial");
  // The sample's projects are listed; the empty state has its own test below.
  await page.getByTestId("fin-new-project").click();
  await expect(page.getByTestId("fin-project-start-input")).toHaveValue(manilaToday());
  await page.getByTestId("fin-project-save").click();
  await expect(page.getByTestId("fin-project-error-name")).toHaveText("Give the project a name.");
  await page.getByTestId("fin-project-name-input").fill(`Tower ${tag}`);
  await page.getByTestId("fin-project-client-input").fill("Acme");
  await page.getByTestId("fin-project-save").click();
  await page.waitForURL(/\/financial\/projects\/[0-9a-f-]{36}$/);
  await expect(page.getByTestId("fin-project-title")).toHaveText(`Tower ${tag}`);
  await expect(page.getByTestId("fin-project-client")).toHaveText("Acme");
  const id = projectIdOf(page);
  // The editor edits; the approver's delete control is not offered to an editor.
  await page.getByTestId("fin-edit-project").click();
  await expect(page.getByTestId("fin-delete-project")).toHaveCount(0);
  await page.getByTestId("fin-project-name-input").fill(`Tower renamed ${tag}`);
  await page.getByTestId("fin-project-save").click();
  await expect(page.getByTestId("fin-project-title")).toHaveText(`Tower renamed ${tag}`);
  // A second context changes the project; this page's next save is refused with the server's words.
  await page.getByTestId("fin-edit-project").click();
  const before = (await call(editor, "GET", `/api/financial/projects/${id}`)).json() as Project;
  const other = await call(editor, "PUT", `/api/financial/projects/${id}`, { version: before.version, name: `Changed elsewhere ${tag}`, client: "Acme", scope: "", start_date: null });
  expect(other.status, other.text).toBe(200);
  await page.getByTestId("fin-project-name-input").fill(`Stale ${tag}`);
  await page.getByTestId("fin-project-save").click();
  await expect(page.getByTestId("fin-project-error")).toHaveText("Somebody changed this first. Reload and try again.");
  await expect(page.getByTestId("fin-project-reload")).toBeVisible();
  expect(problems.filter((p) => !p.includes("409"))).toEqual([]);
  await context.close();
});

test("BOQ: the computed totals, the refusals with their words, and every placement keep the server's order", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `BOQ order ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${project.id}`);
  await page.getByTestId("tab-BOQ").click();
  await expect(page.getByTestId("fin-boq-empty")).toBeVisible();
  // Three items: the three amount spellings the form takes.
  await page.getByTestId("fin-boq-empty-add").click();
  await fillItem(page, "Cement", "1,500", "₱1,500");
  await page.getByTestId("fin-boq-add").click();
  await fillItem(page, "Sand", "2", "100+50");
  await page.getByTestId("fin-boq-add").click();
  await fillItem(page, "Gravel", "100+50", "1");
  const rows = await boqOf(editor, project.id);
  expect(rows.map((r) => [r.name, r.total?.cents])).toEqual([
    ["Cement", 225_000_000],
    ["Sand", 30_000],
    ["Gravel", 15_000],
  ]);
  await expect(rowOf(page, rows[0].id).getByTestId("fin-boq-total")).toHaveAttribute("data-cents", "225000000");
  await expect(rowOf(page, rows[1].id).getByTestId("fin-boq-total")).toHaveAttribute("data-cents", "30000");
  await expect(rowOf(page, rows[2].id).getByTestId("fin-boq-total")).toHaveAttribute("data-cents", "15000");
  await expect(page.getByTestId("fin-boq-grand-total")).toHaveAttribute("data-cents", "225045000");
  await expect(page.getByTestId("fin-boq-grand-total")).toContainText("2,250,450.00");
  // Refusals: a blank name and a zero quantity, each with its words, and nothing is saved.
  await page.getByTestId("fin-boq-add").click();
  await page.getByTestId("fin-boq-quantity-input").fill("0");
  await page.getByTestId("fin-boq-unit-price-input").fill("5");
  await page.getByTestId("fin-boq-save").click();
  await expect(page.getByTestId("fin-boq-error-name")).toHaveText("Say what the item is.");
  await expect(page.getByTestId("fin-boq-error-quantity")).toHaveText("The quantity must be more than zero.");
  await page.getByRole("button", { name: "Cancel" }).click();
  // The form was changed, so closing it asks first (D-92, H-15).
  await page.getByTestId("fin-discard-yes").click();
  expect((await boqOf(editor, project.id)).length).toBe(3);
  // Insert above Sand, insert below Sand, duplicate Cement, then move the new item up and down.
  await rowOf(page, rows[1].id).getByTestId("fin-boq-insert-above").click();
  await fillItem(page, "Above Sand", "1", "1");
  await rowOf(page, rows[1].id).getByTestId("fin-boq-insert-below").click();
  await fillItem(page, "Below Sand", "1", "1");
  await rowOf(page, rows[0].id).getByTestId("fin-boq-duplicate").click();
  await expect.poll(async () => (await boqOf(editor, project.id)).length).toBe(6);
  expect((await boqOf(editor, project.id))[1].name).toBe("Cement (copy)");
  const expected = async () => (await boqOf(editor, project.id)).map((r) => r.name);
  const want = ["Cement", "Cement (copy)", "Above Sand", "Sand", "Below Sand", "Gravel"];
  await expect.poll(() => pageNames(page)).toEqual(want);
  expect(await expected()).toEqual(want);
  const below = (await boqOf(editor, project.id)).find((r) => r.name === "Below Sand")!;
  await rowOf(page, below.id).getByTestId("fin-boq-move-up").click();
  const up = ["Cement", "Cement (copy)", "Above Sand", "Below Sand", "Sand", "Gravel"];
  await expect.poll(() => pageNames(page)).toEqual(up);
  expect(await expected()).toEqual(up);
  await rowOf(page, below.id).getByTestId("fin-boq-move-down").click();
  await expect.poll(() => pageNames(page)).toEqual(want);
  expect(await expected()).toEqual(want);
  await expect(page.getByTestId("fin-boq-count")).toHaveAttribute("data-total", "6");
  expect(problems).toEqual([]);
  await context.close();
});

test("BOQ search and Remaining only: the count follows the filter, and purchased items drop out of Remaining only", async ({ browser }) => {
  await setLook("Classic");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  const demo = await demoOf(viewer);
  const rows = await boqOf(viewer, demo.id);
  const remaining = rows.filter((r) => r.status !== "purchased").length;
  expect(remaining, "the demo has purchased and unpurchased items").toBeGreaterThan(0);
  expect(remaining).toBeLessThan(rows.length);
  await openPage(page, viewer, `/financial/projects/${demo.id}`);
  await page.getByTestId("tab-BOQ").click();
  await expect(page.getByTestId("fin-boq-count")).toHaveAttribute("data-total", String(rows.length));
  await expect(page.getByTestId("fin-boq-count")).toHaveAttribute("data-shown", String(rows.length));
  await page.getByTestId("fin-boq-remaining").check();
  await expect(page.getByTestId("fin-boq-count")).toHaveAttribute("data-shown", String(remaining));
  await page.getByTestId("fin-boq-remaining").uncheck();
  const first = rows[0].name;
  await page.getByTestId("fin-boq-search").fill(first.slice(0, 4).toUpperCase());
  const needle = first.slice(0, 4).toLowerCase();
  const hits = rows.filter((r) => r.name.toLowerCase().includes(needle) || (r.category ?? "").toLowerCase().includes(needle)).length;
  await expect(page.getByTestId("fin-boq-count")).toHaveAttribute("data-shown", String(hits));
  await expect(page.getByTestId("fin-boq-search")).toHaveValue(first.slice(0, 4).toUpperCase());
  expect(problems).toEqual([]);
  await context.close();
});

test("an approver deletes an empty project and an unlinked BOQ item with a reason; an imported item has no delete and the API refuses it", async ({ browser }) => {
  await setLook("Classic");
  const empty = await makeProject(approver, `Delete me ${Date.now()}`);
  const item = await addApi(approver, empty.id, "Stray item", "1", "10");
  const { context, page } = await newContext(browser);
  await openPage(page, approver, `/financial/projects/${empty.id}`);
  await page.getByTestId("tab-BOQ").click();
  await rowOf(page, item.id).getByTestId("fin-boq-delete").click();
  await page.getByTestId("fin-delete-reason").fill("Entered twice");
  await page.getByTestId("fin-delete-confirm").click();
  await expect(rowOf(page, item.id)).toHaveCount(0);
  expect((await boqOf(approver, empty.id)).length).toBe(0);
  // The project: the edit modal's delete, with a reason, goes back to the list.
  await page.getByTestId("fin-edit-project").click();
  await page.getByTestId("fin-delete-project").click();
  await page.getByTestId("fin-delete-reason").fill("Created by mistake");
  await page.getByTestId("fin-delete-confirm").click();
  await page.waitForURL(/\/financial$/);
  await expect(page.getByTestId("fin-project").filter({ hasText: empty.name })).toHaveCount(0);
  // An imported item: no delete control, and the API answers 409 for it.
  const demo = await demoOf(approver);
  const imported = (await boqOf(approver, demo.id)).find((r) => r.origin === "import");
  expect(imported, "the demo has an imported item").toBeTruthy();
  await openPage(page, approver, `/financial/projects/${demo.id}`);
  await page.getByTestId("tab-BOQ").click();
  await expect(rowOf(page, imported!.id).getByTestId("fin-boq-no-delete")).toBeVisible();
  await expect(rowOf(page, imported!.id).getByTestId("fin-boq-delete")).toHaveCount(0);
  const refused = await call(approver, "POST", `/api/financial/boq/${imported!.id}/delete`, { reason: "Try it", version: imported!.version });
  expect(refused.status, refused.text).toBe(409);
  await context.close();
});

test("a viewer sees the BOQ with no write controls, and a direct write answers 403", async ({ browser }) => {
  await setLook("Classic");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  const demo = await demoOf(viewer);
  await openPage(page, viewer, `/financial/projects/${demo.id}`);
  await page.getByTestId("tab-BOQ").click();
  await expect(page.getByTestId("fin-boq-table")).toBeVisible();
  await expect(page.getByTestId("fin-boq-add")).toHaveCount(0);
  await expect(page.getByTestId("fin-boq-edit")).toHaveCount(0);
  await expect(page.getByTestId("fin-boq-move-up")).toHaveCount(0);
  await expect(page.getByTestId("fin-edit-project")).toHaveCount(0);
  const item = (await boqOf(viewer, demo.id))[0];
  expect((await call(viewer, "POST", `/api/financial/projects/${demo.id}/boq`, { item_name: "x", category: null, quantity: "1", unit: null, unit_price: "1" })).status).toBe(403);
  expect((await call(viewer, "PUT", `/api/financial/boq/${item.id}`, { version: item.version, item_name: "x", category: null, quantity: "1", unit: null, unit_price: "1" })).status).toBe(403);
  expect((await call(viewer, "POST", `/api/financial/boq/${item.id}/move`, { to: 0, version: item.version })).status).toBe(403);
  expect(problems.filter((p) => !p.includes("403"))).toEqual([]);
  await context.close();
});

for (const design of ["Classic", "GoldenGate"] as const) {
  test(`the dashboard: stage counts, completion, the top five and the badge match the totals (${design})`, async ({ browser }) => {
    await setLook(design);
    const { context, page } = await newContext(browser);
    const demo = await demoOf(viewer);
    const t = await totalsOf(viewer, demo.id);
    await openPage(page, viewer, `/financial/projects/${demo.id}`);
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    await expect(page.getByTestId("fin-stage-quote")).toHaveAttribute("data-count", String(t.stage_counts.quote));
    await expect(page.getByTestId("fin-stage-deposit")).toHaveAttribute("data-count", String(t.stage_counts.deposit));
    await expect(page.getByTestId("fin-stage-delivered")).toHaveAttribute("data-count", String(t.stage_counts.delivered));
    await expect(page.getByTestId("fin-stage-paid")).toHaveAttribute("data-count", String(t.stage_counts.paid));
    await expect(page.getByTestId("fin-completion")).toHaveAttribute("data-done", String(t.boq_done));
    await expect(page.getByTestId("fin-completion")).toHaveAttribute("data-total", String(t.boq_total));
    await expect(page.getByTestId("fin-completion")).toContainText(`${t.boq_done} of ${t.boq_total} BOQ items purchased`);
    const bar = page.locator('[role="progressbar"]');
    await expect(bar).toHaveAttribute("aria-valuemax", "100");
    await expect(page.getByTestId("fin-top-item")).toHaveCount(Math.min(5, t.top_remaining.length));
    await expect(page.getByTestId("fin-top-item").first()).toContainText(t.top_remaining[0]?.name ?? "");
    await expect(page.getByTestId("fin-badge")).toContainText(t.badge);
    await page.getByTestId("fin-see-boq").click();
    await expect(page.getByTestId("tab-BOQ")).toHaveAttribute("aria-selected", "true");
    await context.close();
  });
}

test("the project list filter: Active, Closed and All, an empty filter offers New project, and the item form suggests names", async ({ browser }) => {
  await setLook("Classic");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  const count = async (s: string) => (await call(editor, "GET", `/api/financial/projects?status=${s}`)).json().total as number;
  const [active, closed, all] = [await count("active"), await count("closed"), await count("all")];
  // The sample's projects and every project made here are active: nothing is completed before closeout (Phase 16).
  expect(closed).toBe(0);
  await openPage(page, editor, "/financial");
  const filter = page.getByTestId("fin-filter-project-status");
  await expect(filter).toHaveValue("active");
  await expect(page.getByTestId("fin-projects")).toHaveAttribute("data-total", String(active));
  await filter.selectOption("closed");
  await expect(page.getByTestId("fin-projects-empty")).toContainText("No closed projects");
  await expect(page.getByTestId("fin-empty-new-project")).toBeVisible();
  await filter.selectOption("all");
  await expect(page.getByTestId("fin-projects")).toHaveAttribute("data-total", String(all));
  const demoRow = page.locator(`[data-testid=fin-project][data-project="${(await demoOf(editor)).id}"]`);
  await expect(demoRow.getByTestId("fin-project-status")).toHaveText("active");
  // The item form suggests the names already used (BMP-232-11).
  const demo = await demoOf(editor);
  const used = (await boqOf(editor, demo.id)).map((r) => r.name);
  await openPage(page, editor, `/financial/projects/${demo.id}`);
  await page.getByTestId("tab-BOQ").click();
  await page.getByTestId("fin-boq-add").click();
  await expect(page.getByTestId("fin-boq-name-input")).toHaveAttribute("list", "fin-boq-names");
  const offered = () => page.locator("#fin-boq-names option").evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value));
  await expect.poll(offered).toEqual(expect.arrayContaining(used));
  expect(problems).toEqual([]);
  await context.close();
});

test("the last tab and the last project are remembered after a reload", async ({ browser }) => {
  await setLook("Classic");
  const { context, page } = await newContext(browser);
  const demo = await demoOf(viewer);
  await openPage(page, viewer, `/financial/projects/${demo.id}`);
  await page.getByTestId("tab-BOQ").click();
  await page.reload();
  await ready(page);
  await expect(page.getByTestId("tab-BOQ")).toHaveAttribute("aria-selected", "true");
  await page.goto("/financial");
  await ready(page);
  await expect(page.getByTestId("fin-continue")).toContainText(demo.name);
  await page.getByTestId("fin-continue").click();
  await ready(page);
  await expect(page.getByTestId("fin-project-title")).toHaveText(demo.name);
  await context.close();
});

test("a name with markup shows as text on the list, the project page and the BOQ", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, named(`${Date.now()}`));
  await addApi(editor, project.id, named("item"), "1", "1");
  const { context, page } = await newContext(browser);
  await openPage(page, editor, "/financial");
  await expect(page.getByTestId("fin-project").filter({ hasText: "<img src=x" })).toHaveCount(1);
  await page.getByTestId("fin-project").filter({ hasText: "<img src=x" }).getByTestId("fin-project-name").click();
  await ready(page);
  await expect(page.getByTestId("fin-project-title")).toContainText("<img src=x");
  await page.getByTestId("tab-BOQ").click();
  await expect(page.getByTestId("fin-boq-name").first()).toContainText("<img src=x");
  expect(await page.evaluate(() => (window as unknown as { __xss?: number }).__xss)).toBeUndefined();
  expect(await page.locator("img[src='x']").count()).toBe(0);
  await context.close();
});

test("a second context sees a new BOQ item without reloading (live update)", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Live ${Date.now()}`);
  const { context, page } = await newContext(browser);
  await openPage(page, viewer, `/financial/projects/${project.id}`);
  await page.getByTestId("tab-BOQ").click();
  await expect(page.getByTestId("fin-boq-empty")).toBeVisible();
  await addApi(editor, project.id, "Arrives live", "2", "50");
  await expect(page.getByTestId("fin-boq-name").filter({ hasText: "Arrives live" })).toHaveCount(1, { timeout: 15_000 });
  await context.close();
});

test("the BOQ tab opens on the project page in both designs", async ({ browser }) => {
  for (const design of ["Classic", "GoldenGate"] as const) {
    await setLook(design);
    const { context, page } = await newContext(browser);
    const demo = await demoOf(viewer);
    await openPage(page, viewer, `/financial/projects/${demo.id}`);
    await page.getByTestId("tab-BOQ").click();
    await expect(page.getByTestId("fin-boq-table")).toBeVisible();
    await context.close();
  }
  await setLook("Classic");
});
