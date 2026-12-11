/**
 * Phase 16C: Encode receipts, the costing view, printing and the CSV export, on the guarded, disposable sample database
 * with synthetic records and generated PNGs only. The server decides every figure and refusal; the page shows them.
 * Helpers follow 59-financial-ledger.spec.ts (copied: that file exports none).
 */
import { readFileSync } from "node:fs";
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, pngBuffer, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
type Design = "Classic" | "GoldenGate";
type Project = { id: string; name: string; version: number; source_id: string | null; status: string | null };
type Purchase = { id: string; item_name: string; effective: number; paid: number; files: { id: string }[] };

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
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: BASE_URL }).catch(() => undefined);
  return { context, page: await context.newPage() };
}

/** Manila's today as YYYY-MM-DD (UTC+8, no daylight saving). */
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

const purchasesOf = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/purchases`)).json().purchases as Purchase[];
const totalsOf = async (u: User, id: string) => (await call(u, "GET", `/api/financial/projects/${id}/totals`)).json();

/** A picture of the given size as the data URL the receipt route takes. */
const dataUrl = (w: number, h: number) => `data:image/png;base64,${pngBuffer(w, h).toString("base64")}`;
const png = (name: string, w: number, h: number) => ({ name, mimeType: "image/png", buffer: pngBuffer(w, h) });

async function attach(u: User, id: string, w = 320, h = 240) {
  const r = await call(u, "POST", `/api/financial/purchases/${id}/attachments`, { data_url: dataUrl(w, h), duplicate_ok: true });
  expect(r.status, r.text).toBe(200);
}

const cents = async (page: Page, id: string) => Number(await page.getByTestId(id).getAttribute("data-cents"));

/** Fills the encoder's form for the open picture (the payment follows the stage). */
async function fillReceipt(page: Page, f: { item: string; actual: string; supplier?: string; discount?: string }) {
  await page.getByTestId("fin-enc-item").fill(f.item);
  await page.getByTestId("fin-enc-actual").fill(f.actual);
  if (f.discount !== undefined) await page.getByTestId("fin-enc-discount").fill(f.discount);
  if (f.supplier !== undefined) await page.getByTestId("fin-enc-supplier").fill(f.supplier);
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  viewer = await account("fin60.viewer", "OfficeAdmin");
  editor = await account("fin60.editor", "OfficeAdmin");
  approver = await account("fin60.approver", "OfficeAdmin");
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

test("an editor adds three pictures and saves the first as Paid: the payment defaults to the effective price, the purchase has its picture, the queue has two, and locked fields stay while the others empty", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Encode one ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/encode?project=${project.id}`);
  await expect(page.getByTestId("fin-enc-empty")).toBeVisible();
  await page.getByTestId("fin-enc-input").setInputFiles([png("a.png", 800, 600), png("b.png", 640, 480), png("c.png", 500, 700)]);
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(3);
  await page.getByTestId("fin-enc-lock-supplier").check();
  await page.getByTestId("fin-enc-lock-date").check();
  await page.getByTestId("fin-enc-delivery").fill("2026-03-01");
  await fillReceipt(page, { item: "Cement", actual: "1,000", discount: "100", supplier: "Holcim" });
  await expect(page.getByTestId("fin-enc-stage-input")).toHaveValue("paid");
  await expect(page.getByTestId("fin-enc-live-effective")).toHaveAttribute("data-cents", "90000");
  await expect(page.getByTestId("fin-enc-pay")).toHaveValue("₱900.00");
  await expect(page.getByTestId("fin-enc-live-balance")).toHaveAttribute("data-cents", "0");
  await page.getByTestId("fin-enc-save").click();
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(2);
  const [saved] = await purchasesOf(editor, project.id);
  expect(saved.item_name).toBe("Cement");
  expect(saved.effective).toBe(90000);
  expect(saved.paid).toBe(90000);
  expect(saved.files).toHaveLength(1);
  // The locked supplier and date stay; the item, price and discount are empty again.
  await expect(page.getByTestId("fin-enc-supplier")).toHaveValue("Holcim");
  await expect(page.getByTestId("fin-enc-delivery")).toHaveValue("2026-03-01");
  await expect(page.getByTestId("fin-enc-item")).toHaveValue("");
  await expect(page.getByTestId("fin-enc-actual")).toHaveValue("");
  await expect(page.getByTestId("fin-enc-discount")).toHaveValue("");
  // A deposit's down payment is typed, never guessed.
  await page.getByTestId("fin-enc-stage-input").selectOption("deposit");
  await fillReceipt(page, { item: "Rebar", actual: "2,000" });
  await expect(page.getByTestId("fin-enc-pay")).toHaveValue("");
  await expect(page.getByTestId("fin-enc-pay-hint")).toBeVisible();
  expect(problems).toEqual([]);
  await context.close();
});

test("Ctrl+Enter saves and shows the next picture; Alt+R rotates; Alt+S skips; the tape shows the count, total and project line; Copy summary says Copied", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Encode two ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/encode?project=${project.id}`);
  await page.getByTestId("fin-enc-input").setInputFiles([png("a.png", 800, 600), png("b.png", 640, 480), png("c.png", 500, 700)]);
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(3);
  await page.getByTestId("fin-enc-lock-supplier").check();
  // Alt+R turns the open picture a quarter; the turn is baked in when it is saved.
  await expect(page.getByTestId("fin-enc-image")).toHaveAttribute("data-turn", "0");
  await page.keyboard.press("Alt+KeyR");
  await expect(page.getByTestId("fin-enc-image")).toHaveAttribute("data-turn", "1");
  await fillReceipt(page, { item: "Cement", actual: "1,000", supplier: "Holcim" });
  await page.getByTestId("fin-enc-actual").press("Control+Enter");
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(2);
  // Alt+S moves the open picture to the end: the name shown changes, the count doesn't.
  const before = await page.getByTestId("fin-enc-name").textContent();
  await page.keyboard.press("Alt+KeyS");
  await expect(page.getByTestId("fin-enc-name")).not.toHaveText(before ?? "");
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(2);
  await page.keyboard.press("Alt+ArrowRight");
  await page.keyboard.press("Alt+ArrowLeft");
  await fillReceipt(page, { item: "Rebar", actual: "2,000" });
  await page.getByTestId("fin-enc-item").press("Control+Enter");
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(1);
  const saved = await purchasesOf(editor, project.id);
  expect(saved).toHaveLength(2);
  expect(saved.every((p) => p.files.length === 1)).toBe(true);
  await expect(page.getByTestId("fin-enc-tape-count")).toHaveAttribute("data-count", "2");
  await expect(page.getByTestId("fin-enc-tape-total")).toHaveAttribute("data-cents", String(saved.reduce((n, p) => n + p.effective, 0)));
  await expect(page.getByTestId("fin-enc-tape-project")).toHaveCount(1);
  await expect(page.getByTestId("fin-enc-tape-project")).toHaveAttribute("data-count", "2");
  await expect(page.getByTestId("fin-enc-tape-item")).toHaveCount(2);
  // The tape's picture opens the gallery.
  await page.getByTestId("fin-enc-tape-pic").first().click();
  await expect(page.getByTestId("fin-gal")).toBeVisible();
  await page.getByTestId("fin-gal-close").click();
  await page.getByTestId("fin-enc-tape-copy").click();
  await expect(page.getByTestId("toast").filter({ hasText: "Copied" })).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain("2 receipts");
  expect(problems).toEqual([]);
  await context.close();
});

test("a same-day duplicate asks first and Save anyway saves; a picture already on another purchase asks to attach it anyway, and a retry attaches without making a second purchase", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Encode three ${Date.now()}`);
  await buy(editor, project.id, { item_name: "Cement", supplier: "Holcim", actual: "10,000" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/encode?project=${project.id}`);
  await page.getByTestId("fin-enc-input").setInputFiles(png("a.png", 800, 600));
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(1);
  await fillReceipt(page, { item: "Cement", actual: "10,000", supplier: "Holcim" });
  await page.getByTestId("fin-enc-save").click();
  await expect(page.getByTestId("fin-enc-dup")).toBeVisible();
  await expect(page.getByTestId("fin-enc-dup-words")).not.toHaveText("");
  expect(await purchasesOf(editor, project.id)).toHaveLength(1);
  await page.getByTestId("fin-enc-dup-back").click();
  await expect(page.getByTestId("fin-enc-dup")).toHaveCount(0);
  await expect(page.getByTestId("fin-enc-item")).toHaveValue("Cement");
  await page.getByTestId("fin-enc-save").click();
  await page.getByTestId("fin-enc-dup-save").click();
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(0);
  expect(await purchasesOf(editor, project.id)).toHaveLength(2);
  // The same picture again: the purchase is made, the attach is refused, and the picture stays in the queue.
  await page.getByTestId("fin-enc-input").setInputFiles(png("a.png", 800, 600));
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(1);
  await fillReceipt(page, { item: "Gravel", actual: "7,000", supplier: "Quarry" });
  await page.getByTestId("fin-enc-save").click();
  await expect(page.getByTestId("fin-enc-attach-error")).not.toHaveText("");
  await expect(page.getByTestId("fin-enc-thumb")).toHaveAttribute("data-state", "failed");
  expect(await purchasesOf(editor, project.id)).toHaveLength(3);
  // Save & Next again only attaches: no second purchase.
  await page.getByTestId("fin-enc-save").click();
  await expect(page.getByTestId("fin-enc-attach-anyway")).toBeVisible();
  expect(await purchasesOf(editor, project.id)).toHaveLength(3);
  await page.getByTestId("fin-enc-attach-anyway").click();
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(0);
  const gravel = (await purchasesOf(editor, project.id)).find((p) => p.item_name === "Gravel")!;
  expect(gravel.files).toHaveLength(1);
  expect(problems).toEqual([]);
  await context.close();
});

test("leaving with pictures in the queue asks first and Stay keeps the page; the tape survives a reload and is gone after sign-out", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Encode four ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/encode?project=${project.id}`);
  await page.getByTestId("fin-enc-input").setInputFiles([png("a.png", 800, 600), png("b.png", 640, 480)]);
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(2);
  await fillReceipt(page, { item: "Cement", actual: "1,000", supplier: "Holcim" });
  await page.getByTestId("fin-enc-save").click();
  await expect(page.getByTestId("fin-enc-tape-count")).toHaveAttribute("data-count", "1");
  // A link out of the page asks first; Stay keeps the page and the picture.
  await page.getByTestId("fin-nav-overview").click();
  await expect(page.getByTestId("fin-enc-leave")).toBeVisible();
  await page.getByTestId("fin-enc-leave-stay").click();
  await expect(page.getByTestId("fin-enc-leave")).toHaveCount(0);
  await expect(page).toHaveURL(/\/financial\/encode/);
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(1);
  // Clear all asks first too; then nothing is left to lose.
  await page.getByTestId("fin-enc-clear").click();
  await expect(page.getByTestId("fin-enc-clear-confirm")).toBeVisible();
  await page.getByTestId("fin-enc-clear-keep").click();
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(1);
  await page.getByTestId("fin-enc-clear").click();
  await page.getByTestId("fin-enc-clear-go").click();
  await expect(page.getByTestId("fin-enc-thumb")).toHaveCount(0);
  // With an empty queue a link just goes.
  await page.getByTestId("fin-nav-overview").click();
  await expect(page).toHaveURL(/\/financial$/);
  // The tape is kept for the browser session...
  await page.goto(`/financial/encode?project=${project.id}`);
  await ready(page);
  await expect(page.getByTestId("fin-enc-tape-count")).toHaveAttribute("data-count", "1");
  await page.reload();
  await ready(page);
  await expect(page.getByTestId("fin-enc-tape-count")).toHaveAttribute("data-count", "1");
  expect(await page.evaluate(() => sessionStorage.getItem("fin-encode-tape"))).toContain("Cement");
  // ...and is gone after sign-out.
  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await expect.poll(async () => page.evaluate(() => sessionStorage.getItem("fin-encode-tape"))).toBeNull();
  await openPage(page, editor, `/financial/encode?project=${project.id}`);
  await expect(page.getByTestId("fin-enc-tape-count")).toHaveAttribute("data-count", "0");
  expect(problems).toEqual([]);
  await context.close();
});

test("a viewer can't open Encode receipts: the denied card, and no link to it", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Encode viewer ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, viewer, "/financial/encode");
  await expect(page.getByTestId("fin-denied")).toBeVisible();
  await expect(page.getByTestId("fin-enc-queue")).toHaveCount(0);
  await openPage(page, viewer, `/financial/projects/${project.id}`);
  await expect(page.getByTestId("fin-nav")).toBeVisible();
  await expect(page.getByTestId("fin-nav-encode")).toHaveCount(0);
  await page.getByTestId("tab-Purchases").click();
  await expect(page.getByTestId("fin-purchases")).toBeVisible();
  await expect(page.getByTestId("fin-pur-encode")).toHaveCount(0);
  // An editor has both links.
  await openPage(page, editor, `/financial/projects/${project.id}`);
  await expect(page.getByTestId("fin-nav-encode")).toBeVisible();
  await page.getByTestId("tab-Purchases").click();
  await expect(page.getByTestId("fin-pur-encode")).toBeVisible();
  expect(problems).toEqual([]);
  await context.close();
});

test("the costing page shows the four cards equal to the dashboard, the three tables with the server's totals, and the receipt thumbnails; Print is there", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Costing ${Date.now()}`);
  expect((await call(editor, "POST", `/api/financial/projects/${project.id}/boq`, { item_name: "Cement bags", category: null, quantity: "10", unit: "bag", unit_price: "500" })).status).toBe(200);
  expect((await call(editor, "POST", `/api/financial/projects/${project.id}/incomes`, { date: manilaToday(), amount: "20,000", source: "Client", category: "Down payment", notes: "", duplicate_ok: true })).status).toBe(200);
  const first = await buy(editor, project.id, { item_name: "Cement", actual: "3,000", stage: "paid", full: "3,000" });
  await buy(editor, project.id, { item_name: "Sand", actual: "1,000" });
  await attach(editor, first.id, 320, 240);
  await attach(editor, first.id, 300, 200);
  const totals = await totalsOf(editor, project.id);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${project.id}`);
  const dashboard = {
    budget: await cents(page, "fin-total-budget"),
    committed: await cents(page, "fin-total-committed"),
    variance: await cents(page, "fin-total-variance"),
    cash: await cents(page, "fin-total-cash"),
  };
  await page.getByTestId("fin-costing-link").click();
  await expect(page.getByTestId("fin-costing")).toBeVisible();
  await expect(page).toHaveURL(/\/costing$/);
  await expect(page.getByTestId("fin-cost-title")).toContainText("Costing");
  await expect(page.getByTestId("fin-cost-client")).toContainText("Client");
  await expect(page.getByTestId("fin-cost-printed")).toContainText("Printed");
  expect(await cents(page, "fin-cost-card-budget")).toBe(dashboard.budget);
  expect(await cents(page, "fin-cost-card-committed")).toBe(dashboard.committed);
  expect(await cents(page, "fin-cost-card-variance")).toBe(dashboard.variance);
  expect(await cents(page, "fin-cost-card-cash")).toBe(dashboard.cash);
  expect(dashboard.variance).toBe(totals.variance.cents);
  expect(dashboard.cash).toBe(totals.cash.cents);
  await expect(page.getByTestId("fin-cost-purchase")).toHaveCount(2);
  await expect(page.getByTestId("fin-cost-boq-row")).toHaveCount(1);
  await expect(page.getByTestId("fin-cost-income")).toHaveCount(1);
  // The total rows are the server's, not sums made on the page.
  await expect(page.getByTestId("fin-cost-purchases-total").locator("td[data-cents]").first()).toHaveAttribute("data-cents", String(totals.committed.cents));
  await expect(page.getByTestId("fin-cost-boq-total").locator("td[data-cents]")).toHaveAttribute("data-cents", String(totals.budget.cents));
  await expect(page.getByTestId("fin-cost-incomes-total").locator("td[data-cents]")).toHaveAttribute("data-cents", String(totals.income.cents));
  await expect(page.getByTestId("fin-cost-thumb")).toHaveCount(2);
  await expect(page.getByTestId("fin-cost-group")).toHaveCount(1);
  await expect(page.getByTestId("fin-cost-print")).toBeVisible();
  await page.getByTestId("fin-cost-thumb").first().click();
  await expect(page.getByTestId("fin-gal")).toBeVisible();
  await page.getByTestId("fin-gal-close").click();
  // On paper: the controls go, the sheet and its header stay.
  await page.emulateMedia({ media: "print" });
  await expect(page.getByTestId("fin-cost-print")).toBeHidden();
  await expect(page.getByTestId("fin-nav")).toBeHidden();
  await expect(page.getByTestId("fin-cost-header")).toBeVisible();
  await expect(page.getByTestId("fin-cost-purchases")).toBeVisible();
  expect(problems).toEqual([]);
  await context.close();
});

test("printing the Purchases tab shows only that tab, titled with the project: the sidebar, tabs, filters and buttons are gone", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Print ${Date.now()}`);
  await buy(editor, project.id, { item_name: "Cement" });
  await buy(editor, project.id, { item_name: "Sand", actual: "2,000" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${project.id}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  await expect(page.getByTestId("fin-pur-table")).toBeVisible();
  await expect(page.getByTestId("fin-print")).toBeVisible();
  await expect(page.getByTestId("fin-print-title")).toBeHidden();
  await page.emulateMedia({ media: "print" });
  await expect(page.getByTestId("fin-print-title")).toBeVisible();
  await expect(page.getByTestId("fin-print-title")).toContainText(`${project.name} — Purchases`);
  await expect(page.getByTestId("sidebar")).toBeHidden();
  await expect(page.getByTestId("tab-Purchases")).toBeHidden();
  await expect(page.getByTestId("fin-nav")).toBeHidden();
  await expect(page.getByTestId("fin-pur-search")).toBeHidden();
  await expect(page.getByTestId("fin-pur-add")).toBeHidden();
  await expect(page.getByTestId("fin-print")).toBeHidden();
  await expect(page.getByTestId("fin-pur-table")).toBeVisible();
  expect(await page.getByTestId("fin-pur-table").evaluate((t) => getComputedStyle(t).fontSize)).toBe("12px");
  expect(await page.locator('[data-testid="fin-pur-table"] thead').evaluate((t) => getComputedStyle(t).display)).toBe("table-header-group");
  // The Dashboard tab prints under its own title.
  await page.emulateMedia({ media: "screen" });
  await page.getByTestId("tab-Dashboard").click();
  await page.emulateMedia({ media: "print" });
  await expect(page.getByTestId("fin-print-title")).toContainText(`${project.name} — Dashboard`);
  expect(problems).toEqual([]);
  await context.close();
});

test("Export CSV of two selected purchases downloads a file whose header and rows match, with a formula-like item guarded", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Export ${Date.now()}`);
  const evil = await buy(editor, project.id, { item_name: "=SUM(A1)", supplier: "Holcim, Inc", actual: "1,500", stage: "paid", full: "1,500" });
  const plain = await buy(editor, project.id, { item_name: "Plain item", supplier: "Quarry", actual: "2,000", delivery_date: "2026-03-05" });
  await buy(editor, project.id, { item_name: "Not selected", actual: "3,000" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, editor, `/financial/projects/${project.id}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Table").click();
  for (const p of [evil, plain]) await page.locator(`[data-testid="fin-pur-row"][data-id="${p.id}"] [data-testid="fin-pur-select"]`).check();
  await expect(page.getByTestId("fin-pur-bulk")).toHaveAttribute("data-count", "2");
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByTestId("fin-pur-bulk-export").click()]);
  expect(download.suggestedFilename()).toBe(`${project.name}-purchases-${manilaToday()}.csv`);
  const bytes = readFileSync(await download.path());
  expect([...bytes.subarray(0, 3)]).toEqual([0xef, 0xbb, 0xbf]);
  const lines = bytes.toString("utf8").replace(/^﻿/, "").split("\r\n");
  expect(lines[0]).toBe("Item,Supplier,Stage,Delivery date,Price,Discount,Effective price,Down payment,Full payment,Paid charges,Paid,Balance,BOQ items,Files");
  expect(lines).toHaveLength(3);
  const rows = lines.slice(1);
  const guarded = rows.find((l) => l.startsWith("'=SUM(A1),"))!;
  expect(guarded, rows.join("\n")).toBeTruthy();
  // A blank discount on a native purchase is stored as zero (shared: "blank is zero"), so it exports as 0.00.
  expect(guarded).toBe(`'=SUM(A1),"Holcim, Inc",Paid,${manilaToday()},1500.00,0.00,1500.00,0.00,1500.00,0.00,1500.00,0.00,,`);
  expect(rows.find((l) => l.startsWith("Plain item,"))).toBe("Plain item,Quarry,Quote,2026-03-05,2000.00,0.00,2000.00,0.00,0.00,0.00,0.00,2000.00,,");
  expect(rows.some((l) => l.includes("Not selected"))).toBe(false);
  expect(problems).toEqual([]);
  await context.close();
});

test("Encode receipts and the costing page open in both designs, and fit a 390 px phone with no page-wide sideways scroll", async ({ browser }) => {
  const project = await makeProject(editor, `Looks ${Date.now()}`);
  const first = await buy(editor, project.id, { item_name: "Cement" });
  await attach(editor, first.id);
  for (const design of ["Classic", "GoldenGate"] as const) {
    await setLook(design);
    const { context, page } = await newContext(browser, 390, 844);
    const problems = watch(page);
    await openPage(page, editor, `/financial/encode?project=${project.id}`);
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    await expect(page.getByTestId("fin-enc-queue")).toBeVisible();
    await expect(page.getByTestId("fin-enc-form")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${design} encode scrolls sideways`).toBeLessThanOrEqual(1);
    await page.goto(`/financial/projects/${project.id}/costing`);
    await ready(page);
    await expect(page.getByTestId("fin-costing")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${design} costing scrolls sideways`).toBeLessThanOrEqual(1);
    expect(problems).toEqual([]);
    await context.close();
  }
  await setLook("Classic");
});
