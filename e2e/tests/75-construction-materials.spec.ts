/**
 * Phase 29 / B4: materials, on the guarded sample database.
 * - The catalogue and the stock ledger: stock arrives for inspection, a repeated event is counted once, nothing goes
 *   below zero, corrections need a reason, and only stock keepers move stock.
 * - Two reservations racing for the same 100 bags: one is held, the other is told it is short by 40, and the stock
 *   itself is unchanged.
 * - Procurement: send for approval → approved by someone else (never the asker) → ordered → received, never more
 *   than ordered or than a Financial delivery held.
 * - Financial links stay inside the project's linked Financial project, match units, and no answer carries a price.
 * - The page as a stock keeper who also plans: catalogue, a count, a requirement, held stock, the lookahead.
 * Helpers follow 74-construction-daily.spec.ts.
 */
import { randomUUID } from "crypto";
import { APIRequestContext, Browser, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "materials passphrase 2026";
const BAGS = 10_000; // one unit in ten-thousandths

let office: APIRequestContext;
let admin: User, manager: User, keeper: User, planner: User, approver: User, reader: User;
let area: string, personnel: unknown;
let tower: string, store: string, site: string, cement: string;

const manila = (d = 0) => new Date(Date.now() + 8 * 3_600_000 + d * 86_400_000).toISOString().slice(0, 10);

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
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids, is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

/** A construction project with the planner and the stock keeper on its team as Supervisors. */
async function project(title: string): Promise<string> {
  const made = await office.post("/api/work-items", {
    data: {
      domain: "Construction", area_id: area, stream: "CapitalProject", title, description: "Synthetic", status: "InProgress",
      target_deadline: new Date(Date.now() + 60 * 86_400_000).toISOString(), personnel, phases: [{ id: null, phase_name: "Structure", weight_percentage: 100 }],
    },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const id = (await made.json()).id;
  for (const u of [planner, keeper]) {
    const added = await call(manager, "POST", `/api/construction/projects/${id}/members`, { user_id: u.id, role: "Supervisor" });
    expect(added.status, added.text).toBe(200);
  }
  return id;
}

async function item(code: string, unit: string): Promise<string> {
  const r = await call(keeper, "POST", "/api/construction/materials/items", { code, name: `Item ${code}`, unit, category: "", active: true, version: null });
  expect(r.status, r.text).toBe(200);
  return r.json().id;
}

async function location(name: string, work_item_id: string | null): Promise<string> {
  const r = await call(keeper, "POST", "/api/construction/materials/locations", { name, kind: work_item_id ? "Site" : "Store", work_item_id, active: true, version: null });
  expect(r.status, r.text).toBe(200);
  return r.json().id;
}

const move = (kind: string, item_id: string, location_id: string, units: number, o: Record<string, unknown> = {}) => ({
  client_event_id: randomUUID(), kind, item_id, location_id, to_location_id: null, work_item_id: null, activity_id: null, plan_id: null,
  reservation_id: null, bmp_batch_id: null, qty: units * BAGS, reason: "", ...o,
});

const post = (u: User, body: unknown) => call(u, "POST", "/api/construction/materials/movements", body);

async function stockOf(item_id: string, location_id: string) {
  const rows = (await call(reader, "GET", "/api/construction/materials/stock")).json();
  return rows.find((r: { item_id: string; location_id: string }) => r.item_id === item_id && r.location_id === location_id);
}

const materials = async (u: User, id: string) => (await call(u, "GET", `/api/construction/projects/${id}/materials`)).json();
const lookahead = async (days: number, requirement: string) =>
  (await call(planner, "GET", `/api/construction/materials/lookahead?days=${days}`)).json().find((r: { requirement_id: string }) => r.requirement_id === requirement);

async function openAs(browser: Browser, u: User, path: string): Promise<Page> {
  const page = await browser.newPage();
  const res = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(res.ok(), await res.text()).toBeTruthy();
  await page.goto(path);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  return page;
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json(); // the Financial workspace needs the Workspaces module
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  manager = await account("cp75.manager", "OfficeAdmin");
  keeper = await account("cp75.keeper", "OfficeStaff", [area]);
  planner = await account("cp75.planner", "OfficeStaff", [area]);
  approver = await account("cp75.approver", "OfficeStaff", [area]);
  reader = await account("cp75.reader", "OfficeStaff", [area]);
  const fin = ["AccessFinancial", "ViewFinancial", "EditFinancial"];
  await grant(manager, ["ViewConstructionProgress", "ManageConstructionSchedule", ...fin]);
  await grant(keeper, ["AccessConstruction", "ViewConstructionProgress", "ManageStock", "ManageMaterials", "AccessFinancial", "ViewFinancial"]);
  await grant(planner, ["AccessConstruction", "ViewConstructionProgress", "ManageMaterials", ...fin, "ApproveFinancial"]);
  await grant(approver, ["AccessConstruction", "ViewConstructionProgress", "AccessFinancial", "ViewFinancial", "ApproveFinancial"]);
  await grant(reader, ["AccessConstruction", "ViewConstructionProgress"]);
  [manager, keeper, planner, approver, reader] = await Promise.all([manager, keeper, planner, approver, reader].map((u) => signIn(u.username, OWN)));
  tower = await project("B4 tower");
  store = await location("B4 main store", null);
  site = await location("B4 tower site", tower);
  cement = await item("B4-CEM", "bag");
});

test("the catalogue and the ledger: inspected before use, counted once, never below zero", async () => {
  const again = { code: "b4-cem", name: "Again", unit: "bag", category: "", active: true, version: null };
  expect((await call(keeper, "POST", "/api/construction/materials/items", again)).status, "codes are unique, whatever the case").toBe(409);
  expect((await call(reader, "POST", "/api/construction/materials/items", { ...again, code: "B4-X" })).status).toBe(403);
  const second = { name: "B4 second site", kind: "Site", work_item_id: tower, active: true, version: null };
  expect((await call(keeper, "POST", "/api/construction/materials/locations", second)).status, "one site store per project").toBe(409);

  const receipt = move("Receipt", cement, store, 120);
  expect((await post(keeper, receipt)).json().created).toBe(true);
  expect((await post(keeper, receipt)).json(), "a repeated event is recorded once").toMatchObject({ created: false });
  expect((await post(reader, move("Receipt", cement, store, 1))).status, "moving stock needs its grant").toBe(403);
  expect((await post(keeper, move("Issue", cement, store, 1, { work_item_id: tower }))).status, "nothing is usable before inspection").toBe(409);
  expect((await post(keeper, move("Accept", cement, store, 100))).status).toBe(200);
  expect((await post(keeper, move("Reject", cement, store, 20))).status, "a rejection needs a reason").toBe(400);
  expect((await post(keeper, move("Reject", cement, store, 20, { reason: "Wet bags" }))).status).toBe(200);
  expect((await post(keeper, move("AdjustDown", cement, store, 1))).status, "a count correction needs a reason").toBe(400);
  const over = await post(keeper, move("AdjustDown", cement, store, 101, { reason: "Recount" }));
  expect(over.status).toBe(409);
  expect(over.text).toContain("short by 1 bag");
  expect(await stockOf(cement, store)).toMatchObject({ quarantine: 0, on_hand: 100 * BAGS, rejected: 20 * BAGS, free: 100 * BAGS });
  const ledger = (await call(reader, "GET", `/api/construction/materials/movements?item=${cement}`)).json();
  expect(ledger.map((m: { kind: string }) => m.kind)).toEqual(["Reject", "Accept", "Receipt"]);
});

test("two reservations race for the same 100 bags: one is held, the other is short by 40", async () => {
  const hold = (n: number) => call(keeper, "POST", `/api/construction/projects/${tower}/reservations`, { item_id: cement, location_id: store, requirement_id: null, qty: n * BAGS });
  const [a, b] = await Promise.all([hold(80), hold(60)]);
  expect([a.status, b.status].sort()).toEqual([200, 409]);
  expect((a.status === 409 ? a : b).text).toContain("short by 40 bag");
  const row = await stockOf(cement, store);
  expect(row.on_hand, "the stock itself is unchanged").toBe(100 * BAGS);
  expect(row.reserved + row.free).toBe(100 * BAGS);
  const leave = await post(keeper, move("Transfer", cement, store, row.free / BAGS + 1, { to_location_id: site }));
  expect(leave.status, "held stock stays with its project").toBe(409);

  // Issuing against the reservation uses the held stock; releasing frees the rest.
  const held = (await materials(keeper, tower)).reservations[0];
  expect((await post(keeper, move("Issue", cement, store, 10, { work_item_id: tower, reservation_id: held.id }))).status).toBe(200);
  const after = (await materials(keeper, tower)).reservations[0];
  expect(after.issued).toBe(10 * BAGS);
  expect((await call(reader, "POST", `/api/construction/reservations/${held.id}/release`, { version: after.version, reason: "" })).status).toBe(403);
  expect((await call(keeper, "POST", `/api/construction/reservations/${held.id}/release`, { version: after.version, reason: "Plan changed" })).status).toBe(200);
  expect((await stockOf(cement, store)).free).toBe(90 * BAGS);
});

test("procurement: asked for, approved by someone else, ordered and received within limits", async () => {
  const need = { activity_id: null, item_id: cement, qty: 50 * BAGS, required_on: manila(20), bmp_boq_item_id: null, notes: "", version: null };
  expect((await call(reader, "POST", `/api/construction/projects/${tower}/requirements`, need)).status).toBe(403);
  const req = await call(planner, "POST", `/api/construction/projects/${tower}/requirements`, need);
  expect(req.status, req.text).toBe(200);
  const requirement = req.json().requirements[0];
  const planned = await call(planner, "POST", `/api/construction/requirements/${requirement.id}/plans`, { qty: 50 * BAGS, lead_time_days: 10, inspection_days: 2, buffer_days: 1, version: null });
  expect(planned.status, planned.text).toBe(200);
  let plan = planned.json().requirements[0].plans[0];
  expect(plan).toMatchObject({ state: "Planned", order_by: manila(7), conditional: true });

  expect(await lookahead(30, requirement.id)).toMatchObject({ readiness: "AtRisk", order_by: manila(7), conditional: true, shortfall: 50 * BAGS });
  expect((await call(planner, "GET", "/api/construction/materials/lookahead?days=5")).status, "only 3, 7, 14 or 30 days").toBe(400);

  const step = async (u: User, what: string, body: Record<string, unknown> = {}) => {
    const r = await call(u, "POST", `/api/construction/plans/${plan.id}/${what}`, { version: plan.version, reason: "", ...body });
    if (r.status === 200) plan = r.json().requirements[0].plans[0];
    return r;
  };
  expect((await step(approver, "approve")).status, "nothing is approved before it is asked for").toBe(409);
  expect((await step(planner, "request")).status).toBe(200);
  expect((await step(planner, "approve")).status, "the asker never approves").toBe(403);
  expect((await step(keeper, "approve")).status, "approving needs the Financial approval grant").toBe(403);
  expect((await step(approver, "approve")).status).toBe(200);
  expect(plan.approved_by_name).toBe("Test cp75.approver");
  expect((await step(planner, "order", { expected_on: manila(15), bmp_purchase_id: null })).status).toBe(200);
  expect(plan.state).toBe("Ordered");
  expect(await lookahead(30, requirement.id)).toMatchObject({ readiness: "Incoming", incoming: 50 * BAGS, shortfall: 0 });
  expect((await stockOf(cement, site)).incoming, "the Stock tab shows what is on its way to the site").toBe(50 * BAGS);

  expect((await post(keeper, move("Receipt", cement, site, 30, { plan_id: plan.id }))).status).toBe(200);
  expect((await post(keeper, move("Receipt", cement, site, 30, { plan_id: plan.id }))).status, "never more than ordered").toBe(409);
  expect((await stockOf(cement, site)).incoming).toBe(20 * BAGS);
  expect((await post(keeper, move("Receipt", cement, site, 20, { plan_id: plan.id }))).status).toBe(200);
  expect((await stockOf(cement, site)).incoming).toBe(0);
  expect((await materials(planner, tower)).requirements[0].plans[0].delivered).toBe(50 * BAGS);
  expect((await step(planner, "cancel", { reason: " " })).status, "cancelling needs a reason").toBe(400);
});

test("Financial links stay in the linked project, match units and carry no price", async () => {
  expect((await call(planner, "GET", `/api/construction/projects/${tower}/materials/financial/boq`)).status, "the project isn't linked yet").toBe(400);
  const fp = (await call(manager, "POST", "/api/financial/projects", { name: "B4 tower costs", client: "Client", scope: "", start_date: null })).json();
  const boq = await call(manager, "POST", `/api/financial/projects/${fp.id}/boq`, { item_name: "Portland cement", category: null, quantity: "200", unit: "bag", unit_price: "250" });
  expect(boq.status, boq.text).toBe(200);
  const bought = await call(manager, "POST", `/api/financial/projects/${fp.id}/purchases`, {
    item_name: "Cement delivery", supplier: "Supplier", actual: "10,000", discount: "", stage: "deposit", delivery_date: manila(), down: "", down_date: null, full: "", full_date: null,
    full_includes_charges: false, boq_items: [], charges: [], batches: [{ id: null, quantity: "40", unit: "bag", date: null, received: true }], duplicate_ok: true,
  });
  expect(bought.status, bought.text).toBe(200);
  const linked = await call(manager, "PUT", `/api/work-items/${tower}/financial-link`, { project_id: fp.id });
  expect(linked.status, linked.text).toBe(204);
  const noFinance = await account("cp75.nofinance", "OfficeStaff", [area]);
  await grant(noFinance, ["AccessConstruction", "ViewConstructionProgress"]);
  const outsider = await signIn("cp75.nofinance", OWN);
  await call(manager, "POST", `/api/construction/projects/${tower}/members`, { user_id: outsider.id, role: "Viewer" });
  expect((await call(outsider, "GET", `/api/construction/projects/${tower}/materials/financial/boq`)).status, "Financial lists need Financial access").toBe(403);

  for (const kind of ["boq", "purchases", "deliveries"]) {
    const r = await call(planner, "GET", `/api/construction/projects/${tower}/materials/financial/${kind}`);
    expect(r.status, r.text).toBe(200);
    expect(r.text, `${kind} carry no price`).not.toMatch(/cents|price|amount|actual/i);
  }
  const boqItem = (await call(planner, "GET", `/api/construction/projects/${tower}/materials/financial/boq`)).json()[0];
  const steel = await item("B4-STEEL", "kg");
  const need = (item_id: string) => ({ activity_id: null, item_id, qty: 10 * BAGS, required_on: manila(30), bmp_boq_item_id: boqItem.id, notes: "", version: null });
  expect((await call(planner, "POST", `/api/construction/projects/${tower}/requirements`, need(steel))).status, "units must match").toBe(400);
  const linkedNeed = await call(planner, "POST", `/api/construction/projects/${tower}/requirements`, need(cement));
  expect(linkedNeed.status, linkedNeed.text).toBe(200);
  expect(linkedNeed.text).not.toMatch(/cents|price|amount/i);
  const requirement = linkedNeed.json().requirements.find((r: { bmp_boq_item_id: string | null }) => r.bmp_boq_item_id === boqItem.id);
  expect(requirement.boq_name).toBe("Portland cement");

  // An order linked to the purchase; its delivery is received at most once in full.
  const ofThis = (r: { json: () => { requirements: { id: string; plans: unknown[] }[] } }) => r.json().requirements.find((x) => x.id === requirement.id)!.plans[0] as { id: string; version: number; purchase_label: string };
  let plan = ofThis(await call(planner, "POST", `/api/construction/requirements/${requirement.id}/plans`, { qty: 60 * BAGS, lead_time_days: 5, inspection_days: 0, buffer_days: 0, version: null }));
  const step = async (u: User, what: string, body: Record<string, unknown> = {}) => {
    const r = await call(u, "POST", `/api/construction/plans/${plan.id}/${what}`, { version: plan.version, reason: "", ...body });
    expect(r.status, r.text).toBe(200);
    plan = ofThis(r);
  };
  await step(planner, "request");
  await step(approver, "approve");
  await step(planner, "order", { expected_on: manila(20), bmp_purchase_id: bought.json().id });
  expect(plan.purchase_label).toContain("Cement delivery");
  const delivery = (await call(planner, "GET", `/api/construction/projects/${tower}/materials/financial/deliveries`)).json()[0];
  expect((await post(keeper, move("Receipt", cement, site, 41, { plan_id: plan.id, bmp_batch_id: delivery.id }))).status, "no more than the delivery held").toBe(409);
  expect((await post(keeper, move("Receipt", cement, site, 40, { plan_id: plan.id, bmp_batch_id: delivery.id }))).status).toBe(200);
  expect((await post(keeper, move("Receipt", cement, site, 1, { plan_id: plan.id, bmp_batch_id: delivery.id }))).status, "a delivery is received once").toBe(409);
});

test("the page: catalogue, a count, a requirement, held stock and the lookahead", async ({ browser }) => {
  const page = await openAs(browser, keeper, "/");
  await page.getByRole("link", { name: "Materials", exact: true }).first().click();
  await expect(page).toHaveURL(/\/construction\/materials$/);

  await page.getByTestId("tab-Catalogue").click();
  await page.getByTestId("item-code").fill("ui-sand");
  await page.getByTestId("item-name").fill("Washed sand");
  await page.getByTestId("item-unit").fill("m³");
  await page.getByTestId("save-item").click();
  await expect(page.getByTestId("item-row").filter({ hasText: "UI-SAND" })).toBeVisible();

  await page.getByTestId("tab-Stock").click();
  await page.getByTestId("move-kind").selectOption("AdjustUp");
  await page.getByTestId("move-item").selectOption({ label: "UI-SAND Washed sand (m³)" });
  await page.getByTestId("move-location").selectOption({ label: "B4 tower site" });
  await page.getByTestId("move-qty").fill("6*2");
  await page.getByTestId("move-reason").fill("Opening count");
  await page.getByTestId("record-movement").click();
  await expect(page.getByTestId("stock-row").filter({ hasText: "UI-SAND" }).getByTestId("stock-on-hand")).toHaveText("12");

  await page.getByTestId("tab-Requirements").click();
  await page.getByTestId("materials-project").selectOption({ label: "B4 tower" });
  await page.getByTestId("req-item").selectOption({ label: "UI-SAND Washed sand (m³)" });
  await page.getByTestId("req-qty").fill("5");
  await page.getByTestId("req-date").fill(manila(5));
  await page.getByTestId("add-requirement").click();
  const card = page.getByTestId("requirement").filter({ hasText: "UI-SAND" });
  await expect(card).toBeVisible();
  await card.getByTestId("reserve-location").selectOption({ label: "B4 tower site" });
  await card.getByTestId("reserve-qty").fill("5");
  await card.getByTestId("reserve").click();
  await expect(card.getByTestId("requirement-held")).toHaveText("Held at site: 5");

  await page.getByTestId("tab-Lookahead").click();
  await page.getByTestId("lookahead-days").selectOption("7");
  await expect(page.getByTestId("lookahead-row").filter({ hasText: "UI-SAND" })).toContainText("Ready");
  await page.close();
});

test.afterAll(async () => {
  resetDatabase();
});
