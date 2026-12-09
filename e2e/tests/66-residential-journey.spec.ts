/**
 * Phase 20 (D-118, RES-179-07): one Residential journey, end to end, on the guarded, disposable sample
 * database with synthetic data only. Overview -> a zone -> a room -> a new work order -> a request for
 * access and the guard's approval -> the technician submits the work -> QA verifies it -> an alert is
 * raised and resolved -> the report. Then the zone page, the work list and the report must show the
 * same work order in the same state. It follows specs 53, 54 and 55 (selectors and roles), through the
 * pages wherever a person would use them, and through the API only to set up what a page can't
 * (accounts, grants, the finding the sweep turns into an alert).
 *
 * Who does what (each account holds only what its step needs):
 *   A  WorkResidential                                  creates and does the work (the technician)
 *   B  WorkResidential + ManageResidentialAlerts        verifies the work (QA) and handles the alert
 *   M  WorkResidential + ManageResidential              records the guard's answer to the access request
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "residential journey passphrase 2026";
const API = "/api/maintenance/residential";
const NO_PERMISSION = "No current access permission for this work";
/** A Manila date some days from today (YYYY-MM-DD), past the 3-day access lookahead so no date-driven alert fires. */
const manilaDate = (days: number) => new Date(Date.now() + (8 + 24 * days) * 3_600_000).toISOString().slice(0, 10);
const WORK_DAY = manilaDate(10);

let office: APIRequestContext;
let admin: User;
let a: User, b: User, m: User;
let zoneId = "", zoneName = "Zone One", roomLabel = "", activityId = "", guardId = "", orderId = "", requestId = "";
// The report's counts before the order exists, to read the order back out of them at the end.
let dueBefore = 0, assignedBefore = 0, submittedBefore = 0;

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

/** Opens a page signed in as one of this spec's accounts. */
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

const order = async (u: User) => (await call(u, "GET", `${API}/work-orders/${orderId}`)).json();
const report = async (u: User, kind: "daily" | "weekly", date: string) => (await call(u, "GET", `${API}/reports/${kind}?date=${date}`)).json();
const metric = (rep: { sections: { metrics: { key: string; value: number | null }[] }[] }, key: string) =>
  rep.sections.flatMap((s) => s.metrics).find((x) => x.key === key)?.value ?? 0;
/** The row of this journey's work order, in a list that links to it. */
const rowOf = (page: Page, testId: string) => page.locator(`[data-testid=${testId}]:has(a[href$="/work/${orderId}"])`);

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  [a, b, m] = [await account("res66.tech.a"), await account("res66.qa.b"), await account("res66.manager.m")];
  const base = ["ViewMaintenance", "ViewResidential"];
  await grant(a, [...base, "WorkResidential"]);
  await grant(b, [...base, "WorkResidential", "ManageResidentialAlerts"]);
  await grant(m, [...base, "WorkResidential", "ManageResidential"]);
  await grant(admin, [...base, "ManageResidential"]);
  // Saving access may end the old sessions.
  [a, b, m] = [await signIn(a.username, OWN), await signIn(b.username, OWN), await signIn(m.username, OWN)];
  admin = await signIn(admin.username);
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  activityId = (await call(a, "GET", `${API}/activities`)).json()[0].id;
  const guard = (await call(a, "GET", `${API}/roster`)).json().find((p: { kind: string }) => p.kind === "Guard");
  expect(guard, "the sample roster has a guard, and the roster says so").toBeTruthy();
  guardId = guard.id;
});

test.afterAll(async () => {
  await office?.dispose();
});

test("1. the overview lists the zones and opens one", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, a, "/maintenance/residential");
  const row = page.locator(`[data-testid=res-zone-row][data-zone="${zoneName}"]`);
  await expect(row).toBeVisible();
  await row.getByTestId("res-zone-open").click();
  await expect(page).toHaveURL(/\/maintenance\/residential\/zones\/[0-9a-f-]{36}$/);
  zoneId = page.url().split("/").pop()!;
  const overview = (await call(a, "GET", `${API}/overview`)).json();
  expect(overview.zones.find((z: { name: string }) => z.name === zoneName).id, "the page opened the zone the API lists").toBe(zoneId);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("2. the zone page shows the zone, and 3. its Rooms tab lists a room", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, a, `/maintenance/residential/zones/${zoneId}`);
  await expect(page.getByTestId("res-zone-name")).toHaveText(zoneName);
  await expect(page.getByTestId("res-zone-counts")).toBeVisible();
  await page.getByTestId("tab-Rooms").click();
  const detail = (await call(a, "GET", `${API}/zones/${zoneId}`)).json();
  expect(detail.rooms.length, "the sample zone has rooms").toBeGreaterThan(0);
  await expect(page.getByTestId("res-room")).toHaveCount(detail.rooms.length);
  roomLabel = (await page.getByTestId("res-room").first().innerText()).trim();
  expect(roomLabel).not.toBe("");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("4. A creates a work order for the room from the zone's Work tab, plans and assigns it", async ({ browser }) => {
  // The report's counts before this order exists.
  dueBefore = metric(await report(a, "daily", WORK_DAY), "due_orders");
  assignedBefore = metric(await report(a, "daily", WORK_DAY), "assigned_orders");
  submittedBefore = metric(await report(a, "weekly", WORK_DAY), "submitted_orders");
  const { context, page } = await newPage(browser);
  const problems = watch(page, [/^400 POST \/api\/maintenance\/residential\/work-orders\/[0-9a-f-]+\/transition$/]);
  await openPage(page, a, `/maintenance/residential/zones/${zoneId}`);
  await page.getByTestId("tab-Work").click();
  await page.getByTestId("res-new-order").click();
  await page.getByTestId("res-new-zone").selectOption({ label: zoneName });
  await page.getByTestId("res-new-activity").selectOption({ index: 1 });
  await expect(page.getByTestId("res-new-rooms")).toBeVisible();
  await page.locator("[data-testid=res-new-rooms] label").filter({ hasText: roomLabel }).getByRole("checkbox").first().check();
  await page.getByTestId("res-new-date").fill(WORK_DAY);
  await page.getByTestId("res-new-minutes").fill("45");
  await page.getByTestId("res-new-tasks").fill("Check the seal\nWipe the frame");
  await page.getByTestId("res-new-save").click();
  await expect(page).toHaveURL(/\/maintenance\/residential\/work\/[0-9a-f-]{36}$/);
  orderId = page.url().split("/").pop()!;
  await ready(page);
  const status = page.getByTestId("res-order-status");
  await expect(status).toHaveAttribute("data-lifecycle", "Draft");
  expect((await order(a)).room_ids, "the order is for the room that was ticked").toHaveLength(1);
  await page.getByTestId("res-step-Planned").click();
  await expect(status).toHaveAttribute("data-lifecycle", "Planned");
  // Assigning needs a person from the roster.
  await page.getByTestId("res-assignee").first().check();
  await page.getByTestId("res-assignees-save").click();
  await expect(page.getByTestId("res-assignees-save")).toBeDisabled();
  await page.getByTestId("res-step-Assigned").click();
  await expect(status).toHaveAttribute("data-lifecycle", "Assigned");
  // The daily report for its day counts it as due and assigned.
  const rep = await report(a, "daily", WORK_DAY);
  expect(metric(rep, "due_orders")).toBe(dueBefore + 1);
  expect(metric(rep, "assigned_orders")).toBe(assignedBefore + 1);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("5. work can't start without access; A asks, M records the guard's approval", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page, [/^409 /]);
  await openPage(page, a, `/maintenance/residential/work/${orderId}`);
  await page.getByTestId("res-step-InProgress").click();
  await expect(page.getByTestId("res-order-error")).toContainText(NO_PERMISSION);
  await page.getByTestId("res-order-access-link").click();
  await expect(page).toHaveURL(new RegExp(`/maintenance/residential/access\\?.*order=${orderId}`));
  await ready(page);
  await expect(page.getByTestId("res-ask-order")).toHaveValue(orderId);
  await page.getByTestId("res-ask-save").click();
  const row = page.locator("[data-testid=res-access-row]").first();
  await expect(row).toHaveAttribute("data-state", "Pending");
  requestId = (await row.getAttribute("data-id"))!;
  // M records the guard's yes, naming the guard.
  await openPage(page, m, "/maintenance/residential/access");
  const mine = page.locator(`[data-testid=res-access-row][data-id="${requestId}"]`);
  await mine.getByTestId("res-access-answer").click();
  await expect(page.getByTestId("res-respond-save"), "the guard who answered is required").toBeDisabled();
  await page.getByTestId("res-respond-guard").selectOption(guardId);
  await page.getByTestId("res-respond-save").click();
  await expect(mine).toHaveAttribute("data-state", "Current");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("6. the technician starts, ticks every task and submits", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, a, `/maintenance/residential/work/${orderId}`);
  const status = page.getByTestId("res-order-status");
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
  // A submitted it: no Verify button for A, and the weekly report counts it as waiting for verification.
  await expect(page.getByTestId("res-step-Verified")).toHaveCount(0);
  expect(metric(await report(a, "weekly", WORK_DAY), "submitted_orders")).toBe(submittedBefore + 1);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("7. QA (B) verifies the work", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, b, `/maintenance/residential/work/${orderId}`);
  await page.getByTestId("res-step-Verified").click();
  await expect(page.getByTestId("res-order-status")).toHaveAttribute("data-lifecycle", "Verified");
  const done = await order(b);
  expect(done.verified).toBe(true);
  expect(done.lifecycle).toBe("Verified");
  // Verified work is no longer waiting (weekly) or due (daily), but it stays assigned.
  expect(metric(await report(b, "weekly", WORK_DAY), "submitted_orders")).toBe(submittedBefore);
  expect(metric(await report(b, "daily", WORK_DAY), "due_orders")).toBe(dueBefore);
  expect(metric(await report(b, "daily", WORK_DAY), "assigned_orders")).toBe(assignedBefore + 1);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("8. an alert is raised by the sweep, acknowledged and resolved with a note", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  // An open Critical finding makes the sweep raise a Critical alert.
  expect((await call(a, "POST", `${API}/findings`, { zone_id: zoneId, severity: "Critical", description: "Synthetic critical finding for the journey" })).status).toBe(200);
  await openPage(page, b, "/maintenance/residential/alerts");
  await page.getByTestId("res-sweep").click();
  await expect(page.getByTestId("res-sweep-summary")).toContainText("Sweep done");
  const open = (await call(b, "GET", `${API}/alerts?lifecycle=open`)).json();
  expect(open.length, "the sweep raised alerts").toBeGreaterThan(0);
  await page.getByTestId("res-alert-filter-severity").selectOption("Critical");
  await expect(page.getByTestId("res-alert").first()).toBeVisible();
  const resolvedBefore = (await call(b, "GET", `${API}/alerts?lifecycle=Resolved`)).json().length;
  await page.getByTestId("res-alert").first().getByTestId("res-alert-ack").click();
  await expect.poll(async () => (await call(b, "GET", `${API}/alerts?lifecycle=Acknowledged`)).json().length).toBe(1);
  await page.locator("[data-testid=res-alert][data-lifecycle=Acknowledged]").getByTestId("res-alert-resolve").click();
  await expect(page.getByTestId("res-alert-save")).toBeDisabled();
  await page.getByTestId("res-alert-note").fill("Replaced the seal");
  await page.getByTestId("res-alert-save").click();
  await expect.poll(async () => (await call(b, "GET", `${API}/alerts?lifecycle=Resolved`)).json().length).toBe(resolvedBefore + 1);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("9. the report page opens and its CSV downloads", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  await openPage(page, b, "/maintenance/residential/reports");
  await expect(page.getByTestId("res-report-period")).toContainText("Daily report");
  await page.getByTestId("tab-Weekly").click();
  await expect(page.getByTestId("res-report-period")).toContainText("Weekly report");
  await page.getByTestId("tab-Daily").click();
  const download = page.waitForEvent("download");
  await page.getByTestId("res-report-csv").click();
  expect((await download).suggestedFilename()).toMatch(/^residential-daily-.*\.csv$/);
  const csv = await call(b, "GET", `${API}/reports/weekly?date=${WORK_DAY}&format=csv`);
  expect(csv.status, csv.text).toBe(200);
  expect(csv.text.split("\r\n")[0]).toBe("Confidential: internal");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("10. the zone page, the work list and the report show the same work order in the same state", async ({ browser }) => {
  const { context, page } = await newPage(browser);
  const problems = watch(page);
  // The record itself.
  const one = await order(a);
  expect(one.lifecycle).toBe("Verified");
  expect(one.zone_id).toBe(zoneId);
  // The zone page's Work tab.
  await openPage(page, a, `/maintenance/residential/zones/${zoneId}`);
  await page.getByTestId("tab-Work").click();
  await expect(rowOf(page, "res-order")).toHaveCount(1);
  await expect(rowOf(page, "res-order").getByTestId("res-order-lifecycle")).toHaveText("Verified");
  const zoneApi = (await call(a, "GET", `${API}/zones/${zoneId}`)).json();
  expect(zoneApi.orders.find((o: { id: string }) => o.id === orderId).lifecycle, "the zone API agrees").toBe("Verified");
  // The work list, native work only.
  await openPage(page, a, "/maintenance/residential/work");
  await page.getByTestId("res-work-filter-origin").selectOption("native");
  await expect(rowOf(page, "res-work-row")).toHaveCount(1);
  await expect(rowOf(page, "res-work-row")).toHaveAttribute("data-lifecycle", "Verified");
  await expect(rowOf(page, "res-work-row").getByTestId("res-work-status")).toHaveText("Verified");
  const list = (await call(a, "GET", `${API}/work-orders?origin=native&limit=200`)).json();
  expect(list.items.find((o: { id: string }) => o.id === orderId).lifecycle, "the list API agrees").toBe("Verified");
  // The report: nothing of this order is waiting any more, and it counted once as due and assigned.
  expect(metric(await report(a, "weekly", WORK_DAY), "submitted_orders")).toBe(submittedBefore);
  expect(metric(await report(a, "daily", WORK_DAY), "due_orders")).toBe(dueBefore);
  expect(metric(await report(a, "daily", WORK_DAY), "assigned_orders")).toBe(assignedBefore + 1);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});
