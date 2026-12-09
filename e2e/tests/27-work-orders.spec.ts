/**
 * Phase 3: maintenance work orders and individual accountability. Being
 * assigned is not proof of work: only recorded contributions (SM-F05) count,
 * and work can't be completed without one. An independent verifier (SM-F06)
 * who neither did nor led the work closes it, recorded by someone other than
 * the person who completed it. Concerns follow their work orders' status.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const ALL_MAINT = ["ViewMaintenance", "EncodeInspections", "ManageIssues", "AssignWork", "LogWork", "VerifyWork"];
const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

let area = "";
let people: { id: string; name: string }[] = [];
let concerns: { id: string; title: string }[] = [];
let wo = { id: "", version: 0 };

test.beforeAll(async () => {
  resetDatabase();
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  expect((await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).ok()).toBeTruthy();
  const users: { id: string; username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const id = (u: string) => users.find((x) => x.username === u)!.id;
  // Marco runs the work; Ana (a Site Monitor) can only record verifications.
  const grant = await ctx.put("/api/access", {
    data: {
      changes: [
        { user_id: id("marco"), access: { granted: ALL_MAINT, revoked: [] } },
        { user_id: id("ana"), access: { granted: ["ViewMaintenance", "VerifyWork"], revoked: [] } },
      ],
    },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  area = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  people = (await (await ctx.get("/api/workers")).json()).slice(0, 4);
  for (const [title, priority] of [["Leaking tap in the pantry", "P2"], ["Loose cabinet hinge", "P3"]]) {
    const c = await ctx.post("/api/maintenance/concerns", { data: { area_id: area, title, priority, reporter_name: "R. Santos" } });
    expect(c.ok(), await c.text()).toBeTruthy();
    concerns.push(await c.json());
  }
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

const concernStatus = async (request: APIRequestContext, i: number) => (await (await request.get(`/api/maintenance/concerns/${concerns[i].id}`)).json()).concern.detail.status;

test("a work order covers concerns; assignment alone is not participation", async ({ request }) => {
  const [lead, crew] = people;
  expect((await request.post("/api/maintenance/work-orders", { data: { issue_ids: [], title: "Nothing" } })).status(), "at least one concern").toBe(400);
  expect((await request.post("/api/maintenance/work-orders", { data: { issue_ids: [concerns[0].id], title: " " } })).status(), "a title").toBe(400);

  const made = await request.post("/api/maintenance/work-orders", {
    data: { issue_ids: concerns.map((c) => c.id), title: "Pantry fixes", lead_worker_id: lead.id, assignees: [crew.id] },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const full = await made.json();
  wo = { id: full.row.id, version: full.row.version };
  expect(full.row.wo_number).toMatch(/^WO-\d{4}-\d{6}$/);
  expect(full.row).toMatchObject({ status: "Assigned", priority: "P2" });
  expect(full.row.assignees.sort()).toEqual([lead.id, crew.id].sort());
  expect(full.row.contributors, "nobody has worked yet").toEqual([]);
  expect(await concernStatus(request, 0)).toBe("Assigned");

  const early = await request.post(`/api/maintenance/work-orders/${wo.id}/complete`, { data: { results: "Done", version: wo.version } });
  expect(early.status(), "no recorded contribution, no completion").toBe(400);
  expect(await early.text()).toContain("SM-F05");

  const future = await request.post(`/api/maintenance/work-orders/${wo.id}/logs`, { data: { worker_id: crew.id, task: "Replaced washer", started_at: hoursAgo(1), ended_at: hoursAgo(-2) } });
  expect(future.status(), "work times can't be in the future").toBe(400);
  const logged = await request.post(`/api/maintenance/work-orders/${wo.id}/logs`, { data: { worker_id: crew.id, task: "Replaced washer", started_at: hoursAgo(3), ended_at: hoursAgo(2) } });
  expect(logged.ok(), await logged.text()).toBeTruthy();
  expect((await logged.json()).row.contributors).toEqual([crew.id]);

  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/status`, { data: { to: "AwaitingMaterials", version: wo.version } })).status(), "waiting needs a reason").toBe(400);
  let moved = await (await request.post(`/api/maintenance/work-orders/${wo.id}/status`, { data: { to: "AwaitingMaterials", reason: "Hinge on order", version: wo.version } })).json();
  expect(await concernStatus(request, 1)).toBe("AwaitingMaterials");
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/status`, { data: { to: "InProgress", version: wo.version } })).status(), "stale version").toBe(409);
  moved = await (await request.post(`/api/maintenance/work-orders/${wo.id}/status`, { data: { to: "InProgress", version: moved.row.version } })).json();
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/status`, { data: { to: "Closed", version: moved.row.version } })).status(), "closing only by verification").toBe(400);

  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/materials`, { data: { item: "Washer", quantity: 0, unit: "pc" } })).status()).toBe(400);
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/materials`, { data: { item: "Washer", quantity: 2, unit: "pc" } })).ok()).toBeTruthy();

  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/complete`, { data: { version: moved.row.version } })).status(), "SM-F05 results are required").toBe(400);
  const done = await (await request.post(`/api/maintenance/work-orders/${wo.id}/complete`, { data: { results: "Washer replaced; hinge refitted", version: moved.row.version } })).json();
  expect(done.row.completion_results).toBe("Washer replaced; hinge refitted");
  expect(done.row.status).toBe("AwaitingVerification");
  expect(await concernStatus(request, 0)).toBe("AwaitingVerification");
  wo.version = done.row.version;
});

test("verification is independent: not by a contributor or the lead, not recorded by the completer", async ({ request }) => {
  const [lead, crew, verifier] = people;
  const ana = await userFor(request, "SiteMonitor", "Ana");
  const as = (body: object) => ({ ...auth(ana.token), data: { version: wo.version, ...body } });
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, as({ verifier_worker_id: crew.id, passed: true }))).status(), "a contributor").toBe(403);
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, as({ verifier_worker_id: lead.id, passed: true }))).status(), "the lead").toBe(403);
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, { data: { verifier_worker_id: verifier.id, passed: true, version: wo.version } })).status(), "the account that completed it").toBe(403);
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, as({ verifier_worker_id: verifier.id, passed: false }))).status(), "a fail says what is wrong").toBe(400);

  const failed = await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, as({ verifier_worker_id: verifier.id, passed: false, remaining_defects: "Still dripping" }));
  expect(failed.ok(), await failed.text()).toBeTruthy();
  const back = await failed.json();
  expect(back.row).toMatchObject({ status: "FailedVerification", status_reason: "Still dripping" });
  expect(await concernStatus(request, 0)).toBe("InProgress");

  const stale = await request.post(`/api/maintenance/work-orders/${wo.id}/complete`, { data: { results: "Tightened", version: back.row.version } });
  expect(stale.status(), "the corrective work must be recorded first").toBe(400);
  expect(await stale.text()).toContain("corrective");
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/logs`, { data: { worker_id: crew.id, task: "Tightened the fitting", started_at: hoursAgo(1), ended_at: hoursAgo(0.5) } })).ok()).toBeTruthy();
  const again = await (await request.post(`/api/maintenance/work-orders/${wo.id}/complete`, { data: { results: "Fitting tightened", version: back.row.version } })).json();
  wo.version = again.row.version;
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, as({ verifier_worker_id: verifier.id, passed: true, criteria: "No drip" }))).status(), "a pass records the tests").toBe(400);
  const passed = await request.post(`/api/maintenance/work-orders/${wo.id}/verify`, as({ verifier_worker_id: verifier.id, passed: true, criteria: "No drip after 10 minutes", tests: "Ran the tap for 10 minutes" }));
  expect(passed.ok(), await passed.text()).toBeTruthy();
  const closed = await passed.json();
  expect(closed.row.status).toBe("Closed");
  expect(closed.verifications.map((v: { passed: boolean }) => v.passed)).toEqual([false, true]);
  expect(await concernStatus(request, 0)).toBe("Closed");
  expect(await concernStatus(request, 1)).toBe("Closed");
  wo.version = closed.row.version;
});

test("reopening keeps the history; cancelling needs a reason and an approver; the owner never sees work orders", async ({ request }) => {
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/reopen`, { data: { reason: "", version: wo.version } })).status()).toBe(400);
  const reopened = await (await request.post(`/api/maintenance/work-orders/${wo.id}/reopen`, { data: { reason: "Leak came back", version: wo.version } })).json();
  expect(reopened.row).toMatchObject({ status: "InProgress", reopen_count: 1 });
  expect(reopened.events.map((e: { kind: string }) => e.kind)).toEqual(expect.arrayContaining(["created", "completed", "failed-verification", "verified", "reopened"]));
  expect(await concernStatus(request, 0)).toBe("InProgress");

  const ana = await userFor(request, "SiteMonitor", "Ana");
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/cancel`, { ...auth(ana.token), data: { reason: "No", version: reopened.row.version } })).status(), "verifiers can't cancel").toBe(403);
  expect((await request.post(`/api/maintenance/work-orders/${wo.id}/cancel`, { data: { reason: "", version: reopened.row.version } })).status()).toBe(400);
  const cancelled = await (await request.post(`/api/maintenance/work-orders/${wo.id}/cancel`, { data: { reason: "Replaced by a contractor job", version: reopened.row.version } })).json();
  expect(cancelled.row.status).toBe("Cancelled");
  expect(cancelled.row.cancel_approved_by).toBeTruthy();
  expect(await concernStatus(request, 0), "with its only work cancelled, an unowned concern goes back to Open (and its alert)").toBe("Open");

  const logs = await (await request.get(`/api/maintenance/work-logs?worker=${people[1].id}`)).json();
  expect(logs.map((l: { wo_number: string }) => l.wo_number)).toContain(cancelled.row.wo_number);
  const victoria = await userFor(request, "VipClient");
  expect((await request.get("/api/maintenance/work-orders", auth(victoria.token))).status()).toBe(403);
});

test("the Work orders page: create, assign, record who worked, print", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/work-orders");
  await expect(page.getByRole("link", { name: "Work orders" })).toBeVisible();
  await page.getByTestId("wo-new").click();
  const form = page.getByTestId("wo-form");
  await form.getByTestId("wo-concern").filter({ hasText: "Leaking tap" }).locator("input").check();
  await form.getByTestId("wo-title").fill("Pantry tap again");
  await form.getByTestId("wo-save").click();

  const detail = page.getByTestId("wo-detail");
  await expect(detail).toHaveAttribute("data-status", "AwaitingAssessment");
  await detail.getByTestId("wo-assign-lead").selectOption({ label: people[0].name });
  await detail.getByTestId("wo-assign").click();
  await expect(detail).toHaveAttribute("data-status", "Assigned");

  const day = new Date(Date.now() - 86_400_000);
  const ymd = new Date(day.getTime() - day.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
  await detail.getByTestId("log-worker").selectOption({ label: people[2].name });
  await detail.getByTestId("log-task").fill("Tightened the fitting");
  await detail.getByTestId("log-start").fill(`${ymd}T09:00`);
  await detail.getByTestId("log-end").fill(`${ymd}T10:00`);
  await detail.getByTestId("log-save").click();
  await expect(detail.getByTestId("wo-contributors")).toContainText(people[2].name);
  await expect(detail.getByTestId("wo-logs")).toContainText("Tightened the fitting");

  await detail.getByTestId("wo-print").click();
  const frame = page.frameLocator("[data-testid=maint-print-frame]");
  await expect(frame.getByText("Work Accomplishment").first()).toBeVisible();
  await expect(frame.getByText("Tightened the fitting")).toBeVisible();
});
