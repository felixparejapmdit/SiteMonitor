/**
 * Phase 7: an authorization sweep over every maintenance endpoint. Without a
 * session: 401. The owner (VIP) and staff without a maintenance permission:
 * never a success and never data. GET endpoints answer 403 outright; POSTs
 * may be refused earlier by body validation (400/422), which is still a refusal.
 */
import { BASE_URL, expect, resetDatabase, test, userFor } from "./helpers";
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
  ["GET", "/maintenance/zones"],
  ["GET", "/maintenance/turnovers"], ["POST", "/maintenance/turnovers"], ["POST", `/maintenance/turnovers/${X}/acknowledge`],
  ["GET", `/maintenance/work-logs?worker=${X}`], ["GET", "/maintenance/work-orders"], ["POST", "/maintenance/work-orders"], ["GET", `/maintenance/work-orders/${X}`],
  ["POST", `/maintenance/work-orders/${X}/cancel`], ["POST", `/maintenance/work-orders/${X}/complete`], ["POST", `/maintenance/work-orders/${X}/logs`],
  ["POST", `/maintenance/work-orders/${X}/assignees`],
  ["POST", `/maintenance/work-orders/${X}/materials`], ["POST", `/maintenance/work-orders/${X}/reopen`], ["POST", `/maintenance/work-orders/${X}/status`],
  ["POST", `/maintenance/work-orders/${X}/verify`],
];

async function call(token: string | null, method: string, path: string) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: token ? { authorization: `Bearer ${token}` } : {} });
  const r = await ctx.fetch(`/api${path}`, { method, data: method === "GET" ? undefined : {} });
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
