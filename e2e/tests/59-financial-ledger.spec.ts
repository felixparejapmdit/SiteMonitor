/**
 * Phase 16B: the Ledger tab, incomes, receipts and the gallery, closeout and reopen, the audit trail and undo, on the
 * guarded, disposable sample database with synthetic records only. The server decides every figure and refusal; the
 * page shows them. Helpers follow 58-financial-purchases.spec.ts (copied: that file exports none). Fixtures made
 * through the API carry `duplicate_ok`, so a duplicate warning is only met where a test means to.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, pngBuffer, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
type Design = "Classic" | "GoldenGate";
type Project = { id: string; name: string; version: number; source_id: string | null; status: string | null };
type Income = { id: string; version: number; amount: { cents: number } | null; files: { id: string }[] };
type Group = { kind: "income" | "purchase"; id: string; balance: number; amount: number; children: { id: string; kind: string; balance: number; amount: number }[] };
type Ledger = { groups: Group[]; summary: { income: number; disbursed: number; pending: number; cash: number } };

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

async function openLedger(page: Page, u: User, project: string) {
  await openPage(page, u, `/financial/projects/${project}`);
  await page.getByTestId("tab-Ledger").click();
  await expect(page.getByTestId("fin-ledger")).toBeVisible();
}

async function openPurchases(page: Page, u: User, project: string) {
  await openPage(page, u, `/financial/projects/${project}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Board").click();
  await expect(page.getByTestId("fin-pur-board").or(page.getByTestId("fin-pur-empty"))).toBeVisible();
}

const projectsOf = async (u: User) => (await call(u, "GET", "/api/financial/projects?status=all")).json().items as Project[];
const demoOf = async (u: User) => (await projectsOf(u)).find((p) => p.source_id === "proj_demo_1")!;
const ledgerOf = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/ledger`)).json() as Ledger;
const incomesOf = async (u: User, project: string) => (await call(u, "GET", `/api/financial/projects/${project}/incomes`)).json() as Income[];
const totalsOf = async (u: User, id: string) => (await call(u, "GET", `/api/financial/projects/${id}/totals`)).json();

/** Manila's today as YYYY-MM-DD (UTC+8, no daylight saving). */
const manilaToday = () => new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);

async function makeProject(u: User, name: string) {
  const r = await call(u, "POST", "/api/financial/projects", { name, client: "Client", scope: "", start_date: null });
  expect(r.status, r.text).toBe(200);
  return r.json() as Project;
}

async function earn(u: User, project: string, o: Record<string, unknown> = {}) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/incomes`, { date: manilaToday(), amount: "10,000", source: "Client", category: "Down payment", notes: "", duplicate_ok: true, ...o });
  expect(r.status, r.text).toBe(200);
  return r.json() as Income;
}

const purchase = (o: Record<string, unknown> = {}) => ({
  item_name: "Cement", supplier: "Holcim", actual: "10,000", discount: "", stage: "quote", delivery_date: manilaToday(), down: "", down_date: null, full: "", full_date: null,
  full_includes_charges: false, boq_items: [], charges: [], batches: [], duplicate_ok: true, ...o,
});

async function buy(u: User, project: string, o: Record<string, unknown> = {}) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/purchases`, purchase(o));
  expect(r.status, r.text).toBe(200);
  return r.json() as { id: string; version: number; item_name: string };
}

/** A picture of the given size as the data URL the receipt route takes. */
const dataUrl = (w: number, h: number) => `data:image/png;base64,${pngBuffer(w, h).toString("base64")}`;

async function attach(u: User, kind: "purchases" | "incomes", id: string, w = 320, h = 240) {
  const r = await call(u, "POST", `/api/financial/${kind}/${id}/attachments`, { data_url: dataUrl(w, h), duplicate_ok: true });
  expect(r.status, r.text).toBe(200);
  return r.json() as { id: string; file_name: string };
}

const png = (name: string, w: number, h: number) => ({ name, mimeType: "image/png", buffer: pngBuffer(w, h) });
const rowOf = (page: Page, id: string) => page.locator(`[data-testid="fin-led-row"][data-id="${id}"]`);
const cardOf = (page: Page, id: string) => page.locator(`[data-testid="fin-pur-card"][data-id="${id}"]`);
const cents = async (page: Page, id: string) => Number(await page.getByTestId(id).getAttribute("data-cents"));

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  viewer = await account("fin59.viewer", "OfficeAdmin");
  editor = await account("fin59.editor", "OfficeAdmin");
  approver = await account("fin59.approver", "OfficeAdmin");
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

test("an editor adds an income; the Ledger shows it with a summary that matches the dashboard; the remembered source and category prefill the next income", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger income ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openLedger(page, editor, project.id);
  await expect(page.getByTestId("fin-led-empty")).toBeVisible();
  await page.getByTestId("fin-led-empty-add").click();
  await expect(page.getByTestId("fin-inc-date")).toHaveValue(manilaToday());
  await page.getByTestId("fin-inc-amount").fill("25,000");
  await expect(page.getByTestId("fin-inc-live-amount")).toHaveAttribute("data-cents", "2500000");
  await page.getByTestId("fin-inc-source").fill("Client");
  await page.getByTestId("fin-inc-category").fill("Down payment");
  await page.getByTestId("fin-inc-save").click();
  await expect(page.getByTestId("fin-inc-form")).toHaveCount(0);
  const [saved] = await incomesOf(editor, project.id);
  expect(saved.amount?.cents).toBe(2500000);
  const row = rowOf(page, saved.id);
  await expect(row).toHaveAttribute("data-kind", "income");
  await expect(row.getByTestId("fin-led-amount")).toHaveAttribute("data-cents", "2500000");
  await expect(row.getByTestId("fin-led-balance")).toHaveAttribute("data-cents", "2500000");
  const t = await totalsOf(editor, project.id);
  expect(await cents(page, "fin-led-sum-income")).toBe(t.income.cents);
  expect(await cents(page, "fin-led-sum-cash")).toBe(t.cash.cents);
  await expect(page.getByTestId("fin-led-cash-badge")).toHaveAttribute("data-sign", "positive");
  await page.getByTestId("tab-Dashboard").click();
  await expect(page.getByTestId("fin-total-income")).toHaveAttribute("data-cents", "2500000");
  // The next income starts from the last source and category.
  await page.getByTestId("tab-Ledger").click();
  await page.getByTestId("fin-led-add-income").click();
  await expect(page.getByTestId("fin-inc-source")).toHaveValue("Client");
  await expect(page.getByTestId("fin-inc-category")).toHaveValue("Down payment");
  // A refusal shows beside its field.
  await page.getByTestId("fin-inc-amount").fill("0");
  await page.getByTestId("fin-inc-save").click();
  await expect(page.getByTestId("fin-inc-error-amount")).not.toHaveText("");
  expect(await incomesOf(editor, project.id)).toHaveLength(1);
  expect(problems).toEqual([]);
  await context.close();
});

test("a same-day duplicate income asks first; Go back keeps the form, and Save anyway saves it", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger duplicate ${Date.now()}`);
  await earn(editor, project.id, { amount: "25,000", source: "Client" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openLedger(page, editor, project.id);
  await page.getByTestId("fin-led-add-income").click();
  await page.getByTestId("fin-inc-amount").fill("25,000");
  await page.getByTestId("fin-inc-source").fill("client");
  await page.getByTestId("fin-inc-save").click();
  await expect(page.getByTestId("fin-inc-dup")).toBeVisible();
  await expect(page.getByTestId("fin-inc-dup-words")).not.toHaveText("");
  expect(await incomesOf(editor, project.id)).toHaveLength(1);
  await page.getByTestId("fin-inc-dup-back").click();
  await expect(page.getByTestId("fin-inc-dup")).toHaveCount(0);
  await expect(page.getByTestId("fin-inc-form")).toBeVisible();
  await expect(page.getByTestId("fin-inc-amount")).toHaveValue("25,000");
  await page.getByTestId("fin-inc-save").click();
  await page.getByTestId("fin-inc-dup-save").click();
  await expect(page.getByTestId("fin-inc-form")).toHaveCount(0);
  await expect.poll(async () => (await incomesOf(editor, project.id)).length).toBe(2);
  expect(problems).toEqual([]);
  await context.close();
});

test("the ledger order and balances: a same-date income comes first, a purchase expands to its payments (one open at a time), and filters narrow the rows without changing a balance and survive a reload", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger order ${Date.now()}`);
  await earn(editor, project.id, { date: "2026-03-04", amount: "50,000" });
  const rebar = await buy(editor, project.id, {
    item_name: "Rebar", supplier: "Steel Co", actual: "10,000", delivery_date: "2026-03-04",
    down: "2,000", down_date: "2026-03-04", full: "7,000", full_date: "2026-03-06",
    charges: [{ id: null, date: "2026-03-07", description: "Hauling", amount: "500", paid: true }],
  });
  const sand = await buy(editor, project.id, { item_name: "Sand", supplier: "Quarry", actual: "1,000", delivery_date: "2026-03-08", down: "300", down_date: "2026-03-08" });
  const ledger = await ledgerOf(editor, project.id);
  const g = (id: string) => ledger.groups.find((x) => x.id === id)!;
  // Income 50,000, then the down payment of the same day: the income counts first.
  expect(g(rebar.id).children.map((c) => c.kind).sort()).toEqual(["charge", "down", "full"]);
  expect(g(rebar.id).children.find((c) => c.kind === "down")!.balance).toBe(4800000);
  expect(g(rebar.id).balance).toBe(4050000);
  expect(g(sand.id).balance).toBe(4020000);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openLedger(page, editor, project.id);
  await expect(page.getByTestId("fin-led-row")).toHaveCount(3);
  expect(await cents(page, "fin-led-sum-income")).toBe(5000000);
  expect(await cents(page, "fin-led-sum-cash")).toBe(ledger.summary.cash);
  // Newest first: Sand (March 8) leads.
  await expect(page.getByTestId("fin-led-row").first()).toHaveAttribute("data-id", sand.id);
  // One purchase is open at a time.
  await rowOf(page, rebar.id).getByTestId("fin-led-expand").click();
  await expect(page.getByTestId("fin-led-child")).toHaveCount(3);
  await expect(page.locator('[data-testid="fin-led-child"][data-kind="down"] [data-testid="fin-led-child-balance"]')).toHaveAttribute("data-cents", "4800000");
  await rowOf(page, sand.id).getByTestId("fin-led-expand").click();
  await expect(page.getByTestId("fin-led-child")).toHaveCount(1);
  await expect(rowOf(page, rebar.id)).toHaveAttribute("data-open", "false");
  // A filter hides rows but a balance stays the server's.
  await page.getByTestId("fin-led-text").fill("sand");
  await expect(page.getByTestId("fin-led-shown")).toHaveAttribute("data-shown", "1");
  await expect(rowOf(page, sand.id).getByTestId("fin-led-balance")).toHaveAttribute("data-cents", "4020000");
  expect(await cents(page, "fin-led-sum-cash")).toBe(ledger.summary.cash);
  await page.reload();
  await ready(page);
  await expect(page.getByTestId("fin-led-text")).toHaveValue("sand");
  await expect(page.getByTestId("fin-led-shown")).toHaveAttribute("data-shown", "1");
  expect(await page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith("fin-ledger-")).length)).toBe(1);
  // Date and amount filters.
  await page.getByTestId("fin-led-text").fill("");
  await page.getByTestId("fin-led-from").fill("2026-03-08");
  await expect(page.getByTestId("fin-led-shown")).toHaveAttribute("data-shown", "1");
  await page.getByTestId("fin-led-from").fill("");
  await page.getByTestId("fin-led-min").fill("40,000");
  await expect(page.getByTestId("fin-led-shown")).toHaveAttribute("data-shown", "1");
  expect(problems).toEqual([]);
  await context.close();
});

test("receipts: a picture is attached from the picker to a purchase and an income; a thumbnail opens the gallery, not the picker; zoom and rotate reset on the next picture; the download keeps its extension; the same picture on another purchase asks \"Attach anyway\"", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger receipts ${Date.now()}`);
  const first = await buy(editor, project.id, { item_name: "Window" });
  const second = await buy(editor, project.id, { item_name: "Door" });
  const income = await earn(editor, project.id);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  let picker = false;
  page.on("filechooser", () => (picker = true));
  await openPurchases(page, editor, project.id);
  await cardOf(page, first.id).getByTestId("fin-pur-open").click();
  await page.getByTestId("fin-rcp-input").setInputFiles(png("one.png", 800, 600));
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(1);
  await page.getByTestId("fin-rcp-input").setInputFiles(png("two.png", 640, 480));
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(2);
  // A thumbnail opens the gallery and never the picker.
  picker = false;
  await page.getByTestId("fin-rcp-thumb").first().click();
  await expect(page.getByTestId("fin-gal")).toBeVisible();
  expect(picker).toBe(false);
  await expect(page.getByTestId("fin-gal-download")).toHaveAttribute("download", /\.(webp|jpe?g|png)$/);
  await page.getByTestId("fin-gal-zoom-in").click();
  await page.getByTestId("fin-gal-rotate").click();
  await expect(page.getByTestId("fin-gal-image")).toHaveAttribute("data-zoom", "1.25");
  await expect(page.getByTestId("fin-gal-image")).toHaveAttribute("data-rotate", "90");
  await page.getByTestId("fin-gal-next").click();
  await expect(page.getByTestId("fin-gal-image")).toHaveAttribute("data-zoom", "1");
  await expect(page.getByTestId("fin-gal-image")).toHaveAttribute("data-rotate", "0");
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByTestId("fin-gal-count")).toHaveText("1 of 2");
  await page.getByTestId("fin-gal-close").click();
  await expect(page.getByTestId("fin-gal")).toHaveCount(0);
  await page.getByTestId("fin-pur-cancel").click();
  // The same picture on another purchase asks first.
  await cardOf(page, second.id).getByTestId("fin-pur-open").click();
  await page.getByTestId("fin-rcp-input").setInputFiles(png("one-again.png", 800, 600));
  await expect(page.getByTestId("fin-rcp-anyway")).toBeVisible();
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(0);
  await page.getByTestId("fin-rcp-anyway").click();
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(1);
  await page.getByTestId("fin-pur-cancel").click();
  // An income takes a picture the same way, from the Ledger.
  await page.getByTestId("tab-Ledger").click();
  await rowOf(page, income.id).getByTestId("fin-led-edit").click();
  await page.getByTestId("fin-rcp-input").setInputFiles(png("income.png", 500, 400));
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(1);
  await page.getByTestId("fin-inc-cancel").click();
  await expect(rowOf(page, income.id).getByTestId("fin-led-files")).toBeVisible();
  await rowOf(page, income.id).getByTestId("fin-led-files").click();
  await expect(page.getByTestId("fin-gal")).toBeVisible();
  expect((await incomesOf(editor, project.id))[0].files).toHaveLength(1);
  expect(problems).toEqual([]);
  await context.close();
});

test("a picture dropped on the receipt area or pasted while the form is open is attached; a paste with no picture, or with the form closed, attaches nothing", async ({ browser }) => {
  const project = await makeProject(editor, `Ledger drop ${Date.now()}`);
  const row = await buy(editor, project.id, { item_name: "Skylight" });
  const filesOf = async () => (await call(editor, "GET", `/api/financial/projects/${project.id}/purchases`)).json().purchases.find((p: { id: string }) => p.id === row.id).files.length as number;
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPurchases(page, editor, project.id);
  await cardOf(page, row.id).getByTestId("fin-pur-open").click();
  await expect(page.getByTestId("fin-rcp-zone")).toBeVisible();
  // Each picture differs in size, so none is a duplicate of another.
  const drop = (b: string) => page.evaluate((x) => {
    const dt = new DataTransfer();
    dt.items.add(new File([Uint8Array.from(atob(x), (c) => c.charCodeAt(0))], "dropped.png", { type: "image/png" }));
    const zone = document.getElementById("fin-rcp-zone")!;
    zone.dispatchEvent(new DragEvent("dragover", { dataTransfer: dt, bubbles: true, cancelable: true }));
    zone.dispatchEvent(new DragEvent("drop", { dataTransfer: dt, bubbles: true, cancelable: true }));
  }, b);
  const paste = (b: string | null) => page.evaluate((x) => {
    const dt = new DataTransfer();
    if (x) dt.items.add(new File([Uint8Array.from(atob(x), (c) => c.charCodeAt(0))], "pasted.png", { type: "image/png" }));
    else dt.setData("text/plain", "not a picture");
    document.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
  }, b);
  await drop(pngBuffer(400, 300).toString("base64"));
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(1);
  await paste(null);
  await page.waitForTimeout(500);
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(1);
  await paste(pngBuffer(500, 300).toString("base64"));
  await expect(page.getByTestId("fin-rcp-file")).toHaveCount(2);
  expect(await filesOf()).toBe(2);
  // With the form closed, a pasted picture goes nowhere (M-15).
  await page.getByTestId("fin-pur-cancel").click();
  await expect(page.getByTestId("fin-pur-form")).toHaveCount(0);
  await paste(pngBuffer(600, 300).toString("base64"));
  await page.waitForTimeout(800);
  expect(await filesOf()).toBe(2);
  expect(problems).toEqual([]);
  await context.close();
});

test("an approver removes a receipt with a reason; an editor sees no Remove; a purchase with a receipt has no Delete", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger remove ${Date.now()}`);
  const item = await buy(editor, project.id, { item_name: "Pipe" });
  await attach(editor, "purchases", item.id);
  const ed = await newContext(browser);
  await openPurchases(ed.page, editor, project.id);
  await cardOf(ed.page, item.id).getByTestId("fin-pur-open").click();
  await expect(ed.page.getByTestId("fin-rcp-file")).toHaveCount(1);
  await expect(ed.page.getByTestId("fin-rcp-remove")).toHaveCount(0);
  await expect(ed.page.getByTestId("fin-pur-delete")).toHaveCount(0);
  await ed.context.close();

  const ap = await newContext(browser);
  const problems = watch(ap.page);
  await openPurchases(ap.page, approver, project.id);
  await cardOf(ap.page, item.id).getByTestId("fin-pur-open").click();
  await expect(ap.page.getByTestId("fin-pur-delete")).toHaveCount(0);
  await ap.page.getByTestId("fin-rcp-remove").click();
  await expect(ap.page.getByTestId("fin-delete-confirm")).toBeDisabled();
  await ap.page.getByTestId("fin-delete-reason").fill("Wrong receipt");
  await ap.page.getByTestId("fin-delete-confirm").click();
  await expect(ap.page.getByTestId("fin-rcp-file")).toHaveCount(0);
  await expect(ap.page.getByTestId("fin-pur-delete")).toHaveCount(1);
  const row = (await call(approver, "GET", `/api/financial/purchases/${item.id}`)).json();
  expect(row.files).toHaveLength(0);
  expect(problems).toEqual([]);
  await ap.context.close();
});

test("closeout: an approver completes a project with the surplus as the default return; the dashboard shows the closeout card; Reopen asks for a reason; an editor sees neither button", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger closeout ${Date.now()}`);
  await earn(editor, project.id, { amount: "50,000" });
  await buy(editor, project.id, { item_name: "Tiles", actual: "20,000", full: "20,000", full_date: manilaToday() });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, approver, `/financial/projects/${project.id}`);
  await page.getByTestId("tab-Dashboard").click();
  await expect(page.getByTestId("fin-co-card")).toHaveCount(0);
  await page.getByTestId("fin-co-open").click();
  await expect(page.getByTestId("fin-co-surplus")).toHaveAttribute("data-cents", "3000000");
  await page.getByTestId("fin-co-status").selectOption("Completed");
  await expect(page.getByTestId("fin-co-returned")).toHaveValue(/30,000\.00/);
  await expect(page.getByTestId("fin-co-date")).toHaveValue(manilaToday());
  await page.getByTestId("fin-co-reference").fill("REF-59");
  await page.getByTestId("fin-co-auditor").fill("A. Auditor");
  await page.getByTestId("fin-co-notes").fill("Reconciled");
  await page.getByTestId("fin-co-save").click();
  await expect(page.getByTestId("fin-co-form")).toHaveCount(0);
  await expect(page.getByTestId("fin-co-card")).toHaveAttribute("data-status", "completed");
  await expect(page.getByTestId("fin-co-card-returned")).toContainText("30,000.00");
  await expect(page.getByTestId("fin-co-card-reference")).toHaveText("REF-59");
  await expect(page.getByTestId("fin-co-card-auditor")).toHaveText("A. Auditor");
  await expect(page.getByTestId("fin-header-status")).toContainText("Completed");
  // An editor sees the card but no way to reopen, and no closeout button.
  const ed = await newContext(browser);
  await openPage(ed.page, editor, `/financial/projects/${project.id}`);
  await expect(ed.page.getByTestId("fin-co-card")).toBeVisible();
  await expect(ed.page.getByTestId("fin-co-reopen")).toHaveCount(0);
  await expect(ed.page.getByTestId("fin-co-open")).toHaveCount(0);
  await ed.context.close();
  // Reopen asks for a reason, then the project is active again.
  await page.getByTestId("fin-co-reopen").click();
  await expect(page.getByTestId("fin-co-reopen-confirm")).toBeDisabled();
  await page.getByTestId("fin-co-reopen-reason").fill("Late invoice");
  await page.getByTestId("fin-co-reopen-confirm").click();
  await expect(page.getByTestId("fin-co-card")).toHaveCount(0);
  expect((await projectsOf(approver)).find((p) => p.id === project.id)!.status).toBe("active");
  expect(problems).toEqual([]);
  await context.close();
});

test("undo: deleting an income and clicking Undo in the toast brings it back; Ctrl+Z restores a deleted purchase and Ctrl+Y deletes it again", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger undo ${Date.now()}`);
  const income = await earn(editor, project.id, { amount: "12,345" });
  const item = await buy(editor, project.id, { item_name: "Paint", actual: "800" });
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openLedger(page, approver, project.id);
  await rowOf(page, income.id).getByTestId("fin-led-delete").click();
  await page.getByTestId("fin-delete-reason").fill("Entered twice");
  await page.getByTestId("fin-delete-confirm").click();
  await expect(rowOf(page, income.id)).toHaveCount(0);
  await expect(page.getByTestId("toast").filter({ hasText: "Deleted" })).toBeVisible();
  await page.getByTestId("toast-action").click();
  await expect(rowOf(page, income.id)).toHaveCount(1);
  expect((await incomesOf(approver, project.id))[0].amount?.cents).toBe(1234500);
  // The keyboard: focus is not in a field and no dialog is open.
  await rowOf(page, item.id).getByTestId("fin-led-delete").click();
  await page.getByTestId("fin-delete-reason").fill("Not needed");
  await page.getByTestId("fin-delete-confirm").click();
  await expect(rowOf(page, item.id)).toHaveCount(0);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("Control+z");
  await expect(rowOf(page, item.id)).toHaveCount(1);
  await page.keyboard.press("Control+y");
  await expect(rowOf(page, item.id)).toHaveCount(0);
  // Typing in a field is left to the field.
  await page.getByTestId("fin-led-text").click();
  await page.keyboard.press("Control+z");
  await expect(rowOf(page, item.id)).toHaveCount(0);
  expect(problems).toEqual([]);
  await context.close();
});

test("the audit page: a project's rows newest first with an action filter; Restore on a Delete row brings the record back; a viewer sees no Restore", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger audit ${Date.now()}`);
  const income = await earn(editor, project.id, { amount: "9,000" });
  const gone = await call(approver, "POST", `/api/financial/incomes/${income.id}/delete`, { version: income.version, reason: "Wrong project" });
  expect(gone.status, gone.text).toBe(204);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, approver, `/financial/projects/${project.id}`);
  await page.getByTestId("fin-audit-link").click();
  await expect(page.getByTestId("fin-audit-page")).toBeVisible();
  await expect(page.getByTestId("fin-aud-project-filter")).toHaveValue(project.id);
  await expect(page.getByTestId("fin-aud-row").first()).toHaveAttribute("data-action", "DELETE");
  await expect(page.getByTestId("fin-aud-reason").first()).toHaveText("Wrong project");
  await page.getByTestId("fin-aud-action-filter").selectOption("CREATE");
  await expect(page.getByTestId("fin-aud-row").first()).toHaveAttribute("data-action", "CREATE");
  for (const a of await page.getByTestId("fin-aud-row").evaluateAll((els) => els.map((e) => e.getAttribute("data-action")))) expect(a).toBe("CREATE");
  await page.getByTestId("fin-aud-action-filter").selectOption("DELETE");
  await expect(page.getByTestId("fin-aud-restore")).toHaveCount(1);
  await page.getByTestId("fin-aud-restore").click();
  await expect.poll(async () => (await incomesOf(approver, project.id)).length).toBe(1);
  await expect(page.getByTestId("fin-aud-restore")).toHaveCount(0);
  // A viewer reads the page and has no Restore.
  const second = await earn(editor, project.id, { amount: "1,000", date: "2026-02-01" });
  await call(approver, "POST", `/api/financial/incomes/${second.id}/delete`, { version: second.version, reason: "Again" });
  const v = await newContext(browser);
  await openPage(v.page, viewer, `/financial/audit?project=${project.id}`);
  await expect(v.page.getByTestId("fin-aud-row").first()).toBeVisible();
  await expect(v.page.getByTestId("fin-aud-restore")).toHaveCount(0);
  await v.context.close();
  expect(problems).toEqual([]);
  await context.close();
});

test("a viewer sees the Ledger and the income form read-only with no write controls, and a direct income write answers 403", async ({ browser }) => {
  await setLook("Classic");
  const project = await makeProject(editor, `Ledger viewer ${Date.now()}`);
  const income = await earn(editor, project.id);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openLedger(page, viewer, project.id);
  await expect(rowOf(page, income.id)).toBeVisible();
  for (const id of ["fin-led-add-income", "fin-led-delete"]) await expect(page.getByTestId(id)).toHaveCount(0);
  await expect(page.getByTestId("fin-co-open")).toHaveCount(0);
  await rowOf(page, income.id).getByTestId("fin-led-edit").click();
  await expect(page.getByTestId("fin-inc-amount")).toBeDisabled();
  for (const id of ["fin-inc-save", "fin-rcp-input", "fin-rcp-remove"]) await expect(page.getByTestId(id)).toHaveCount(0);
  const status = async (method: "POST" | "PUT", path: string, data: unknown) => (await call(viewer, method, path, data)).status;
  expect(await status("POST", `/api/financial/projects/${project.id}/incomes`, { date: manilaToday(), amount: "1", source: "", category: "", notes: "", duplicate_ok: true })).toBe(403);
  expect(await status("PUT", `/api/financial/incomes/${income.id}`, { version: income.version, date: manilaToday(), amount: "1", source: "", category: "", notes: "" })).toBe(403);
  expect(await status("POST", `/api/financial/incomes/${income.id}/delete`, { version: income.version, reason: "x" })).toBe(403);
  expect(await status("POST", `/api/financial/audit/restore`, { records: [income.id] })).toBe(403);
  expect(problems).toEqual([]);
  await context.close();
});

test("the Ledger tab and the audit page open in both designs, and fit a 390 px phone with no page-wide sideways scroll", async ({ browser }) => {
  const demo = await demoOf(viewer);
  for (const design of ["Classic", "GoldenGate"] as const) {
    await setLook(design);
    const { context, page } = await newContext(browser, 390, 844);
    const problems = watch(page);
    await openLedger(page, viewer, demo.id);
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    await expect(page.getByTestId("fin-led-summary")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${design} ledger scrolls sideways`).toBeLessThanOrEqual(1);
    if (await page.getByTestId("fin-led-table").count()) {
      // The table scrolls inside its card instead.
      expect(await page.getByTestId("fin-led-table").evaluate((t) => (t.parentElement as HTMLElement).scrollWidth > (t.parentElement as HTMLElement).clientWidth)).toBe(true);
    }
    await page.goto(`/financial/audit?project=${demo.id}`);
    await ready(page);
    await expect(page.getByTestId("fin-audit-page")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${design} audit scrolls sideways`).toBeLessThanOrEqual(1);
    expect(problems).toEqual([]);
    await context.close();
  }
  await setLook("Classic");
});
