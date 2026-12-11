/**
 * Phase 20 (D-118, BMP-1093-10, BMP-086-21): one Financial journey, end to end, on the guarded,
 * disposable sample database with synthetic records only. Create a project -> BOQ items -> a purchase ->
 * a payment -> the ledger -> the review queue -> closeout -> print (the preview opens with the project's
 * title). Then the project's totals must agree on the dashboard, the ledger, the costing page and the
 * API. It follows specs 56 to 62 (helpers and selectors are copied here: those files export none).
 *
 * Money, in centavos: BOQ 100 x 500 + 50 x 200 + 10 x 300 = 63,000.00 (6,300,000); the purchase costs
 * 40,000.00 (4,000,000) and is paid in full; an income of 80,000.00 (8,000,000) is received.
 *
 * Who: the editor creates and records; the approver reviews and closes the project out.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial journey passphrase 2026";
const TAG = `${Date.now()}`;
const NAME = `Journey Works ${TAG}`;
const BUDGET = 6_300_000, COST = 4_000_000, INCOME = 8_000_000;

let office: APIRequestContext;
let admin: User, editor: User, approver: User;
let projectId = "", purchaseId = "";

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

async function account(username: string): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role: "OfficeAdmin", phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

/** Script errors and failed API calls the step didn't expect. */
function watch(page: Page, allowed: RegExp[] = []) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const line = `${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`;
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400 && !allowed.some((x) => x.test(line))) problems.push(line);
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

async function newPage(browser: import("@playwright/test").Browser) {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  return { context, page: await context.newPage() };
}

const totals = async (u: User) => (await call(u, "GET", `/api/financial/projects/${projectId}/totals`)).json();
const cents = async (page: Page, id: string) => Number(await page.getByTestId(id).getAttribute("data-cents"));
const manilaToday = () => new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);

/** Fills the BOQ form and saves it; the modal closes on success. */
async function fillItem(page: Page, name: string, quantity: string, unitPrice: string) {
  await page.getByTestId("fin-boq-name-input").fill(name);
  await page.getByTestId("fin-boq-quantity-input").fill(quantity);
  await page.getByTestId("fin-boq-unit-price-input").fill(unitPrice);
  await page.getByTestId("fin-boq-unit-price-input").press("Tab");
  await page.getByTestId("fin-boq-save").click();
  await expect(page.getByTestId("fin-boq-form")).toHaveCount(0);
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  editor = await account("fin67.editor");
  approver = await account("fin67.approver");
  await grant(editor, ["AccessFinancial", "ViewFinancial", "EditFinancial"]);
  await grant(approver, ["AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial"]);
  editor = await signIn(editor.username, OWN);
  approver = await signIn(approver.username, OWN);
});

test.afterAll(async () => {
  await office?.dispose();
});

test("1. the editor creates a project from the Financial list", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, editor, "/financial");
  await page.getByTestId("fin-new-project").click();
  await page.getByTestId("fin-project-name-input").fill(NAME);
  await page.getByTestId("fin-project-client-input").fill("Journey Client");
  await page.getByTestId("fin-project-save").click();
  await page.waitForURL(/\/financial\/projects\/[0-9a-f-]{36}$/);
  await expect(page.getByTestId("fin-project-title")).toHaveText(NAME);
  projectId = /\/financial\/projects\/([0-9a-f-]{36})/.exec(page.url())![1];
  const t = await totals(editor);
  expect([t.budget.cents, t.committed.cents, t.paid.cents, t.income.cents], "a new project starts at zero").toEqual([0, 0, 0, 0]);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("2. the editor adds three BOQ items and the budget is their sum", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-BOQ").click();
  await expect(page.getByTestId("fin-boq-empty")).toBeVisible();
  await page.getByTestId("fin-boq-empty-add").click();
  await fillItem(page, "Cement", "100", "500");
  await page.getByTestId("fin-boq-add").click();
  await fillItem(page, "Sand", "50", "200");
  await page.getByTestId("fin-boq-add").click();
  await fillItem(page, "Gravel", "10", "300");
  await expect(page.getByTestId("fin-boq-grand-total")).toHaveAttribute("data-cents", String(BUDGET));
  await expect(page.getByTestId("fin-boq-grand-total")).toContainText("63,000.00");
  expect((await totals(editor)).budget.cents).toBe(BUDGET);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("3. the editor adds a purchase: committed rises, nothing is paid yet", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Board").click();
  await expect(page.getByTestId("fin-pur-empty")).toBeVisible();
  await page.getByTestId("fin-pur-empty-add").click();
  await page.getByTestId("fin-pur-item").fill("Portland cement");
  await page.getByTestId("fin-pur-supplier").fill("Holcim");
  await page.getByTestId("fin-pur-actual").fill("40,000");
  await expect(page.getByTestId("fin-pur-live-effective")).toHaveAttribute("data-cents", String(COST));
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  const board = (await call(editor, "GET", `/api/financial/projects/${projectId}/purchases`)).json();
  expect(board.purchases).toHaveLength(1);
  purchaseId = board.purchases[0].id;
  expect(board.purchases[0].stage).toBe("quote");
  await expect(page.getByTestId("fin-total-pur-committed")).toHaveAttribute("data-cents", String(COST));
  const t = await totals(editor);
  expect([t.committed.cents, t.paid.cents]).toEqual([COST, 0]);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("4. the editor records the payment in full; an income is received", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Board").click();
  await page.locator(`[data-testid="fin-pur-card"][data-id="${purchaseId}"]`).getByTestId("fin-pur-open").click();
  await page.getByTestId("fin-pur-full").fill("40,000");
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect(page.getByTestId("fin-total-pur-full")).toHaveAttribute("data-cents", String(COST));
  // The income comes in through the API: this journey is about the purchase side's pages.
  const earned = await call(editor, "POST", `/api/financial/projects/${projectId}/incomes`, { date: manilaToday(), amount: "80,000", source: "Journey Client", category: "Down payment", notes: "", duplicate_ok: true });
  expect(earned.status, earned.text).toBe(200);
  const t = await totals(editor);
  expect([t.committed.cents, t.paid.cents, t.income.cents]).toEqual([COST, COST, INCOME]);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("5. the ledger shows the income and the payment, and its summary equals the totals", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-Ledger").click();
  await expect(page.getByTestId("fin-ledger")).toBeVisible();
  expect(await page.getByTestId("fin-led-row").count(), "at least the income and the purchase").toBeGreaterThanOrEqual(2);
  await expect(page.locator('[data-testid="fin-led-row"][data-kind="income"]')).toHaveCount(1);
  const t = await totals(editor);
  expect(await cents(page, "fin-led-sum-income")).toBe(INCOME);
  expect(await cents(page, "fin-led-sum-income")).toBe(t.income.cents);
  expect(await cents(page, "fin-led-sum-cash")).toBe(t.cash.cents);
  expect(t.cash.cents, "income less what was paid").toBe(INCOME - COST);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("6. the approver reviews: the queue loads, and nothing in it is about this project", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, approver, "/financial/review");
  const open = (await call(approver, "GET", "/api/financial/review?status=Open")).json();
  await expect(page.getByTestId("fin-review-count")).toHaveAttribute("data-total", String(open.total));
  const mine = JSON.stringify(open.items);
  expect(mine, "no open review item names this project, its purchase or its id").not.toContain(projectId);
  expect(mine).not.toContain(purchaseId);
  expect(mine).not.toContain("Portland cement");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("7. the approver closes the project out with the surplus as the default return", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, approver, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-Dashboard").click();
  await expect(page.getByTestId("fin-co-card")).toHaveCount(0);
  await page.getByTestId("fin-co-open").click();
  await expect(page.getByTestId("fin-co-surplus")).toHaveAttribute("data-cents", String(INCOME - COST));
  await page.getByTestId("fin-co-status").selectOption("Completed");
  await expect(page.getByTestId("fin-co-returned")).toHaveValue(/40,000\.00/);
  await page.getByTestId("fin-co-reference").fill("REF-67");
  await page.getByTestId("fin-co-auditor").fill("A. Auditor");
  await page.getByTestId("fin-co-notes").fill("Journey reconciled");
  await page.getByTestId("fin-co-save").click();
  await expect(page.getByTestId("fin-co-form")).toHaveCount(0);
  await expect(page.getByTestId("fin-co-card")).toHaveAttribute("data-status", "completed");
  await expect(page.getByTestId("fin-header-status")).toContainText("Completed");
  const p = (await call(approver, "GET", `/api/financial/projects/${projectId}`)).json();
  expect(p.status).toBe("completed");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("8. printing: the Purchases tab and the costing page open with the project's title", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, approver, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  await expect(page.getByTestId("fin-pur-table")).toBeVisible();
  await page.emulateMedia({ media: "print" });
  await expect(page.getByTestId("fin-print-title")).toContainText(`${NAME} — Purchases`);
  await expect(page.getByTestId("sidebar")).toBeHidden();
  await page.emulateMedia({ media: "screen" });
  await page.getByTestId("tab-Dashboard").click();
  await page.getByTestId("fin-costing-link").click();
  await expect(page.getByTestId("fin-costing")).toBeVisible();
  // The costing page is titled with the project's name.
  await expect(page.getByTestId("fin-cost-title")).toHaveText(NAME);
  await expect(page.getByTestId("fin-cost-header")).toContainText(NAME);
  await expect(page.getByTestId("fin-cost-print")).toBeVisible();
  await page.emulateMedia({ media: "print" });
  await expect(page.getByTestId("fin-cost-print")).toBeHidden();
  await expect(page.getByTestId("fin-cost-header")).toBeVisible();
  await expect(page.getByTestId("fin-cost-header")).toContainText(NAME);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("9. the totals agree on the dashboard, the ledger, the costing page and the API", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  const t = await totals(approver);
  expect([t.budget.cents, t.committed.cents, t.paid.cents, t.income.cents, t.cash.cents]).toEqual([BUDGET, COST, COST, INCOME, INCOME - COST]);
  await openPage(page, approver, `/financial/projects/${projectId}`);
  await page.getByTestId("tab-Dashboard").click();
  const dash = {
    budget: await cents(page, "fin-total-budget"),
    committed: await cents(page, "fin-total-committed"),
    paid: await cents(page, "fin-total-paid"),
    income: await cents(page, "fin-total-income"),
    variance: await cents(page, "fin-total-variance"),
    cash: await cents(page, "fin-total-cash"),
  };
  expect(dash).toEqual({ budget: t.budget.cents, committed: t.committed.cents, paid: t.paid.cents, income: t.income.cents, variance: t.variance.cents, cash: t.cash.cents });
  await page.getByTestId("tab-Ledger").click();
  await expect(page.getByTestId("fin-ledger")).toBeVisible();
  expect(await cents(page, "fin-led-sum-income"), "ledger income").toBe(dash.income);
  expect(await cents(page, "fin-led-sum-cash"), "ledger cash").toBe(dash.cash);
  await page.getByTestId("tab-Dashboard").click();
  await page.getByTestId("fin-costing-link").click();
  await expect(page.getByTestId("fin-costing")).toBeVisible();
  expect(await cents(page, "fin-cost-card-budget"), "costing budget").toBe(dash.budget);
  expect(await cents(page, "fin-cost-card-committed"), "costing committed").toBe(dash.committed);
  expect(await cents(page, "fin-cost-card-variance"), "costing variance").toBe(dash.variance);
  expect(await cents(page, "fin-cost-card-cash"), "costing cash").toBe(dash.cash);
  await expect(page.getByTestId("fin-cost-purchases-total").locator("td[data-cents]").first()).toHaveAttribute("data-cents", String(t.committed.cents));
  await expect(page.getByTestId("fin-cost-boq-total").locator("td[data-cents]")).toHaveAttribute("data-cents", String(t.budget.cents));
  await expect(page.getByTestId("fin-cost-incomes-total").locator("td[data-cents]")).toHaveAttribute("data-cents", String(t.income.cents));
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});
