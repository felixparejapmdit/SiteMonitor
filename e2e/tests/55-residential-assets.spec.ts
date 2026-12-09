/**
 * Phase 12B: Residential equipment, access permissions and replacements (synthetic data only, on the guarded,
 * disposable sample database). The new pages start hidden for every role; the VIP and a Maytungkulin can never
 * hold the permissions. The server decides who may do what; the pages only show its answer.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, openAs, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(240_000);

const FIRST = "first-password-2026";
const OWN = "residential passphrase 2026";
const API = "/api/maintenance/residential";
const NOBODY = `${"0".repeat(8)}-0000-0000-0000-${"0".repeat(12)}`;
const STALE = "Someone else changed this; reload to see their change";
const NO_PERMISSION = "No current access permission for this work";
type Design = "Classic" | "GoldenGate";

let office: APIRequestContext;
let admin: User, vip: User, worker: User;
// A does the work, M and M2 are managers (M also handles alerts), who may verify is told apart.
let a: User, m: User, m2: User;
let zoneId: string, activityId: string, guardId: string;

/** A Manila calendar date relative to today (no hard-coded dates). */
const manilaDate = (days: number) => new Date(Date.now() + (8 + 24 * days) * 3_600_000).toISOString().slice(0, 10);

async function call(u: User, method: "GET" | "POST" | "PUT" | "PATCH", path: string, data?: unknown) {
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

async function ok(p: ReturnType<APIRequestContext["get"]>) {
  const r = await p;
  expect(r.ok(), await r.text()).toBeTruthy();
  return r.json();
}

async function account(username: string, role: string, extra: Record<string, unknown> = {}): Promise<User> {
  await ok(office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, ...extra } }));
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

/** The design belongs to each person: set it for every account that opens a page. */
async function setLook(design: Design) {
  for (const u of [a, m, m2]) {
    if (!u) continue;
    const r = await call(u, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(r.status, r.text).toBe(204);
  }
}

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

async function newContext(browser: import("@playwright/test").Browser) {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  return { context, page: await context.newPage() };
}

/** A native order for the zone, assigned (not started). */
async function assignedOrder() {
  const created = await call(a, "POST", `${API}/work-orders`, { zone_id: zoneId, activity_type_id: activityId, scheduled_date: manilaDate(20), task_labels: ["Check the seal"] });
  expect(created.status, created.text).toBe(200);
  let o = created.json();
  const roster = (await call(a, "GET", `${API}/roster`)).json();
  for (const to of ["Planned", "Assigned"]) {
    if (to === "Assigned") {
      const p = await call(a, "PATCH", `${API}/work-orders/${o.id}`, { version: o.version, assignee_ids: [roster[0].id] });
      expect(p.status, p.text).toBe(200);
      o = p.json();
    }
    const r = await call(a, "POST", `${API}/work-orders/${o.id}/transition`, { to, reason: null, version: o.version });
    expect(r.status, `${to}: ${r.text}`).toBe(200);
    o = r.json();
  }
  return o;
}

async function newEquipment(label: string) {
  const r = await call(a, "POST", `${API}/equipment`, { zone_id: zoneId, label, status: "Working", category: "Synthetic" });
  expect(r.status, r.text).toBe(200);
  return r.json();
}

const start = (id: string, version: number) => call(a, "POST", `${API}/work-orders/${id}/transition`, { to: "InProgress", reason: null, version });

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  vip = await userFor(office, "VipClient");
  const ana = await userFor(office, "SiteMonitor", "Ana");
  const w = await ok(office.post("/api/workers", {
    data: { name: "Residential Worker", a_number: "99552", phone: "", trade: "Mason", department: "Job-site Construction", area: "", work_area_id: ana.assigned_area_ids[0], project_group: "", group_role: "Member", status: "Present", archived: false },
  }));
  worker = await account("residential.worker55", "Maytungkulin", { worker_id: w.id });
  a = await account("res55.work.a", "OfficeAdmin");
  m = await account("res55.manager", "OfficeAdmin");
  m2 = await account("res55.manager2", "OfficeAdmin");
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

const NEW_READS = ["/equipment", "/equipment/categories", `/equipment/${NOBODY}`, "/access-requests", "/replacements", `/replacements/${NOBODY}`];

test("default denial: every new read and write answers 403 and the new links stay hidden", async ({ browser }) => {
  for (const [who, u] of [["office admin", admin], ["account A", a]] as const) {
    for (const path of NEW_READS) expect((await call(u, "GET", `${API}${path}`)).status, `${who} GET ${path}`).toBe(403);
    const writes: [string, string, unknown][] = [
      ["POST", "/equipment", { zone_id: NOBODY, label: "x", status: "x" }],
      ["PATCH", `/equipment/${NOBODY}`, { version: 1 }],
      ["POST", `/equipment/${NOBODY}/events`, { action: "inspected" }],
      ["POST", `/equipment/${NOBODY}/retire`, { version: 1, reason: "x" }],
      ["POST", "/access-requests", { scope: "Zone", zone_id: NOBODY }],
      ["POST", `/access-requests/${NOBODY}/respond`, { decision: "Approved", responded_at: new Date().toISOString(), version: 1 }],
      ["POST", `/access-requests/${NOBODY}/revoke`, { version: 1, reason: "x" }],
      ["POST", "/replacements", { device_id: NOBODY, scope: "Whole", reason: "x" }],
      ["POST", `/replacements/${NOBODY}/decide`, { approve: true, version: 1 }],
      ["POST", `/replacements/${NOBODY}/forward`, { version: 1 }],
      ["POST", `/replacements/${NOBODY}/po`, { po_reference: "x", confirmed_at: new Date().toISOString(), version: 1 }],
      ["POST", `/replacements/${NOBODY}/installed`, { installed_at: new Date().toISOString(), version: 1 }],
      ["POST", `/replacements/${NOBODY}/verify`, { version: 1 }],
      ["POST", `/replacements/${NOBODY}/cancel`, { reason: "x", version: 1 }],
      ["POST", `/replacements/${NOBODY}/followups`, { note: "x" }],
      ["POST", `/followups/${NOBODY}/done`, { version: 1 }],
    ];
    for (const [method, path, data] of writes) expect((await call(u, method as "POST", `${API}${path}`, data)).status, `${who} ${method} ${path}`).toBe(403);
  }
  await grant(admin, ["ViewMaintenance"]);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/maintenance/residential/equipment");
  await ready(page);
  await expect(page.getByTestId("res-nav")).toHaveCount(0);
  for (const key of ["equipment", "access", "replacements"]) await expect(page.getByTestId(`res-nav-${key}`)).toHaveCount(0);
  await expect(page.getByText("You don't have access to Residential Maintenance")).toBeVisible();
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("grants: A works, M and M2 manage; the three new links follow", async ({ browser }) => {
  const base = ["ViewMaintenance", "ViewResidential"];
  await grant(a, [...base, "WorkResidential"]);
  await grant(m, [...base, "WorkResidential", "ManageResidential", "ManageResidentialAlerts"]);
  await grant(m2, [...base, "ManageResidential"]);
  await grant(admin, [...base, "ManageResidential"]);
  [a, m, m2] = [await signIn(a.username, OWN), await signIn(m.username, OWN), await signIn(m2.username, OWN)];
  const o = (await call(admin, "GET", `${API}/overview`)).json();
  zoneId = o.zones.find((z: { name: string }) => z.name === "Zone One").id;
  activityId = (await call(a, "GET", `${API}/activities`)).json()[0].id;
  const guard = (await call(a, "GET", `${API}/roster`)).json().find((p: { kind: string }) => p.kind === "Guard");
  expect(guard, "the sample roster has a guard, and the roster says so").toBeTruthy();
  guardId = guard.id;
  const { context, page } = await newContext(browser);
  await setLook("Classic");
  await openPage(page, a, "/maintenance/residential");
  for (const key of ["equipment", "access", "replacements"]) await expect(page.getByTestId(`res-nav-${key}`)).toBeVisible();
  await context.close();
});

for (const design of ["Classic", "GoldenGate"] as const) {
  test(`equipment: the register, a new record, an event, a stale edit, imported read-only (${design})`, async ({ browser }) => {
    await setLook(design);
    const { context, page } = await newContext(browser);
    const problems = watch(page, [/^409 /]);
    await openPage(page, a, "/maintenance/residential/equipment");
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    // The register lists the sample equipment, and "Showing X of Y" agrees with the API under a category filter.
    const all = (await call(a, "GET", `${API}/equipment?limit=1`)).json();
    expect(all.total, "the sample has equipment").toBeGreaterThan(0);
    await expect(page.getByTestId("res-eq-count")).toHaveAttribute("data-total", String(all.total));
    const cats = (await call(a, "GET", `${API}/equipment/categories`)).json().filter((c: { category: string | null }) => c.category);
    expect(cats.length).toBeGreaterThan(0);
    const cat = cats[0].category as string;
    await page.getByTestId("res-eq-filter-category").selectOption(cat);
    const filtered = (await call(a, "GET", `${API}/equipment?limit=1&equipment_category=${encodeURIComponent(cat)}`)).json();
    await expect(page.getByTestId("res-eq-count")).toHaveAttribute("data-total", String(filtered.total));
    await expect(page.getByTestId("res-eq-count")).toContainText(`of ${filtered.total}`);
    // No room labels on the register.
    await expect(page.getByTestId("res-eq-room")).toHaveCount(0);
    // A creates a native record.
    const label = `Synthetic unit ${design}`;
    await page.getByTestId("res-eq-new").click();
    await expect(page.getByTestId("res-eqf-save"), "a zone, label and status are required").toBeDisabled();
    await page.getByTestId("res-eqf-zone").selectOption({ label: "Zone One" });
    await page.getByTestId("res-eqf-label").fill(label);
    await page.getByTestId("res-eqf-status").fill("Working");
    await page.getByTestId("res-eqf-quantity").fill("6");
    await expect(page.getByTestId("res-eqf-tracked")).toHaveAttribute("data-tracked", "false");
    await page.getByTestId("res-eqf-quantity").fill("1");
    await expect(page.getByTestId("res-eqf-tracked")).toHaveAttribute("data-tracked", "true");
    await page.getByTestId("res-eqf-save").click();
    await expect(page).toHaveURL(/\/maintenance\/residential\/equipment\/[0-9a-f-]{36}$/);
    const id = page.url().split("/").pop()!;
    await ready(page);
    await expect(page.getByTestId("res-eq-title")).toHaveText(label);
    // A records an event, which shows in the history.
    await page.getByTestId("res-eq-event").click();
    await page.getByTestId("res-event-action").selectOption("other");
    await expect(page.getByTestId("res-event-save"), "other needs a description").toBeDisabled();
    await page.getByTestId("res-event-custom").fill("Wiped the casing");
    await page.getByTestId("res-event-note").fill("Synthetic note");
    await page.getByTestId("res-event-save").click();
    await expect(page.getByTestId("res-eq-event-row").first()).toContainText("Wiped the casing");
    // A stale version on Edit answers 409 and the page says so. The page keeps its old copy: no live updates.
    await page.routeWebSocket(/\/ws(\?|$)/, () => {});
    await page.reload();
    await ready(page);
    await expect(page.getByTestId("res-eq-title")).toHaveText(label);
    const current = (await call(a, "GET", `${API}/equipment/${id}`)).json().equipment;
    const bumped = await call(a, "PATCH", `${API}/equipment/${id}`, { version: current.version, brand: "Synthetic brand" });
    expect(bumped.status, bumped.text).toBe(200);
    await page.getByTestId("res-eq-edit").click();
    await page.getByTestId("res-eqf-brand").fill("Another brand");
    await page.getByTestId("res-eqf-save").click();
    await expect(page.getByTestId("res-eq-form-error")).toHaveText(STALE);
    // An imported record has no Edit button.
    const imported = (await call(a, "GET", `${API}/equipment?limit=500`)).json().items.find((e: { origin: string }) => e.origin === "import");
    expect(imported, "the sample has imported equipment").toBeTruthy();
    const edit = await call(a, "PATCH", `${API}/equipment/${imported.id}`, { version: imported.version, brand: "x" });
    expect(edit.status, edit.text).toBe(400);
    await openPage(page, a, `/maintenance/residential/equipment/${imported.id}`);
    await expect(page.getByTestId("res-eq-origin")).toHaveText("Imported");
    await expect(page.getByTestId("res-eq-edit")).toHaveCount(0);
    expect(problems, problems.join("\n")).toEqual([]);
    await context.close();
  });
}

test("equipment: Retire needs ManageResidential and a reason", async ({ browser }) => {
  await setLook("Classic");
  const e = await newEquipment("Synthetic unit to retire");
  expect((await call(a, "POST", `${API}/equipment/${e.id}/retire`, { version: e.version, reason: "Worn out" })).status, "A can't retire").toBe(403);
  expect((await call(m, "POST", `${API}/equipment/${e.id}/retire`, { version: e.version, reason: " " })).status, "a reason is required").toBe(400);
  const { context, page } = await newContext(browser);
  await openPage(page, a, `/maintenance/residential/equipment/${e.id}`);
  await expect(page.getByTestId("res-eq-retire")).toHaveCount(0);
  await openPage(page, m, `/maintenance/residential/equipment/${e.id}`);
  await page.getByTestId("res-eq-retire").click();
  await expect(page.getByTestId("res-retire-save")).toBeDisabled();
  await page.getByTestId("res-retire-reason").fill("Worn out beyond repair");
  await page.getByTestId("res-retire-save").click();
  await expect(page.getByTestId("res-eq-retired-reason")).toContainText("Worn out beyond repair");
  await expect(page.getByTestId("res-eq-retire")).toHaveCount(0);
  await context.close();
});

test("access: work can't start without a permission; asking, the guard's answer and a revocation decide it", async ({ browser }) => {
  await setLook("Classic");
  const { context, page } = await newContext(browser);
  const problems = watch(page, [/^409 /]);
  const first = await assignedOrder();
  await openPage(page, a, `/maintenance/residential/work/${first.id}`);
  await page.getByTestId("res-step-InProgress").click();
  await expect(page.getByTestId("res-order-error")).toContainText(NO_PERMISSION);
  await page.getByTestId("res-order-access-link").click();
  await expect(page).toHaveURL(new RegExp(`/maintenance/residential/access\\?.*order=${first.id}`));
  await ready(page);
  // The form is pre-filled with the order. A asks; the request stays pending.
  await expect(page.getByTestId("res-ask-order")).toHaveValue(first.id);
  await page.getByTestId("res-ask-save").click();
  const row = page.locator(`[data-testid=res-access-row]`).first();
  await expect(row).toHaveAttribute("data-state", "Pending");
  await expect(page.getByTestId("res-access-line")).toHaveText("An approval is permission to enter, not proof that anyone entered.");
  const requestId = (await row.getAttribute("data-id"))!;
  // Pending is not an approval: Start is still refused.
  expect((await start(first.id, (await call(a, "GET", `${API}/work-orders/${first.id}`)).json().version)).status).toBe(409);
  // M records Approved with a guard from the roster.
  await openPage(page, m, "/maintenance/residential/access");
  const mine = page.locator(`[data-testid=res-access-row][data-id="${requestId}"]`);
  await mine.getByTestId("res-access-answer").click();
  await expect(page.getByTestId("res-respond-save"), "the guard who answered is required").toBeDisabled();
  await page.getByTestId("res-respond-guard").selectOption(guardId);
  await page.getByTestId("res-respond-save").click();
  await expect(mine).toHaveAttribute("data-state", "Current");
  const started = await start(first.id, (await call(a, "GET", `${API}/work-orders/${first.id}`)).json().version);
  expect(started.status, started.text).toBe(200);
  // A second order: approved by the API, then M revokes it in the page, and Start is refused again.
  const second = await assignedOrder();
  const ask = await call(a, "POST", `${API}/access-requests`, { scope: "WorkOrder", work_order_id: second.id, guard_id: guardId });
  expect(ask.status, ask.text).toBe(200);
  const ok2 = await call(m, "POST", `${API}/access-requests/${ask.json().id}/respond`, { decision: "Approved", guard_id: guardId, responded_at: new Date().toISOString(), version: ask.json().version });
  expect(ok2.status, ok2.text).toBe(200);
  await page.reload();
  await ready(page);
  const target = page.locator(`[data-testid=res-access-row][data-id="${ask.json().id}"]`);
  await expect(target).toHaveAttribute("data-state", "Current");
  await target.getByTestId("res-access-revoke").click();
  await expect(page.getByTestId("res-revoke-save")).toBeDisabled();
  await page.getByTestId("res-revoke-reason").fill("The guard withdrew it");
  await page.getByTestId("res-revoke-save").click();
  await expect(target).toHaveAttribute("data-state", "Revoked");
  const refused = await start(second.id, (await call(a, "GET", `${API}/work-orders/${second.id}`)).json().version);
  expect(refused.status, refused.text).toBe(409);
  expect(refused.json().message).toBe(NO_PERMISSION);
  // A Denied answer shows as Denied; an answer without a guard is refused.
  const third = await call(a, "POST", `${API}/access-requests`, { scope: "Zone", zone_id: zoneId });
  expect(third.status, third.text).toBe(200);
  const noGuard = await call(m, "POST", `${API}/access-requests/${third.json().id}/respond`, { decision: "Denied", responded_at: new Date().toISOString(), version: third.json().version });
  expect(noGuard.status, noGuard.text).toBe(400);
  const denied = await call(m, "POST", `${API}/access-requests/${third.json().id}/respond`, { decision: "Denied", guard_id: guardId, responded_at: new Date().toISOString(), version: third.json().version });
  expect(denied.status, denied.text).toBe(200);
  await page.reload();
  await ready(page);
  await expect(page.locator(`[data-testid=res-access-row][data-id="${third.json().id}"]`)).toHaveAttribute("data-state", "Denied");
  await page.getByTestId("res-access-filter-state").selectOption("Denied");
  await expect(page.getByTestId("res-access-count")).toHaveAttribute("data-total", String((await call(m, "GET", `${API}/access-requests?state=denied&limit=1`)).json().total));
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("replacements: request, decision, forward, purchase order, installation with a new unit, verification, follow-ups", async ({ browser }) => {
  await setLook("Classic");
  const old = await newEquipment("Synthetic unit to replace");
  const asked = await call(a, "POST", `${API}/replacements`, { device_id: old.id, scope: "Whole", part_name: null, reason: "Worn out" });
  expect(asked.status, asked.text).toBe(200);
  let r = asked.json();
  const id = r.id as string;
  const step = async (u: User, verb: string, body: Record<string, unknown>) => {
    const res = await call(u, "POST", `${API}/replacements/${id}/${verb}`, { ...body, version: r.version });
    if (res.status === 200) r = res.json();
    return res;
  };
  expect((await step(a, "decide", { approve: true })).status, "A can't approve").toBe(403);
  expect((await step(m, "forward", {})).status, "no shortcut from Submitted to Forwarded: a wrong-state move is a 400").toBe(400);
  expect((await step(m, "decide", { approve: true })).status).toBe(200);
  expect((await step(a, "forward", {})).status).toBe(200);
  expect((await step(a, "po", { po_reference: "PO-SYNTH-1", confirmed_at: new Date().toISOString() })).status).toBe(200);
  const installed = await step(a, "installed", { installed_at: new Date().toISOString(), new_equipment: { label: "Synthetic new unit", status: "Working", category: "Synthetic" } });
  expect(installed.status, installed.text).toBe(200);
  // The installer can't verify; the button is hidden and the API refuses. Cancelling after Installed is refused.
  expect((await step(a, "verify", {})).status, "A holds no ManageResidential").toBe(403);
  expect((await step(a, "cancel", { reason: "Too late" })).status, "cancelling after Installed is a wrong-state move").toBe(400);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, a, `/maintenance/residential/replacements/${id}`);
  await expect(page.getByTestId("res-rep-verify")).toHaveCount(0);
  await expect(page.getByTestId("res-rep-cancel")).toHaveCount(0);
  await expect(page.getByTestId("res-rep-stages")).toContainText("PO confirmed");
  // The old record shows "Replaced by" with its history intact, and the new record links back.
  const newId = r.new_equipment_id as string;
  await page.goto(`/maintenance/residential/equipment/${old.id}`);
  await ready(page);
  await expect(page.getByTestId("res-eq-retired-info")).toBeVisible();
  await expect(page.getByTestId("res-eq-event-row").filter({ hasText: "replaced" }).first()).toBeVisible();
  await page.getByTestId("res-eq-replaced-by").click();
  await ready(page);
  await expect(page).toHaveURL(new RegExp(`/equipment/${newId}$`));
  await expect(page.getByTestId("res-eq-title")).toHaveText("Synthetic new unit");
  await page.getByTestId("res-eq-replaces-link").click();
  await ready(page);
  await expect(page).toHaveURL(new RegExp(`/equipment/${old.id}$`));
  // Another manager verifies.
  await openPage(page, m2, `/maintenance/residential/replacements/${id}`);
  await page.getByTestId("res-rep-verify").click();
  await expect(page.getByTestId("res-rep-stage").first()).toHaveAttribute("data-stage", "Verified");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("replacements: the installer who is also a manager can't verify; a follow-up due yesterday reads Overdue and a sweep raises a Replacement alert", async ({ browser }) => {
  await setLook("Classic");
  const device = await newEquipment("Synthetic unit with a follow-up");
  const other = await newEquipment("Synthetic unit installed by a manager");
  // M runs a whole request, installs it, and is refused verification.
  const mReq = (await call(m, "POST", `${API}/replacements`, { device_id: other.id, scope: "Whole", part_name: null, reason: "Synthetic wear" })).json();
  let cur = mReq;
  for (const [verb, body] of [["decide", { approve: true }], ["forward", {}], ["po", { po_reference: "PO-SYNTH-2", confirmed_at: new Date().toISOString() }], ["installed", { installed_at: new Date().toISOString() }]] as [string, Record<string, unknown>][]) {
    const res = await call(m, "POST", `${API}/replacements/${mReq.id}/${verb}`, { ...body, version: cur.version });
    expect(res.status, `${verb}: ${res.text}`).toBe(200);
    cur = res.json();
  }
  expect((await call(m, "POST", `${API}/replacements/${mReq.id}/verify`, { version: cur.version })).status, "the installer can't verify, even as a manager").toBe(400);
  const { context: mc, page: mp } = await newContext(browser);
  await openPage(mp, m, `/maintenance/residential/replacements/${mReq.id}`);
  await expect(mp.getByTestId("res-rep-verify"), "the page hides Verify for the installer").toHaveCount(0);
  await mc.close();
  // An open request with a follow-up due yesterday.
  const req = (await call(a, "POST", `${API}/replacements`, { device_id: device.id, scope: "Part", part_name: "Gasket", reason: "Synthetic leak" })).json();
  const fu = await call(a, "POST", `${API}/replacements/${req.id}/followups`, { responsible_user_id: a.id, due_date: manilaDate(-1), note: "Check the supplier" });
  expect(fu.status, fu.text).toBe(200);
  const { context, page } = await newContext(browser);
  await openPage(page, a, `/maintenance/residential/replacements/${req.id}`);
  await expect(page.getByTestId("res-followup-overdue")).toHaveText("Overdue");
  await page.getByTestId("res-followup-mark").click();
  await expect(page.getByTestId("res-followup-done")).toBeVisible();
  const again = await call(a, "POST", `${API}/replacements/${req.id}/followups`, { responsible_user_id: a.id, due_date: manilaDate(-1), note: "Chase again" });
  expect(again.status, again.text).toBe(200);
  const sweep = await call(m, "POST", `${API}/alerts/sweep`);
  expect(sweep.status, sweep.text).toBe(200);
  const alerts = (await call(m, "GET", `${API}/alerts?lifecycle=open`)).json();
  expect(alerts.some((x: { rule: string }) => x.rule === "Replacement"), "a Replacement alert").toBeTruthy();
  // The Action Center reads the rule as words.
  await openPage(page, m, "/maintenance/residential/alerts");
  await expect(page.getByTestId("res-alert-rule").filter({ hasText: "Replacement request" }).first()).toBeVisible();
  // The list pages and the zone tabs open, and list rows carry no room labels.
  await openPage(page, a, "/maintenance/residential/replacements");
  await expect(page.getByTestId("res-rep-count")).toHaveAttribute("data-total", String((await call(a, "GET", `${API}/replacements?limit=1`)).json().total));
  await openPage(page, a, `/maintenance/residential/zones/${zoneId}`);
  await page.getByTestId("tab-Equipment").click();
  await expect(page.getByTestId("res-eq-register")).toBeVisible();
  await page.getByTestId("tab-Permissions").click();
  await expect(page.getByTestId("res-access-register")).toBeVisible();
  await context.close();
});

test("the owner and a Maytungkulin get 403 even when the permissions are ticked", async () => {
  const everything = ["ViewResidential", "ManageResidential", "WorkResidential", "ManageResidentialAlerts"];
  await grant(vip, everything);
  const owner = await signIn(vip.username, "SiteMonitor-demo");
  await grant(worker, everything);
  const w = await signIn("residential.worker55", OWN);
  for (const u of [owner, w]) {
    for (const path of NEW_READS) expect((await call(u, "GET", `${API}${path}`)).status, `GET ${path}`).toBe(403);
    expect((await call(u, "POST", `${API}/equipment`, { zone_id: zoneId, label: "x", status: "x" })).status).toBe(403);
    expect((await call(u, "POST", `${API}/access-requests`, { scope: "Zone", zone_id: zoneId })).status).toBe(403);
    expect((await call(u, "POST", `${API}/replacements`, { device_id: NOBODY, scope: "Whole", reason: "x" })).status).toBe(403);
  }
});
