/**
 * Phase 15B: the Purchases tab of a Financial project (board, table, form, bulk actions) on the guarded,
 * disposable sample database with synthetic records only. The server decides every figure and refusal; the page
 * shows them. Helpers and fixtures follow 57-financial-projects-boq.spec.ts (copied: that file exports none).
 * Fixtures made through the API carry `duplicate_ok`, so the duplicate warning is only met where a test means to.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
type Design = "Classic" | "GoldenGate";

type Amount = { cents: number; text: string };
type Row = {
  id: string;
  version: number;
  origin: string;
  item_name: string;
  supplier: string | null;
  actual: Amount | null;
  discount: Amount | null;
  stage: string | null;
  delivery_date: string | null;
  down: Amount | null;
  down_date: string | null;
  full: Amount | null;
  full_date: string | null;
  full_includes_charges: boolean | null;
  boq_items: string[];
  charges: { id: string; date: string | null; description: string; amount: Amount; paid: boolean | null }[];
  batches: { id: string; quantity: string; unit: string | null; date: string | null; received: boolean | null }[];
  effective: number;
  paid: number;
  balance: number;
  next_stage: string | null;
  gate: string | null;
};
type Summary = { committed: number; down: number; full: number; paid_charges: number; paid: number; balance: number };
type Project = { id: string; name: string; version: number; source_id: string | null };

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

/** Failures the test provokes (refusals, duplicate warnings, 403s) are not problems. */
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

async function openPage(page: Page, u: User, path: string) {
  const r = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await page.goto(path);
  await ready(page);
}

async function newContext(browser: import("@playwright/test").Browser, width = 1440, height = 900) {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width, height } });
  return { context, page: await context.newPage() };
}

/** Opens a project's Purchases tab, in the Board or the Table. */
async function openPurchases(page: Page, u: User, project: string, view: "Board" | "Table" = "Board") {
  await openPage(page, u, `/financial/projects/${project}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId(`fin-pur-view-${view}`).click();
  // A project with no purchases shows the empty state instead of an empty board or table.
  await expect(page.getByTestId(view === "Board" ? "fin-pur-board" : "fin-pur-table").or(page.getByTestId("fin-pur-empty"))).toBeVisible();
}

const projectsOf = async (u: User) => (await call(u, "GET", "/api/financial/projects?status=all")).json().items as Project[];
const demoOf = async (u: User) => (await projectsOf(u)).find((p) => p.source_id === "proj_demo_1")!;
const boardOf = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/purchases`)).json() as { purchases: Row[]; summary: Summary };
const rowsOf = async (u: User, project: string) => (await boardOf(u, project)).purchases;
const totalsOf = async (u: User, id: string) => (await call(u, "GET", `/api/financial/projects/${id}/totals`)).json();

/** Manila's today as YYYY-MM-DD (UTC+8, no daylight saving). */
const manilaToday = () => new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);

async function makeProject(u: User, name: string) {
  const r = await call(u, "POST", "/api/financial/projects", { name, client: "Client", scope: "", start_date: null });
  expect(r.status, r.text).toBe(200);
  return r.json() as Project;
}

async function addBoq(u: User, project: string, name: string) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/boq`, { item_name: name, category: null, quantity: "1", unit: null, unit_price: "100" });
  expect(r.status, r.text).toBe(200);
  return r.json() as { id: string };
}

/** The form's body: every field the server reads, with the defaults a test overrides. */
const body = (o: Record<string, unknown> = {}) => ({
  item_name: "Cement",
  supplier: "Holcim",
  actual: "10,000",
  discount: "",
  stage: "quote",
  delivery_date: manilaToday(),
  down: "",
  down_date: null,
  full: "",
  full_date: null,
  full_includes_charges: false,
  boq_items: [],
  charges: [],
  batches: [],
  duplicate_ok: true,
  ...o,
});

async function buy(u: User, project: string, o: Record<string, unknown> = {}) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/purchases`, body(o));
  expect(r.status, r.text).toBe(200);
  return r.json() as Row;
}

/** A stored purchase as the form would send it back, for a change made through the API. */
const asInput = (r: Row) =>
  body({
    item_name: r.item_name,
    supplier: r.supplier ?? "",
    actual: r.actual?.text ?? "",
    discount: r.discount?.text ?? "",
    stage: r.stage ?? "quote",
    delivery_date: r.delivery_date,
    down: r.down?.text ?? "",
    down_date: r.down_date,
    full: r.full?.text ?? "",
    full_date: r.full_date,
    full_includes_charges: r.full_includes_charges ?? false,
    boq_items: r.boq_items,
    charges: r.charges.map((c) => ({ id: c.id, date: c.date, description: c.description, amount: c.amount.text, paid: c.paid ?? true })),
    batches: r.batches.map((b) => ({ id: b.id, quantity: b.quantity, unit: b.unit ?? "", date: b.date, received: b.received ?? false })),
  });

const cardOf = (page: Page, id: string) => page.locator(`[data-testid="fin-pur-card"][data-id="${id}"]`);
const rowOfId = (page: Page, id: string) => page.locator(`[data-testid="fin-pur-row"][data-id="${id}"]`);
const tableItems = (page: Page) => page.locator('[data-testid="fin-pur-row"] [data-testid="fin-pur-cell-item"]').allInnerTexts();

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  viewer = await account("fin58.viewer", "OfficeAdmin");
  editor = await account("fin58.editor", "OfficeAdmin");
  approver = await account("fin58.approver", "OfficeAdmin");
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

test("an editor adds a purchase with a charge, a batch and a BOQ link; the card and summary show the engine's figures; a down payment makes it Deposit; a stale edit is refused", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases add ${Date.now()}`);
  const boq = await addBoq(editor, project.id, "Cement bags");
  await addBoq(editor, project.id, "Gravel");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id);
  await expect(page.getByTestId("fin-pur-empty")).toBeVisible();
  await page.getByTestId("fin-pur-empty-add").click();
  await expect(page.getByTestId("fin-pur-delivery")).toHaveValue(manilaToday());
  await page.getByTestId("fin-pur-item").fill("Portland cement");
  await page.getByTestId("fin-pur-supplier").fill("Holcim");
  await page.getByTestId("fin-pur-actual").fill("10,000");
  await page.getByTestId("fin-pur-discount-input").fill("500");
  await page.getByTestId("fin-pur-boq-search").fill("cement");
  await expect(page.getByTestId("fin-pur-boq-option")).toHaveCount(1);
  await page.getByTestId("fin-pur-boq-option").getByRole("checkbox").check();
  await page.getByTestId("fin-pur-charge-add").click();
  await expect(page.getByTestId("fin-pur-charge-paid")).toBeChecked();
  await page.getByTestId("fin-pur-charge-description").fill("Hauling");
  await page.getByTestId("fin-pur-charge-amount").fill("1,000");
  await page.getByTestId("fin-pur-batch-add").click();
  await page.getByTestId("fin-pur-batch-quantity").fill("10");
  await page.getByTestId("fin-pur-batch-unit").fill("bags");
  // The live figures: 10,000 less 500 plus 1,000 of charges; no payment yet, so it saves as a Quote.
  await expect(page.getByTestId("fin-pur-live-effective")).toHaveAttribute("data-cents", "1050000");
  await expect(page.getByTestId("fin-pur-live-stage")).toHaveAttribute("data-stage", "quote");
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  const [saved] = await rowsOf(editor, project.id);
  expect([saved.effective, saved.stage, saved.boq_items, saved.charges.length, saved.batches.length]).toEqual([1050000, "quote", [boq.id], 1, 1]);
  const card = cardOf(page, saved.id);
  await expect(card.getByTestId("fin-pur-effective")).toHaveAttribute("data-cents", "1050000");
  await expect(card.getByTestId("fin-pur-charges")).toContainText("1,000.00");
  await expect(card.getByTestId("fin-pur-batches")).toHaveText("0 of 1 received");
  await expect(page.getByTestId("fin-total-pur-committed")).toHaveAttribute("data-cents", "1050000");
  // A down payment moves it to Deposit when it is saved.
  await card.getByTestId("fin-pur-open").click();
  await page.getByTestId("fin-pur-down").fill("2,000");
  await expect(page.getByTestId("fin-pur-live-stage")).toHaveAttribute("data-stage", "deposit");
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-col-deposit")).toHaveAttribute("data-count", "1");
  await expect(page.getByTestId("fin-total-pur-down")).toHaveAttribute("data-cents", "200000");
  const [deposit] = await rowsOf(editor, project.id);
  expect(deposit.stage).toBe("deposit");
  // A stale edit: the form was opened on this version, somebody else saves, and the save is refused in words.
  await cardOf(page, deposit.id).getByTestId("fin-pur-open").click();
  const other = await call(editor, "PUT", `/api/financial/purchases/${deposit.id}`, { version: deposit.version, ...asInput(deposit), supplier: "Elsewhere Co" });
  expect(other.status, other.text).toBe(200);
  await page.getByTestId("fin-pur-supplier").fill("Stale Co");
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form-error")).toHaveText("Somebody changed this first. Reload and try again.");
  expect((await rowsOf(editor, project.id))[0].supplier).toBe("Elsewhere Co");
  expect(problems).toEqual([]);
  await context.close();
});

test("the stage gates: Move to Paid without a payment opens the form with the server's words; recording the full payment then moves it", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases gates ${Date.now()}`);
  const row = await buy(editor, project.id, { item_name: "Tiles", actual: "5,000", stage: "delivered" });
  expect(row.gate).toBe("Record a payment before setting Paid");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id);
  const card = cardOf(page, row.id);
  await expect(card.getByTestId("fin-pur-advance")).toHaveText("Move to Paid");
  await card.getByTestId("fin-pur-advance").click();
  await expect(page.getByTestId("fin-pur-notice")).toHaveText("Record a payment before setting Paid");
  await expect(page.getByTestId("fin-pur-stage-input")).toHaveValue("paid");
  await expect(page.getByTestId("fin-pur-live-gate")).toHaveText("Record a payment before setting Paid");
  // The server holds the same gate: saving without a payment is refused and nothing moves.
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form-error")).toContainText("payment");
  expect((await rowsOf(editor, project.id))[0].stage).toBe("delivered");
  await page.getByTestId("fin-pur-full").fill("5,000");
  await expect(page.getByTestId("fin-pur-live-gate")).toHaveCount(0);
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-col-paid")).toHaveAttribute("data-count", "1");
  expect((await rowsOf(editor, project.id))[0].stage).toBe("paid");
  // A purchase with no gate moves in one press, and the board shows the stored row.
  const lamps = await buy(editor, project.id, { item_name: "Lamps", actual: "900", stage: "deposit", down: "100" });
  await expect(cardOf(page, lamps.id)).toBeVisible({ timeout: 15_000 });
  await cardOf(page, lamps.id).getByTestId("fin-pur-advance").click();
  await expect(cardOf(page, lamps.id)).toHaveAttribute("data-stage", "delivered");
  expect(problems).toEqual([]);
  await context.close();
});

test("a same-day duplicate asks first; Go back keeps the form, and Save anyway saves it", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases duplicate ${Date.now()}`);
  await buy(editor, project.id, { item_name: "Rebar", supplier: "Steel Co", actual: "20,000" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id);
  await page.getByTestId("fin-pur-add").click();
  await page.getByTestId("fin-pur-item").fill("Rebar 10mm");
  await page.getByTestId("fin-pur-supplier").fill("steel co");
  await page.getByTestId("fin-pur-actual").fill("20,000");
  await page.getByTestId("fin-pur-save").click();
  await expect(page.getByTestId("fin-pur-dup")).toBeVisible();
  await expect(page.getByTestId("fin-pur-dup-words")).not.toHaveText("");
  expect(await rowsOf(editor, project.id)).toHaveLength(1);
  await page.getByTestId("fin-pur-dup-back").click();
  await expect(page.getByTestId("fin-pur-dup")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await page.getByTestId("fin-pur-save").click();
  await page.getByTestId("fin-pur-dup-save").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect.poll(async () => (await rowsOf(editor, project.id)).length).toBe(2);
  expect(problems).toEqual([]);
  await context.close();
});

test("the table: search, sort and the amount range survive a reload; Shift-click selects a range; bulk Mark Delivered moves them; bulk Mark Paid with one unpaid purchase changes nothing and names it", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases table ${Date.now()}`);
  const mk = (item_name: string, supplier: string, actual: string, day: string, full = "") => buy(editor, project.id, { item_name, supplier, actual, delivery_date: day, full });
  const alpha = await mk("Alpha pipe", "Zeta Co", "1,000", "2026-03-01");
  const beta = await mk("Beta wire", "Alpha Co", "2,000", "2026-03-02");
  const gamma = await mk("Gamma tile", "Zeta Co", "3,000", "2026-03-03");
  const delta = await mk("Delta paint", "Beta Co", "4,000", "2026-03-04", "4,000");
  const eps = await mk("Eps lamp", "Alpha Co", "5,000", "2026-03-05", "5,000");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id, "Table");
  await expect(page.getByTestId("fin-pur-row")).toHaveCount(5);
  // Search takes the item or the supplier, and the range reads the effective price.
  await page.getByTestId("fin-pur-search").fill("alpha");
  await expect(page.getByTestId("fin-pur-shown")).toHaveAttribute("data-shown", "3");
  await page.getByTestId("fin-pur-sort-price").click();
  await page.getByTestId("fin-pur-sort-price").click();
  await page.getByTestId("fin-pur-min").fill("2,000");
  await page.getByTestId("fin-pur-max").fill("4,000");
  await expect(page.getByTestId("fin-pur-shown")).toHaveAttribute("data-shown", "1");
  await expect.poll(() => tableItems(page)).toEqual(["Beta wire"]);
  await page.waitForTimeout(400);
  await page.reload();
  await ready(page);
  await expect(page.getByTestId("fin-pur-table")).toBeVisible();
  await expect(page.getByTestId("fin-pur-search")).toHaveValue("alpha");
  await expect(page.getByTestId("fin-pur-min")).toHaveValue("2,000");
  await expect(page.getByTestId("fin-pur-max")).toHaveValue("4,000");
  await expect(page.locator('th:has([data-testid="fin-pur-sort-price"])')).toHaveAttribute("aria-sort", "descending");
  await expect(page.getByTestId("fin-pur-shown")).toHaveAttribute("data-shown", "1");
  // Clear the filters: price, highest first.
  await page.getByTestId("fin-pur-search").fill("");
  await page.getByTestId("fin-pur-min").fill("");
  await page.getByTestId("fin-pur-max").fill("");
  await expect.poll(() => tableItems(page)).toEqual(["Eps lamp", "Delta paint", "Gamma tile", "Beta wire", "Alpha pipe"]);
  // Click the first, Shift-click the third: three rows, in the order shown.
  await page.getByTestId("fin-pur-select").nth(0).click();
  await page.getByTestId("fin-pur-select").nth(2).click({ modifiers: ["Shift"] });
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "3");
  for (const r of [eps, delta, gamma]) await expect(rowOfId(page, r.id).getByTestId("fin-pur-select")).toBeChecked();
  for (const r of [beta, alpha]) await expect(rowOfId(page, r.id).getByTestId("fin-pur-select")).not.toBeChecked();
  await page.getByTestId("fin-pur-bulk-delivered").click();
  await expect(page.getByTestId("fin-pur-bulk")).toHaveCount(0);
  await expect.poll(async () => (await rowsOf(editor, project.id)).filter((r) => r.stage === "delivered").map((r) => r.id).sort()).toEqual([eps.id, delta.id, gamma.id].sort());
  // Mark Paid with one unpaid purchase (Gamma has no payment): nothing changes, the words name it, the selection stays.
  await page.getByTestId("fin-pur-select").nth(0).click();
  await page.getByTestId("fin-pur-select").nth(2).click({ modifiers: ["Shift"] });
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "3");
  await page.getByTestId("fin-pur-bulk-paid").click();
  await expect(page.getByTestId("fin-pur-error")).toContainText("Nothing was changed");
  await expect(page.getByTestId("fin-pur-error")).toContainText("Gamma tile");
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "3");
  expect((await rowsOf(editor, project.id)).filter((r) => r.stage === "paid")).toHaveLength(0);
  // Without Gamma it goes through, and the selection clears.
  await rowOfId(page, gamma.id).getByTestId("fin-pur-select").click();
  await page.getByTestId("fin-pur-bulk-paid").click();
  await expect(page.getByTestId("fin-pur-bulk")).toHaveCount(0);
  await expect.poll(async () => (await rowsOf(editor, project.id)).filter((r) => r.stage === "paid").map((r) => r.id).sort()).toEqual([eps.id, delta.id].sort());
  expect(problems).toEqual([]);
  await context.close();
});

test("an approver moves a purchase back with a reason and deletes one with a reason; an editor sees no Delete and no earlier stages; an imported purchase has no Delete", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases approve ${Date.now()}`);
  const cable = await buy(editor, project.id, { item_name: "Cable", actual: "3,000", stage: "delivered", down: "1,000" });
  const spare = await buy(editor, project.id, { item_name: "Spare", actual: "700" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id);
  await cardOf(page, cable.id).getByTestId("fin-pur-open").click();
  await expect(page.locator('[data-testid="fin-pur-stage-input"] option[value="deposit"]')).toBeDisabled();
  await expect(page.locator('[data-testid="fin-pur-stage-input"] option[value="quote"]')).toBeDisabled();
  await expect(page.getByTestId("fin-pur-stage-hint")).toContainText("Approve Financial decisions");
  await expect(page.getByTestId("fin-pur-delete")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-duplicate")).toBeVisible();
  await context.close();

  const ap = await newContext(browser);
  const problems2 = watch(ap.page);
  await openPurchases(ap.page, approver, project.id);
  await cardOf(ap.page, cable.id).getByTestId("fin-pur-open").click();
  await ap.page.getByTestId("fin-pur-stage-input").selectOption("deposit");
  await ap.page.getByTestId("fin-pur-save").click();
  await expect(ap.page.getByTestId("fin-pur-error-reason")).toHaveText("Say why this purchase moves back a stage.");
  await ap.page.getByTestId("fin-pur-reason").fill("Delivery was rejected");
  await ap.page.getByTestId("fin-pur-save").click();
  await expect(ap.page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect(ap.page.getByTestId("fin-pur-col-deposit")).toHaveAttribute("data-count", "1");
  expect((await rowsOf(approver, project.id)).find((r) => r.id === cable.id)!.stage).toBe("deposit");
  // Delete asks for a reason and removes the purchase.
  await cardOf(ap.page, spare.id).getByTestId("fin-pur-open").click();
  await ap.page.getByTestId("fin-pur-delete").click();
  await expect(ap.page.getByTestId("fin-delete-confirm")).toBeDisabled();
  await ap.page.getByTestId("fin-delete-reason").fill("Entered twice");
  await ap.page.getByTestId("fin-delete-confirm").click();
  await expect(cardOf(ap.page, spare.id)).toHaveCount(0);
  expect((await rowsOf(approver, project.id)).map((r) => r.id)).toEqual([cable.id]);
  // An imported purchase: marked, and no Delete even for an approver.
  const demo = await demoOf(approver);
  await openPurchases(ap.page, approver, demo.id);
  await ap.page.getByTestId("fin-pur-open").first().click();
  await expect(ap.page.getByTestId("fin-pur-imported")).toBeVisible();
  await expect(ap.page.getByTestId("fin-pur-delete")).toHaveCount(0);
  expect([...problems, ...problems2]).toEqual([]);
  await ap.context.close();
});

test("a viewer sees the board, the table and a read-only form with no write controls, and a direct write answers 403", async ({ browser }) => {
  await setLook("Classic");
  const demo = await demoOf(viewer);
  const [first] = await rowsOf(viewer, demo.id);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, viewer, demo.id);
  await expect(page.getByTestId("fin-pur-card").first()).toBeVisible();
  await expect(page.getByTestId("fin-pur-add")).toHaveCount(0);
  await expect(page.getByTestId("fin-pur-advance")).toHaveCount(0);
  await page.getByTestId("fin-pur-view-Table").click();
  await expect(page.getByTestId("fin-pur-table")).toBeVisible();
  await rowOfId(page, first.id).getByTestId("fin-pur-cell-item").dblclick();
  await expect(page.getByTestId("fin-pur-cell-input")).toHaveCount(0);
  await page.getByTestId("fin-pur-select").first().click();
  await expect(page.getByTestId("fin-pur-bulk")).toBeVisible();
  for (const id of ["fin-pur-bulk-delivered", "fin-pur-bulk-paid", "fin-pur-bulk-delete"]) await expect(page.getByTestId(id)).toHaveCount(0);
  await rowOfId(page, first.id).getByTestId("fin-pur-open").click();
  await expect(page.getByTestId("fin-pur-form")).toBeVisible();
  await expect(page.getByTestId("fin-pur-item")).toBeDisabled();
  await expect(page.getByTestId("fin-pur-item")).toHaveValue(first.item_name);
  for (const id of ["fin-pur-save", "fin-pur-duplicate", "fin-pur-delete", "fin-pur-charge-add", "fin-pur-batch-add"]) await expect(page.getByTestId(id)).toHaveCount(id.endsWith("-add") ? 1 : 0);
  await expect(page.getByTestId("fin-pur-charge-add")).toBeDisabled();
  // Direct writes are refused whatever the page shows.
  const status = async (method: "POST" | "PUT", path: string, data: unknown) => (await call(viewer, method, path, data)).status;
  expect(await status("POST", `/api/financial/projects/${demo.id}/purchases`, body())).toBe(403);
  expect(await status("PUT", `/api/financial/purchases/${first.id}`, { version: first.version, ...asInput(first) })).toBe(403);
  expect(await status("POST", `/api/financial/purchases/${first.id}/stage`, { version: first.version, stage: "paid", reason: "" })).toBe(403);
  expect(await status("POST", `/api/financial/purchases/${first.id}/duplicate`, undefined)).toBe(403);
  expect(await status("POST", `/api/financial/projects/${demo.id}/purchases/stage`, { items: [{ id: first.id, version: first.version }], stage: "paid" })).toBe(403);
  expect(await status("POST", `/api/financial/projects/${demo.id}/purchases/delete`, { items: [{ id: first.id, version: first.version }], reason: "x" })).toBe(403);
  expect(problems).toEqual([]);
  await context.close();
});

test("inline edit: double-click turns a price into an input, Enter and leaving the field save, Escape cancels, and a refusal shows beside the cell", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases inline ${Date.now()}`);
  const hose = await buy(editor, project.id, { item_name: "Hose", actual: "1,000" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id, "Table");
  const row = rowOfId(page, hose.id);
  await row.getByTestId("fin-pur-cell-price").dblclick();
  await expect(row.getByTestId("fin-pur-cell-input")).toBeFocused();
  await row.getByTestId("fin-pur-cell-input").fill("1,200");
  await row.getByTestId("fin-pur-cell-input").press("Enter");
  await expect(row.getByTestId("fin-pur-cell-price")).toHaveAttribute("data-cents", "120000");
  expect((await rowsOf(editor, project.id))[0].actual?.cents).toBe(120000);
  // Escape cancels: the stored price is unchanged.
  await row.getByTestId("fin-pur-cell-price").dblclick();
  await row.getByTestId("fin-pur-cell-input").fill("9,999");
  await row.getByTestId("fin-pur-cell-input").press("Escape");
  await expect(page.getByTestId("fin-pur-cell-input")).toHaveCount(0);
  await expect(row.getByTestId("fin-pur-cell-price")).toHaveAttribute("data-cents", "120000");
  expect((await rowsOf(editor, project.id))[0].actual?.cents).toBe(120000);
  // Leaving the field saves, here the item name.
  await row.getByTestId("fin-pur-cell-item").dblclick();
  await row.getByTestId("fin-pur-cell-input").fill("Hose reel");
  await page.getByTestId("fin-pur-search").click();
  await expect(row.getByTestId("fin-pur-cell-item")).toHaveText("Hose reel");
  expect((await rowsOf(editor, project.id))[0].item_name).toBe("Hose reel");
  // A refusal keeps the cell open with the server's words beside it.
  await row.getByTestId("fin-pur-cell-price").dblclick();
  await row.getByTestId("fin-pur-cell-input").fill("0");
  await row.getByTestId("fin-pur-cell-input").press("Enter");
  await expect(row.getByTestId("fin-pur-cell-error")).toHaveText("The actual price must be more than zero.");
  await row.getByTestId("fin-pur-cell-input").press("Escape");
  expect((await rowsOf(editor, project.id))[0].actual?.cents).toBe(120000);
  expect(problems).toEqual([]);
  await context.close();
});

test("Duplicate makes a Quote copy with no payments, its charges unpaid and its batches not received", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Purchases copy ${Date.now()}`);
  const src = await buy(editor, project.id, {
    item_name: "Window",
    actual: "6,000",
    down: "1,000",
    down_date: manilaToday(),
    charges: [{ id: null, date: null, description: "Install", amount: "500", paid: true }],
    batches: [{ id: null, quantity: "4", unit: "pcs", date: null, received: true }],
  });
  expect(src.stage).toBe("delivered");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id);
  await cardOf(page, src.id).getByTestId("fin-pur-open").click();
  await page.getByTestId("fin-pur-duplicate").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await expect.poll(async () => (await rowsOf(editor, project.id)).length).toBe(2);
  const copy = (await rowsOf(editor, project.id)).find((r) => r.id !== src.id)!;
  expect(copy.item_name).toBe("Window (copy)");
  expect(copy.stage).toBe("quote");
  expect([copy.down?.cents ?? 0, copy.full?.cents ?? 0, copy.down_date, copy.full_date, copy.paid]).toEqual([0, 0, null, null, 0]);
  expect(copy.charges.map((c) => c.paid)).toEqual([false]);
  expect(copy.batches.map((b) => b.received)).toEqual([false]);
  await expect(cardOf(page, copy.id)).toHaveAttribute("data-stage", "quote");
  expect(problems).toEqual([]);
  await context.close();
});

test("the Purchases tab opens in both designs, and the board and table fit a 390 px phone with no page-wide sideways scroll", async ({ browser }) => {
  const demo = await demoOf(viewer);
  for (const design of ["Classic", "GoldenGate"] as const) {
    await setLook(design);
    const { context, page } = await newContext(browser, 390, 844);
    const problems = watch(page);
    await openPurchases(page, viewer, demo.id, "Board");
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    await expect(page.getByTestId("fin-pur-summary")).toBeVisible();
    await expect(page.getByTestId("fin-pur-card").first()).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${design} board scrolls sideways`).toBeLessThanOrEqual(1);
    await page.getByTestId("fin-pur-view-Table").click();
    await expect(page.getByTestId("fin-pur-table")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${design} table scrolls sideways`).toBeLessThanOrEqual(1);
    // The table scrolls inside its card instead.
    expect(await page.getByTestId("fin-pur-table").evaluate((t) => (t.parentElement as HTMLElement).scrollWidth > (t.parentElement as HTMLElement).clientWidth)).toBe(true);
    expect(problems).toEqual([]);
    await context.close();
  }
  await setLook("Classic");
});

test("the dashboard's committed and paid figures equal the Purchases summary", async ({ browser }) => {
  await setLook("Classic");
  const demo = await demoOf(viewer);
  const t = await totalsOf(viewer, demo.id);
  const { summary } = await boardOf(viewer, demo.id);
  expect(summary.committed).toBe(t.committed.cents);
  expect(summary.paid).toBe(t.paid.cents);
  const { context, page } = await newContext(browser);
  await openPurchases(page, viewer, demo.id);
  const cents = async (id: string) => Number(await page.getByTestId(`fin-total-${id}`).getAttribute("data-cents"));
  expect(await cents("pur-committed")).toBe(t.committed.cents);
  expect(await cents("pur-down")).toBe(summary.down);
  expect(await cents("pur-full")).toBe(summary.full);
  expect(await cents("pur-charges")).toBe(summary.paid_charges);
  expect(await cents("pur-balance")).toBe(summary.balance);
  await page.getByTestId("tab-Dashboard").click();
  await expect(page.getByTestId("fin-total-committed")).toHaveAttribute("data-cents", String(summary.committed));
  await expect(page.getByTestId("fin-total-paid")).toHaveAttribute("data-cents", String(summary.paid));
  await context.close();
});
