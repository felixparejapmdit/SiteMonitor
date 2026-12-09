/**
 * Phase 7: an authorization sweep over every maintenance endpoint. Without a
 * session: 401. The owner (VIP) and staff without a maintenance permission:
 * never a success and never data. GET endpoints answer 403 outright; POSTs
 * may be refused earlier by body validation (400/422), which is still a refusal.
 */
import { BASE_URL, expect, resetDatabase, signIn, test, User, userFor } from "./helpers";
import { APIRequestContext, request as pwRequest } from "@playwright/test";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const X = "00000000-0000-0000-0000-0000000000aa";
const ROUTES: [string, string][] = [
  ["GET", "/maintenance/alerts"], ["GET", "/maintenance/alerts/critical"], ["POST", "/maintenance/alerts/sweep"], ["POST", `/maintenance/alerts/${X}/ack`], ["POST", `/maintenance/alerts/${X}/snooze`],
  ["GET", "/maintenance/assets"], ["GET", `/maintenance/assets/${X}`], ["POST", `/maintenance/assets/${X}/limits`], ["PUT", `/maintenance/assets/${X}/profile`],
  ["POST", `/maintenance/assets/${X}/readings`], ["POST", `/maintenance/assets/${X}/services`],
  ["GET", "/maintenance/concerns"], ["POST", "/maintenance/concerns"], ["GET", `/maintenance/concerns/suggest?area_id=${X}`], ["GET", `/maintenance/concerns/${X}`],
  ["POST", `/maintenance/concerns/${X}/to-owner`], ["POST", `/maintenance/concerns/${X}/triage`], ["POST", `/maintenance/concerns/${X}/close`],
  ["GET", `/maintenance/consolidation?area_id=${X}&from=2026-12-01&to=2026-12-01`], ["GET", "/maintenance/consolidations"], ["POST", "/maintenance/consolidations"],
  ["GET", "/maintenance/coverage"], ["GET", "/maintenance/dashboard"], ["GET", "/maintenance/duty/roster"],
  ["GET", "/maintenance/forms"], ["POST", "/maintenance/forms/issue"], ["GET", `/maintenance/forms/${X}/events`], ["POST", `/maintenance/forms/${X}/missing`],
  ["GET", `/maintenance/forms/${X}/print`], ["POST", `/maintenance/forms/${X}/reprint`], ["POST", `/maintenance/forms/${X}/return`], ["POST", `/maintenance/forms/${X}/void`],
  ["GET", "/maintenance/incidents"], ["POST", "/maintenance/incidents"], ["GET", `/maintenance/incidents/${X}`], ["POST", `/maintenance/incidents/${X}/concern`],
  ["POST", `/maintenance/incidents/${X}/update`],
  ["GET", "/maintenance/inspections"], ["POST", "/maintenance/inspections/encode"], ["GET", `/maintenance/inspections/form/${X}`], ["GET", `/maintenance/inspections/${X}`],
  ["POST", `/maintenance/inspections/${X}/review`], ["POST", `/maintenance/inspections/${X}/submit`],
  ["GET", "/maintenance/monitors"], ["POST", "/maintenance/monitors"], ["POST", `/maintenance/monitors/${X}/end`],
  ["GET", "/maintenance/occurrences"], ["POST", "/maintenance/occurrences/generate"], ["POST", `/maintenance/occurrences/${X}/except`],
  ["POST", "/maintenance/pm/generate"], ["GET", "/maintenance/pm/occurrences"], ["POST", `/maintenance/pm/occurrences/${X}/defer`], ["POST", `/maintenance/pm/occurrences/${X}/done`],
  ["GET", "/maintenance/pm/plans"], ["POST", "/maintenance/pm/plans"], ["POST", `/maintenance/pm/plans/${X}/end`],
  ["GET", "/maintenance/schedules"], ["POST", "/maintenance/schedules"], ["POST", `/maintenance/schedules/${X}/end`],
  ["GET", "/maintenance/snapshots"], ["POST", "/maintenance/snapshots"], ["GET", `/maintenance/snapshots/${X}`],
  ["POST", `/maintenance/snapshots/${X}/approve`], ["GET", `/maintenance/snapshots/${X}/csv`],
  ["GET", "/maintenance/templates"], ["POST", "/maintenance/templates"], ["POST", `/maintenance/templates/${X}/publish`],
  ["GET", "/maintenance/zones"], ["GET", "/maintenance/category-reviews"], ["POST", `/maintenance/category-reviews/work_items/${X}`],
  ["GET", "/maintenance/turnovers"], ["POST", "/maintenance/turnovers"], ["POST", `/maintenance/turnovers/${X}/acknowledge`],
  ["GET", "/maintenance/turnover-people"], ["POST", `/maintenance/turnovers/${X}/incoming`],
  ["GET", `/maintenance/work-logs?worker=${X}`], ["GET", "/maintenance/work-orders"], ["POST", "/maintenance/work-orders"], ["GET", `/maintenance/work-orders/${X}`],
  ["POST", `/maintenance/work-orders/${X}/cancel`], ["POST", `/maintenance/work-orders/${X}/complete`], ["POST", `/maintenance/work-orders/${X}/logs`],
  ["POST", `/maintenance/work-orders/${X}/assignees`],
  ["POST", `/maintenance/work-orders/${X}/materials`], ["POST", `/maintenance/work-orders/${X}/reopen`], ["POST", `/maintenance/work-orders/${X}/status`],
  ["POST", `/maintenance/work-orders/${X}/verify`],
];

async function call(token: string | null, method: string, path: string, body: object = {}) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: token ? { authorization: `Bearer ${token}` } : {} });
  const r = await ctx.fetch(`/api${path}`, { method, data: method === "GET" ? undefined : body });
  const out = { status: r.status(), body: await r.text() };
  await ctx.dispose();
  return out;
}

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

async function setModule(on: boolean) {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: on } });
  await ctx.dispose();
}

// The module is on, so every endpoint's own permission check is what refuses.
test.beforeAll(async () => {
  resetDatabase();
  await setModule(true);
});
test.afterAll(() => setModule(false));

test("every maintenance endpoint refuses callers without a session, the owner, and staff without a maintenance permission", async ({ request }) => {
  const vip = await userFor(request, "VipClient");
  const jun = await userFor(request, "SiteMonitor", "Jun"); // no maintenance permission by default
  const leaks: string[] = [];
  for (const [method, path] of ROUTES) {
    const anon = await call(null, method, path);
    if (anon.status !== 401) leaks.push(`anon ${method} ${path} → ${anon.status}`);
    for (const [who, u] of [["vip", vip], ["no-permission staff", jun]] as const) {
      const r = await call(u.token, method, path);
      const refused = method === "GET" ? r.status === 403 : [400, 403, 422].includes(r.status);
      if (!refused) leaks.push(`${who} ${method} ${path} → ${r.status} ${r.body.slice(0, 80)}`);
    }
  }
  expect(leaks, leaks.join("\n")).toEqual([]);
});

test("with the module off, or without the Maintenance workspace, even a fully granted person is refused", async ({ request }) => {
  const ctx = await admin();
  const users: { id: string; username: string }[] = await (await ctx.get("/api/users")).json();
  const marco = users.find((u) => u.username === "marco")!.id;
  expect((await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: ["ViewMaintenance", "ManageIncidents"], revoked: [] } }] } })).ok()).toBeTruthy();
  expect((await request.get("/api/maintenance/work-orders")).status(), "granted and the module on: allowed").toBe(200);
  await setModule(false);
  expect((await request.get("/api/maintenance/work-orders")).status(), "module off").toBe(403);
  expect((await request.get("/api/maintenance/incidents")).status()).toBe(403);
  await setModule(true);
  expect((await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: ["ViewMaintenance", "ManageIncidents"], revoked: ["AccessMaintenance"] } }] } })).ok()).toBeTruthy();
  expect((await request.get("/api/maintenance/work-orders")).status(), "the Maintenance workspace revoked").toBe(403);
  expect((await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: [], revoked: [] } }] } })).ok()).toBeTruthy();
  await ctx.dispose();
});

const REVIEW_ROUTES = ["/maintenance/category-reviews", `/maintenance/category-reviews/work_items/${X}`];
const refused = (method: string, status: number) => (method === "GET" ? status === 403 : [400, 403, 422].includes(status));

/** Creates an account through the API and signs it in after its first password change. */
async function account(username: string, role: string): Promise<User> {
  const ctx = await admin();
  const first = "maintenance-first-2026";
  const made = await ctx.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: first } });
  expect(made.ok(), await made.text()).toBeTruthy();
  await ctx.dispose();
  const signed = await signIn(username, first);
  const changed = await call(signed.token, "POST", "/auth/password", { current_password: first, new_password: `${username} own 2026` });
  expect(changed.status, changed.body).toBe(200);
  return signIn(username, `${username} own 2026`);
}

test("[plan-03:15] the default Office Admin reaches only the two category-review routes", async () => {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  expect((await call(a.token, "GET", REVIEW_ROUTES[0])).status).toBe(200);
  // An unknown record: past the permission check, refused as already decided (409), not as forbidden.
  expect((await call(a.token, "POST", REVIEW_ROUTES[1], { category: "General", reason: "Check" })).status).toBe(409);
  const leaks: string[] = [];
  for (const [method, path] of ROUTES.filter(([, p]) => !REVIEW_ROUTES.includes(p))) {
    const r = await call(a.token, method, path);
    if (!refused(method, r.status)) leaks.push(`${method} ${path} → ${r.status} ${r.body.slice(0, 80)}`);
  }
  expect(leaks, leaks.join("\n")).toEqual([]);
  for (const path of ["/maintenance/incidents", "/maintenance/work-orders", "/maintenance/alerts", "/maintenance/inspections"]) {
    expect((await call(a.token, "GET", path)).status, path).toBe(403);
  }
});

test("[plan-03:15] Office Staff holding only AccessMaintenance, and a Maytungkulin, are refused", async () => {
  const staff = await account("maint.staff", "OfficeStaff");
  const ctx = await admin();
  const grant = await ctx.put("/api/access", { data: { changes: [{ user_id: staff.id, access: { granted: ["AccessMaintenance"], revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  await ctx.dispose();
  const worker = await account("maint.worker", "Maytungkulin");
  const leaks: string[] = [];
  for (const [method, path] of ROUTES) {
    const s = await call(staff.token, method, path);
    if (method === "GET" && s.status !== 403) leaks.push(`staff ${method} ${path} → ${s.status}`);
    const w = await call(worker.token, method, path);
    if (w.status !== 403) leaks.push(`worker ${method} ${path} → ${w.status}`);
  }
  expect(leaks, leaks.join("\n")).toEqual([]);
});

test("[D-49] every maintenance route answers 403 for Residential and 400 for an unknown category", async () => {
  const ctx = await admin();
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const put = (granted: string[]) => ctx.put("/api/access", { data: { changes: [{ user_id: a.id, access: { granted, revoked: [] } }] } });
  expect((await put(["ViewMaintenance", "ManageIncidents"])).ok()).toBeTruthy();
  const bad: string[] = [];
  try {
    for (const [method, path] of ROUTES) {
      const sep = path.includes("?") ? "&" : "?";
      for (const [category, want] of [["Residential", 403], ["Unknown", 400]] as const) {
        const r = await call(a.token, method, `${path}${sep}category=${category}`);
        if (r.status !== want) bad.push(`${method} ${path} ${category} → ${r.status}`);
      }
    }
  } finally {
    await put([]);
    await ctx.dispose();
  }
  expect(bad, bad.join("\n")).toEqual([]);
});
