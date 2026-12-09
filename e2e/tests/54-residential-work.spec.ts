/**
 * Phase 11B: Residential work, plans, monitoring, the Action Center and reports (synthetic data only, on the
 * guarded, disposable sample database). The new permissions start off for every role; the VIP and a
 * Maytungkulin can never hold them. The server decides who may do what; the pages only show its answer.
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
type Design = "Classic" | "GoldenGate";
/** A Manila date some days from today (YYYY-MM-DD), past the 3-day access lookahead so no date-driven alert fires. */
const manilaDate = (days: number) => new Date(Date.now() + (8 + 24 * days) * 3_600_000).toISOString().slice(0, 10);

let office: APIRequestContext;
let admin: User, vip: User, worker: User;
// A does the work, B and C handle alerts and verify, M sets monitoring up.
let a: User, b: User, c: User, m: User;
let zoneId: string, activityId: string;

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

async function setLook(design: Design) {
  const r = await office.put("/api/auth/appearance", { data: { design, color: "Light", window: "FullScreen" } });
  expect(r.status(), await r.text()).toBe(204);
  // Each person has their own look, and the work pages open as A.
  if (a) {
    const own = await call(a, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(own.status, own.text).toBe(204);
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

/** Opens a page signed in as one of this spec's accounts. */
async function openPage(page: Page, u: User, path: string) {
  const r = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await page.goto(path);
  await ready(page);
}

const overview = async (u: User, window = "7d") => (await call(u, "GET", `${API}/overview?window=${window}`)).json();

/** A native order for the zone, assigned and walked to the given lifecycle by A (and B for a verification). */
async function orderAt(target: "Draft" | "Planned" | "Assigned" | "InProgress" | "Submitted") {
  const created = await call(a, "POST", `${API}/work-orders`, { zone_id: zoneId, activity_type_id: activityId, scheduled_date: manilaDate(10), task_labels: ["Check the seal", "Wipe the frame"] });
  expect(created.status, created.text).toBe(200);
  let o = created.json();
  const roster = (await call(a, "GET", `${API}/roster`)).json();
  expect(roster.length, "the sample roster has people").toBeGreaterThan(0);
  const move = async (to: string) => {
    const r = await call(a, "POST", `${API}/work-orders/${o.id}/transition`, { to, reason: null, version: o.version });
    expect(r.status, `${to}: ${r.text}`).toBe(200);
    o = r.json();
  };
  const steps = ["Planned", "Assigned", "InProgress", "Submitted"];
  for (const to of steps.slice(0, steps.indexOf(target) + 1)) {
    if (to === "Assigned") {
      const p = await call(a, "PATCH", `${API}/work-orders/${o.id}`, { version: o.version, assignee_ids: [roster[0].id] });
      expect(p.status, p.text).toBe(200);
      o = p.json();
    }
    await move(to);
    if (to === "InProgress" && target === "Submitted") {
      for (const t of o.tasks) {
        const r = await call(a, "POST", `${API}/work-orders/${o.id}/tasks/${t.id}/done`);
        expect(r.status, r.text).toBe(200);
        o = r.json();
      }
    }
  }
  return o;
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  vip = await userFor(office, "VipClient");
  const ana = await userFor(office, "SiteMonitor", "Ana");
  const w = await ok(office.post("/api/workers", {
    data: { name: "Residential Worker", a_number: "99541", phone: "", trade: "Mason", department: "Job-site Construction", area: "", work_area_id: ana.assigned_area_ids[0], project_group: "", group_role: "Member", status: "Present", archived: false },
  }));
  worker = await account("residential.worker", "Maytungkulin", { worker_id: w.id });
  // Office Admin accounts see every zone; each holds only what the test gives it.
  a = await account("res.work.a", "OfficeAdmin");
  b = await account("res.alerts.b", "OfficeAdmin");
  c = await account("res.alerts.c", "OfficeAdmin");
  m = await account("res.manager", "OfficeAdmin");
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

const READS = [
  "/alerts", `/work-orders`, `/work-orders/${NOBODY}`, "/activities", "/roster", "/plans", "/plans/matches", "/checks/catalog", "/monitoring/definitions",
  "/monitoring/observations", "/findings", "/reports/daily", "/reports/weekly", "/reports/monthly",
];

test("default denial: every new read and write answers 403 and the new links stay hidden", async ({ browser }) => {
  for (const [who, u] of [["office admin", admin], ["account A", a]] as const) {
    for (const path of READS) expect((await call(u, "GET", `${API}${path}`)).status, `${who} GET ${path}`).toBe(403);
    const writes: [string, string, unknown][] = [
      ["POST", "/work-orders", { zone_id: NOBODY }],
      ["PATCH", `/work-orders/${NOBODY}`, { version: 1 }],
      ["POST", `/work-orders/${NOBODY}/transition`, { to: "Planned", version: 1 }],
      ["POST", `/work-orders/${NOBODY}/tasks/${NOBODY}/done`, undefined],
      ["POST", `/plans/${NOBODY}/convert`, undefined],
      ["POST", "/plans/reconcile", undefined],
      ["POST", `/plans/matches/${NOBODY}/decide`, { confirm: true, reason: "x" }],
      ["PUT", "/checks/catalog/leaks", { label: "Leaks", description: "", event_trigger: null, proposed: true, active: true }],
      ["POST", "/monitoring/definitions", { zone_id: NOBODY, check_key: "leaks" }],
      ["PATCH", `/monitoring/definitions/${NOBODY}`, { version: 1 }],
      ["POST", `/monitoring/definitions/${NOBODY}/observations`, { observed_at: new Date().toISOString(), result_kind: "Observation" }],
      ["POST", "/findings", { zone_id: NOBODY, severity: "High", description: "x" }],
      ["POST", `/findings/${NOBODY}/resolve`, { version: 1, note: "x" }],
      ["POST", `/findings/${NOBODY}/verify`, { version: 1, note: "" }],
      ["POST", "/alerts/sweep", undefined],
      ["POST", `/alerts/${NOBODY}/ack`, { version: 1 }],
      ["POST", `/alerts/${NOBODY}/assign`, { version: 1, owner_user_id: NOBODY }],
      ["POST", `/alerts/${NOBODY}/resolve`, { version: 1, note: "x" }],
      ["POST", `/alerts/${NOBODY}/verify`, { version: 1 }],
    ];
    for (const [method, path, data] of writes) expect((await call(u, method as "POST", `${API}${path}`, data)).status, `${who} ${method} ${path}`).toBe(403);
  }
  // With the Maintenance workspace but no Residential grant, the sub-navigation never shows.
  await grant(admin, ["ViewMaintenance"]);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/maintenance/residential/alerts");
  await ready(page);
  await expect(page.getByTestId("res-nav")).toHaveCount(0);
  await expect(page.getByText("You don't have access to Residential Maintenance")).toBeVisible();
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("grants: A does the work, B and C handle alerts, M manages monitoring; the links follow", async ({ browser }) => {
  const base = ["ViewMaintenance", "ViewResidential"];
  await grant(a, [...base, "WorkResidential"]);
  await grant(b, [...base, "WorkResidential", "ManageResidentialAlerts"]);
  await grant(c, [...base, "ManageResidentialAlerts"]);
  await grant(m, [...base, "WorkResidential", "ManageResidential"]);
  await grant(admin, [...base, "ManageResidential"]);
  // Saving access may end the old sessions.
  [a, b, c, m] = [await signIn(a.username, OWN), await signIn(b.username, OWN), await signIn(c.username, OWN), await signIn(m.username, OWN)];
  const o = await overview(admin);
  zoneId = o.zones.find((z: { name: string }) => z.name === "Zone One").id;
  activityId = (await call(a, "GET", `${API}/activities`)).json()[0].id;
  // Phase 12: work starts only under a current access approval. M records the guard's yes for the whole zone.
  // A can't see names, so the roster labels people by kind ("Guard 1"); an approval must name its guard.
  const guard = (await call(a, "GET", `${API}/roster`)).json().find((p: { label: string }) => p.label.startsWith("Guard"));
  expect(guard, "the sample roster has a guard").toBeTruthy();
  const asked = await call(m, "POST", `${API}/access-requests`, { scope: "Zone", zone_id: zoneId, guard_id: guard.id, notes: "Approval for the test zone" });
  expect(asked.status, asked.text).toBe(200);
  const answered = await call(m, "POST", `${API}/access-requests/${asked.json().id}/respond`, { decision: "Approved", responded_at: new Date().toISOString(), version: asked.json().version });
  expect(answered.status, answered.text).toBe(200);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  await openPage(page, a, "/maintenance/residential");
  for (const key of ["overview", "alerts", "work", "plans", "monitoring", "reports", "review"]) await expect(page.getByTestId(`res-nav-${key}`)).toBeVisible();
  // A is not an alert handler: no sweep, no verify.
  await page.getByTestId("res-nav-alerts").click();
  await ready(page);
  await expect(page.getByTestId("res-sweep")).toHaveCount(0);
  await context.close();
});

for (const design of ["Classic", "GoldenGate"] as const) {
  test(`work: A creates, assigns, starts, ticks and submits; A can't verify; B verifies (${design})`, async ({ browser }) => {
    await setLook(design);
    const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    // Assigning with nobody on the order is refused once, on purpose.
    const problems = watch(page, [/^400 POST \/api\/maintenance\/residential\/work-orders\/[0-9a-f-]+\/transition$/]);
    await openPage(page, a, "/maintenance/residential/work");
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    // The imported history is listed, and always reads "Imported, not verified".
    await expect(page.getByTestId("res-work-status").filter({ hasText: "Imported, not verified" }).first()).toBeVisible();
    await page.getByTestId("res-new-order").click();
    await expect(page.getByTestId("res-new-save"), "a zone is required").toBeDisabled();
    await page.getByTestId("res-new-zone").selectOption({ label: "Zone One" });
    await page.getByTestId("res-new-activity").selectOption({ index: 1 });
    await page.getByTestId("res-new-date").fill(manilaDate(12));
    await page.getByTestId("res-new-minutes").fill("45");
    await page.getByTestId("res-new-tasks").fill("Check the seal\nWipe the frame");
    await page.getByTestId("res-new-save").click();
    await expect(page).toHaveURL(/\/maintenance\/residential\/work\/[0-9a-f-]{36}$/);
    const id = page.url().split("/").pop()!;
    const status = page.getByTestId("res-order-status");
    await ready(page);
    await expect(status).toHaveAttribute("data-lifecycle", "Draft");
    await page.getByTestId("res-step-Planned").click();
    await expect(status).toHaveAttribute("data-lifecycle", "Planned");
    // Assigning needs a person from the roster.
    await page.getByTestId("res-step-Assigned").click();
    await expect(page.getByTestId("res-order-error")).toContainText("Assign at least one person");
    await page.getByTestId("res-assignee").first().check();
    await page.getByTestId("res-assignees-save").click();
    await expect(page.getByTestId("res-assignees-save")).toBeDisabled();
    await page.getByTestId("res-step-Assigned").click();
    await expect(status).toHaveAttribute("data-lifecycle", "Assigned");
    // Tasks can only be ticked while the work is in progress.
    await expect(page.getByTestId("res-task").first()).toBeDisabled();
    await page.getByTestId("res-step-InProgress").click();
    await expect(status).toHaveAttribute("data-lifecycle", "InProgress");
    const tasks = page.getByTestId("res-task");
    await expect(tasks).toHaveCount(2);
    for (let i = 0; i < 2; i++) {
      await tasks.nth(i).click();
      await expect(tasks.nth(i)).toBeChecked();
    }
    await page.getByTestId("res-step-Submitted").click();
    await expect(status).toHaveAttribute("data-lifecycle", "Submitted");
    // A submitted it: no Verify button, and the server refuses it too.
    await expect(page.getByTestId("res-step-Verified")).toHaveCount(0);
    const tried = await call(a, "POST", `${API}/work-orders/${id}/transition`, { to: "Verified", reason: null, version: (await call(a, "GET", `${API}/work-orders/${id}`)).json().version });
    expect(tried.status, tried.text).toBe(400);
    // B (who also did not submit it) verifies.
    const other = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
    const pageB = await other.newPage();
    await openPage(pageB, b, `/maintenance/residential/work/${id}`);
    await pageB.getByTestId("res-step-Verified").click();
    await expect(pageB.getByTestId("res-order-status")).toHaveAttribute("data-lifecycle", "Verified");
    expect((await call(a, "GET", `${API}/work-orders/${id}`)).json().verified).toBe(true);
    expect(problems, problems.join("\n")).toEqual([]);
    await other.close();
    await context.close();
  });
}

test("work: a stale version answers 409 and the page says so; a QA rejection needs a reason", async ({ browser }) => {
  await setLook("Classic");
  const draft = await orderAt("Draft");
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page, [/^409 /]);
  // Live updates would reload this page at once; a silent socket keeps it stale, like a tab left open offline.
  await page.routeWebSocket(/\/ws(\?|$)/, () => {});
  await openPage(page, a, `/maintenance/residential/work/${draft.id}`);
  await expect(page.getByTestId("res-order-status")).toHaveAttribute("data-lifecycle", "Draft");
  // Someone else moves it while this page is open.
  expect((await call(a, "POST", `${API}/work-orders/${draft.id}/transition`, { to: "Planned", reason: null, version: draft.version })).status).toBe(200);
  const stale = await call(a, "POST", `${API}/work-orders/${draft.id}/transition`, { to: "Planned", reason: null, version: draft.version });
  expect(stale.status).toBe(409);
  await page.getByTestId("res-step-Planned").click();
  await expect(page.getByTestId("res-order-error")).toHaveText(STALE);
  // QA rejection: Submitted -> InProgress needs a reason, in the UI and on the server.
  const submitted = await orderAt("Submitted");
  const refused = await call(b, "POST", `${API}/work-orders/${submitted.id}/transition`, { to: "InProgress", reason: " ", version: submitted.version });
  expect(refused.status, refused.text).toBe(400);
  await openPage(page, b, `/maintenance/residential/work/${submitted.id}`);
  const back = page.getByTestId("res-step-InProgress");
  await expect(back).toBeDisabled();
  await page.getByTestId("res-step-reason").fill("Redo the second task");
  await expect(back).toBeEnabled();
  await back.click();
  await expect(page.getByTestId("res-order-status")).toHaveAttribute("data-lifecycle", "InProgress");
  // Imported orders are read-only apart from a confirmation by a handler.
  const imported = (await call(admin, "GET", `${API}/work-orders?origin=import&limit=1`)).json().items[0];
  const edit = await call(a, "PATCH", `${API}/work-orders/${imported.id}`, { version: imported.version, estimated_minutes: 5 });
  expect(edit.status, edit.text).toBe(400);
  await openPage(page, a, `/maintenance/residential/work/${imported.id}`);
  await expect(page.getByTestId("res-order-imported")).toContainText("not verified");
  await expect(page.getByTestId("res-step-Verified"), "A holds no handler right").toHaveCount(0);
  await openPage(page, c, `/maintenance/residential/work/${imported.id}`);
  await expect(page.getByTestId("res-step-Verified")).toHaveText("Confirm as verified");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("plans: converting twice gives the same order; reconcile proposes, a decision needs a reason", async ({ browser }) => {
  await setLook("Classic");
  const listed = (await call(a, "GET", `${API}/plans?limit=200`)).json();
  expect(listed.items.length, "the sample has plans").toBeGreaterThan(0);
  // Plans past their date lead the list.
  expect(listed.items.map((p: { past: boolean }) => p.past)).toEqual([...listed.items.map((p: { past: boolean }) => p.past)].sort((x, y) => Number(y) - Number(x)));
  const plan = listed.items.find((p: { order_id: string | null }) => !p.order_id);
  const first = await call(a, "POST", `${API}/plans/${plan.id}/convert`);
  expect(first.status, first.text).toBe(200);
  const second = await call(a, "POST", `${API}/plans/${plan.id}/convert`);
  expect(second.json().id, "a second call returns the same order").toBe(first.json().id);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openPage(page, a, "/maintenance/residential/plans");
  // The converted plan now opens its order; another plan converts from the page and lands on its order.
  await page.locator(`[data-testid=res-plan-row][data-plan='${plan.id}']`).getByTestId("res-plan-open").click();
  await expect(page).toHaveURL(new RegExp(`/maintenance/residential/work/${first.json().id}$`));
  await openPage(page, a, "/maintenance/residential/plans");
  const other = page.locator("[data-testid=res-plan-row][data-converted=false]").first();
  const otherId = (await other.getAttribute("data-plan"))!;
  await other.getByTestId("res-plan-convert").click();
  await expect(page).toHaveURL(/\/maintenance\/residential\/work\/[0-9a-f-]{36}$/);
  const again = await call(a, "POST", `${API}/plans/${otherId}/convert`);
  expect(page.url().endsWith(again.json().id), "the page and the API reach the same order").toBe(true);
  // Reconcile: nothing is linked without a decision.
  const linked = async () => (await call(admin, "GET", `${API}/work-orders?limit=200`)).json().items.filter((o: { from_plan_id: string | null }) => o.from_plan_id).length;
  const before = await linked();
  await openPage(page, a, "/maintenance/residential/plans");
  await page.getByTestId("res-find-matches").click();
  await expect(page.getByTestId("res-reconcile-note")).toContainText("Nothing is linked until someone confirms it");
  expect(await linked()).toBe(before);
  const candidates = (await call(a, "GET", `${API}/plans/matches?status=Candidate`)).json();
  if (candidates.length === 0) {
    test.info().annotations.push({ type: "note", description: "the sample data proposes no candidate; the decision flow is covered by the backend tests" });
    await expect(page.getByText("No candidates waiting")).toBeVisible();
  } else {
    expect((await call(a, "POST", `${API}/plans/matches/${candidates[0].id}/decide`, { confirm: true, reason: " " })).status, "a reason is required").toBe(400);
    await expect(page.getByTestId("res-match").first().getByTestId("res-match-score")).toContainText("Score");
    await page.getByTestId("res-match-confirm").first().click();
    await expect(page.getByTestId("res-decide-save"), "a reason is required").toBeDisabled();
    await page.getByTestId("res-decide-reason").fill("Same work, same rooms");
    await page.getByTestId("res-decide-save").click();
    await expect.poll(async () => (await call(a, "GET", `${API}/plans/matches?status=Candidate`)).json().length).toBe(candidates.length - 1);
    expect((await call(a, "GET", `${API}/plans/matches?status=Confirmed`)).json().length).toBeGreaterThan(0);
  }
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("monitoring: a manager creates a check with a range; an out-of-range reading opens a finding", async ({ browser }) => {
  await setLook("Classic");
  const put = await call(m, "PUT", `${API}/checks/catalog/leaks`, { label: "Leaks", description: "Look for leaks.", event_trigger: null, proposed: true, active: true });
  expect(put.status, put.text).toBe(200);
  expect((await call(a, "PUT", `${API}/checks/catalog/leaks`, { label: "Leaks", description: "", event_trigger: null, proposed: true, active: true })).status, "A is not a manager").toBe(403);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openPage(page, a, "/maintenance/residential/monitoring");
  await expect(page.getByTestId("res-new-check"), "only managers add checks").toHaveCount(0);
  await openPage(page, m, "/maintenance/residential/monitoring");
  await page.getByTestId("res-new-check").click();
  await page.getByTestId("res-chk-zone").selectOption({ label: "Zone One" });
  await page.getByTestId("res-chk-key").selectOption("leaks");
  await page.getByTestId("res-chk-every").fill("7");
  await page.getByTestId("res-chk-min").fill("10");
  await page.getByTestId("res-chk-max").fill("20");
  await page.getByTestId("res-chk-unit").fill("%");
  await page.getByTestId("res-chk-save").click();
  const line = page.locator("[data-testid=res-check][data-key=leaks]").first();
  await expect(line.getByTestId("res-check-range")).toContainText("10 to 20 %");
  await expect(line.getByTestId("res-check-due"), "no first due date was entered").toContainText("Not scheduled");
  const defs = (await call(m, "GET", `${API}/monitoring/definitions?zone=${zoneId}`)).json();
  const def = defs.find((d: { check_key: string }) => d.check_key === "leaks");
  expect(def.range_min).toBe(10);
  // A check with no range: nothing can fail it, and the page says so.
  const bare = await call(m, "POST", `${API}/monitoring/definitions`, { zone_id: zoneId, check_key: "mould", frequency_days: 30 });
  expect(bare.status, bare.text).toBe(200);
  await call(m, "PUT", `${API}/checks/catalog/mould`, { label: "Mould", description: "", event_trigger: null, proposed: true, active: true });
  // An out-of-range reading through the page.
  await page.getByTestId("res-observe").first().click();
  await page.getByTestId("res-obs-kind").selectOption("Numeric");
  await expect(page.getByTestId("res-obs-save"), "a numeric check needs a value").toBeDisabled();
  await page.getByTestId("res-obs-value").fill("25");
  await page.getByTestId("res-obs-save").click();
  await expect.poll(async () => (await call(m, "GET", `${API}/findings?status=Open&zone=${zoneId}`)).json().length).toBeGreaterThan(0);
  // Not accessible without a reason is refused, in the page and by the server.
  const refused = await call(a, "POST", `${API}/monitoring/definitions/${def.id}/observations`, { observed_at: new Date().toISOString(), result_kind: "NotAccessible", reason: " " });
  expect(refused.status, refused.text).toBe(400);
  const noPass = await call(a, "POST", `${API}/monitoring/definitions/${def.id}/observations`, { observed_at: new Date().toISOString(), result_kind: "PassFail" });
  expect(noPass.status, noPass.text).toBe(400);
  await page.reload();
  await ready(page);
  await page.getByTestId("res-observe").first().click();
  await page.getByTestId("res-obs-kind").selectOption("NotAccessible");
  await expect(page.getByTestId("res-obs-save")).toBeDisabled();
  await page.getByTestId("res-obs-reason").fill("The room was locked");
  await expect(page.getByTestId("res-obs-save")).toBeEnabled();
  await page.getByRole("button", { name: "Cancel" }).click();
  // A finding is resolved by one person and verified by another.
  await call(a, "POST", `${API}/findings`, { zone_id: zoneId, severity: "Critical", description: "Synthetic critical finding" });
  const finding = (await call(a, "GET", `${API}/findings?status=Open&zone=${zoneId}`)).json()[0];
  // A move the lifecycle doesn't allow is a conflict with the record's state (409), as elsewhere.
  expect((await call(b, "POST", `${API}/findings/${finding.id}/verify`, { version: finding.version, note: "" })).status, "verify needs a resolved finding").toBe(409);
  const resolved = await call(a, "POST", `${API}/findings/${finding.id}/resolve`, { version: finding.version, note: "Sealed the leak" });
  expect(resolved.status, resolved.text).toBe(200);
  expect((await call(a, "POST", `${API}/findings/${finding.id}/verify`, { version: resolved.json().version, note: "" })).status, "A holds no handler right").toBe(403);
  expect((await call(b, "POST", `${API}/findings/${finding.id}/verify`, { version: resolved.json().version, note: "" })).status).toBe(200);
  // The zone page has a Monitoring tab with the zone's checks, readings and findings.
  await openPage(page, m, `/maintenance/residential/zones/${zoneId}`);
  await page.getByTestId("tab-Monitoring").click();
  await expect(page.getByTestId("res-zone-monitoring")).toBeVisible();
  await expect(page.getByTestId("res-zone-observation").first()).toBeVisible();
  await expect(page.getByTestId("res-zone-finding").first()).toBeVisible();
  await page.getByTestId("tab-Work").click();
  await page.getByTestId("res-new-order").click();
  await expect(page.getByTestId("res-new-zone")).not.toHaveValue("");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("alerts: a sweep raises them, acknowledging keeps one open, resolving needs a note, another handler verifies", async ({ browser }) => {
  await setLook("Classic");
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  // An open Critical finding makes the sweep raise a Critical alert.
  expect((await call(a, "POST", `${API}/findings`, { zone_id: zoneId, severity: "Critical", description: "Synthetic critical finding for the sweep" })).status).toBe(200);
  await openPage(page, b, "/maintenance/residential/alerts");
  await page.getByTestId("res-sweep").click();
  await expect(page.getByTestId("res-sweep-summary")).toContainText("Sweep done");
  const open = (await call(b, "GET", `${API}/alerts?lifecycle=open`)).json();
  expect(open.length, "the sweep raised alerts").toBeGreaterThan(0);
  const severities = ["Critical", "High", "Routine"];
  expect(open.map((x: { severity: string }) => severities.indexOf(x.severity)), "severity first").toEqual([...open.map((x: { severity: string }) => severities.indexOf(x.severity))].sort());
  // Every row says what to do next and when it escalates.
  const row = page.getByTestId("res-alert").first();
  await expect(row.getByTestId("res-alert-next")).not.toBeEmpty();
  await expect(row.getByTestId("res-alert-escalation")).toContainText("Escalation due at");
  // The overview count and the Critical list agree, and the page filters to the same set.
  const critical = open.filter((x: { severity: string }) => x.severity === "Critical").length;
  expect(critical, "the critical finding raised a Critical alert").toBeGreaterThan(0);
  await page.getByTestId("res-alert-filter-severity").selectOption("Critical");
  await expect(page.getByTestId("res-alert")).toHaveCount(critical);
  expect((await overview(b)).kpis.find((k: { key: string }) => k.key === "critical").count).toBe(critical);
  const sweepTwice = await call(b, "POST", `${API}/alerts/sweep`);
  expect(sweepTwice.json().created, "a second sweep adds nothing new").toBe(0);

  // Acknowledge keeps it open.
  await page.getByTestId("res-alert-filter-severity").selectOption("");
  await page.getByTestId("res-alert").first().getByTestId("res-alert-ack").click();
  const acked = (await call(b, "GET", `${API}/alerts?lifecycle=Acknowledged`)).json();
  expect(acked.length).toBe(1);
  expect((await call(b, "GET", `${API}/alerts?lifecycle=open`)).json().map((x: { id: string }) => x.id)).toContain(acked[0].id);
  await expect(page.locator("[data-testid=res-alert][data-lifecycle=Acknowledged]")).toHaveCount(1);
  expect((await overview(b)).kpis.find((k: { key: string }) => k.key === "critical").count, "acknowledging never lowers the count").toBe(critical);

  // Resolving needs a note.
  const target = acked[0];
  expect((await call(b, "POST", `${API}/alerts/${target.id}/resolve`, { version: target.version, note: " " })).status).toBe(400);
  await page.locator(`[data-testid=res-alert][data-lifecycle=Acknowledged]`).getByTestId("res-alert-resolve").click();
  await expect(page.getByTestId("res-alert-save")).toBeDisabled();
  await page.getByTestId("res-alert-note").fill("Replaced the seal");
  await page.getByTestId("res-alert-save").click();
  await expect.poll(async () => (await call(b, "GET", `${API}/alerts?lifecycle=Resolved`)).json().length).toBe(1);
  // The resolver can't verify: no button here, and the server refuses it.
  await page.getByTestId("res-alert-filter-lifecycle").selectOption("Resolved");
  await expect(page.getByTestId("res-alert")).toHaveCount(1);
  await expect(page.getByTestId("res-alert-verify")).toHaveCount(0);
  const resolved = (await call(b, "GET", `${API}/alerts?lifecycle=Resolved`)).json()[0];
  expect((await call(b, "POST", `${API}/alerts/${resolved.id}/verify`, { version: resolved.version, note: "" })).status).toBe(400);
  // Another handler verifies.
  await openPage(page, c, "/maintenance/residential/alerts");
  await page.getByTestId("res-alert-filter-lifecycle").selectOption("Resolved");
  await page.getByTestId("res-alert-verify").click();
  await expect.poll(async () => (await call(c, "GET", `${API}/alerts?lifecycle=Verified`)).json().length).toBe(1);
  // Assigning needs an active account.
  const next = (await call(c, "GET", `${API}/alerts?lifecycle=open`)).json()[0];
  expect((await call(c, "POST", `${API}/alerts/${next.id}/assign`, { version: next.version, owner_user_id: NOBODY })).status).toBe(400);
  await page.getByTestId("res-alert-filter-lifecycle").selectOption("open");
  await page.getByTestId("res-alert").first().getByTestId("res-alert-assign").click();
  await expect(page.getByTestId("res-alert-save")).toBeDisabled();
  await page.getByTestId("res-alert-owner").selectOption({ index: 1 });
  await page.getByTestId("res-alert-save").click();
  await expect.poll(async () => (await call(c, "GET", `${API}/alerts?lifecycle=Assigned`)).json().length).toBe(1);
  // The overview's Critical card opens a list as long as it says, and the panel links to this page.
  await openPage(page, c, "/maintenance/residential");
  const card = page.locator("[data-testid=res-kpi][data-kpi=critical]");
  const count = Number(await card.getAttribute("data-count"));
  expect(count).toBe((await call(c, "GET", `${API}/items?kpi=critical`)).json().total);
  await card.click();
  await expect(page.getByTestId("res-items-total")).toHaveAttribute("data-total", String(count));
  await page.getByTestId("res-back").click();
  await expect(page.getByTestId("res-action-panel")).toBeVisible();
  expect(await page.getByTestId("res-panel-alert").count()).toBeLessThanOrEqual(5);
  await page.getByTestId("res-open-actions").click();
  await expect(page).toHaveURL(/\/maintenance\/residential\/alerts$/);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("reports: the CSV is marked confidential and guarded, and a metric with no data says so", async ({ browser }) => {
  await setLook("Classic");
  const today = new Date().toISOString().slice(0, 10);
  for (const kind of ["daily", "weekly", "monthly"]) {
    const r = await call(b, "GET", `${API}/reports/${kind}?date=${today}&format=csv`);
    expect(r.status, r.text).toBe(200);
    const lines = r.text.split("\r\n");
    expect(lines[0]).toBe("Confidential: internal");
    // No cell can run as a formula: any that starts with = + - or @ carries the guard (counts and dates never do).
    for (const line of lines.slice(1)) {
      for (const cell of line.split(",")) expect(cell, `${kind}: ${line}`).not.toMatch(/^[=+\-@]/);
    }
  }
  expect((await call(b, "GET", `${API}/reports/yearly`)).status).toBe(400);
  expect((await call(b, "GET", `${API}/reports/daily?format=xml`)).status).toBe(400);
  // A month with nothing due: the on-time rate reads "No data", never 0%. (A count is a real zero once its feature has data, as it has by now.)
  const quiet = (await call(b, "GET", `${API}/reports/monthly?date=2020-01-01`)).json();
  const metrics = quiet.sections.flatMap((s: { metrics: { key: string; value: number | null }[] }) => s.metrics);
  expect(metrics.find((x: { key: string }) => x.key === "on_time")?.value, "nothing came due in January 2020").toBeNull();

  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openPage(page, b, "/maintenance/residential/reports");
  await expect(page.getByTestId("res-report-period")).toContainText("Daily report");
  await page.getByTestId("res-report-date").fill("2020-01-01");
  await expect(page.getByTestId("res-report-period")).toContainText("Jan 1, 2020");
  await page.getByTestId("tab-Monthly").click();
  await expect(page.getByTestId("res-report-period")).toContainText("Monthly report");
  await expect(page.locator("[data-testid=res-metric][data-value='No data']").first()).toBeVisible();
  for (const v of await page.locator("[data-testid=res-metric][data-value='No data'] [data-testid=res-metric-value]").allTextContents()) expect(v).toBe("No data");
  for (const tab of ["Weekly", "Monthly", "Daily"]) {
    await page.getByTestId(`tab-${tab}`).click();
    await expect(page.getByTestId("res-report-period")).toContainText(`${tab} report`);
  }
  const download = page.waitForEvent("download");
  await page.getByTestId("res-report-csv").click();
  const file = await download;
  expect(file.suggestedFilename()).toMatch(/^residential-daily-.*\.csv$/);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("work list: filters match the counts and the zone page lists native orders", async ({ browser }) => {
  await setLook("Classic");
  const all = (await call(a, "GET", `${API}/work-orders?limit=200`)).json();
  const native = (await call(a, "GET", `${API}/work-orders?origin=native&limit=200`)).json();
  const imported = (await call(a, "GET", `${API}/work-orders?origin=import&limit=200`)).json();
  expect(native.total + imported.total).toBe(all.total);
  expect(all.items.length).toBe(Math.min(all.total, 200));
  const open = (await call(a, "GET", `${API}/work-orders?lifecycle=open&limit=200`)).json();
  expect(open.items.every((o: { lifecycle: string | null }) => o.lifecycle && !["Verified", "Closed", "Blocked", "Deferred"].includes(o.lifecycle))).toBe(true);
  expect((await call(a, "GET", `${API}/work-orders?lifecycle=Nonsense`)).status).toBe(400);
  expect((await call(a, "GET", `${API}/work-orders/${NOBODY}`)).status).toBe(404);
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const problems = watch(page);
  await openPage(page, a, "/maintenance/residential/work");
  await expect(page.getByTestId("res-work-total")).toHaveAttribute("data-total", String(all.total));
  await page.getByTestId("res-work-filter-origin").selectOption("native");
  await expect(page.getByTestId("res-work-total")).toHaveAttribute("data-total", String(native.total));
  await page.getByTestId("res-work-filter-origin").selectOption("import");
  await expect(page.getByTestId("res-work-total")).toHaveAttribute("data-total", String(imported.total));
  await openPage(page, a, `/maintenance/residential/zones/${zoneId}`);
  await page.getByTestId("tab-Work").click();
  await expect(page.locator("[data-testid=res-order][data-origin=native]").first().getByTestId("res-order-lifecycle")).toBeVisible();
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("the owner and a Maytungkulin get 403 even when the permissions are ticked", async () => {
  const everything = ["ViewResidential", "ManageResidential", "WorkResidential", "ManageResidentialAlerts"];
  await grant(vip, everything);
  const owner = await signIn(vip.username, "SiteMonitor-demo");
  expect((await call(owner, "GET", "/api/auth/me")).json().permissions).not.toContain("WorkResidential");
  await grant(worker, everything);
  const w = await signIn("residential.worker", OWN);
  for (const u of [owner, w]) {
    for (const path of READS) expect((await call(u, "GET", `${API}${path}`)).status, `GET ${path}`).toBe(403);
    expect((await call(u, "POST", `${API}/work-orders`, { zone_id: zoneId })).status).toBe(403);
    expect((await call(u, "POST", `${API}/alerts/sweep`)).status).toBe(403);
    expect((await call(u, "POST", `${API}/plans/reconcile`)).status).toBe(403);
    expect((await call(u, "POST", `${API}/findings`, { zone_id: zoneId, severity: "High", description: "x" })).status).toBe(403);
    expect((await call(u, "PUT", `${API}/checks/catalog/leaks`, { label: "Leaks", description: "", event_trigger: null, proposed: true, active: true })).status).toBe(403);
  }
});
