/**
 * Phase 4: preventive maintenance and specialized equipment. Readings are
 * flagged against limits a named qualified operator approved (versioned),
 * never corrected; a breakdown takes equipment out of service until a named
 * person authorizes its return; preventive tasks are generated once, missed
 * ones are kept, and disruptive work on a Quiet Day is flagged.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { api, BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const NIL = "00000000-0000-0000-0000-000000000000";
const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
const ymd = (offsetDays: number) => {
  const d = new Date(Date.now() + offsetDays * 86_400_000);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

let pool = { id: "", name: "", area: "" };
let other = { id: "", name: "" };
let worker = "";

test.beforeAll(async () => {
  resetDatabase();
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  expect((await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).ok()).toBeTruthy();
  const users: { id: string; username: string }[] = await (await ctx.get("/api/users")).json();
  const id = (u: string) => users.find((x) => x.username === u)!.id;
  const grant = await ctx.put("/api/access", {
    data: {
      changes: [
        { user_id: id("marco"), access: { granted: ["ViewMaintenance", "ManagePlans", "RecordReadings"], revoked: [] } },
        { user_id: id("ana"), access: { granted: ["ViewMaintenance", "RecordReadings"], revoked: [] } },
      ],
    },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  const assets: { id: string; name: string; current_area_id: string; is_retired: boolean }[] = (await (await ctx.get("/api/assets")).json()).assets.filter((a: { is_retired: boolean }) => !a.is_retired);
  pool = { id: assets[0].id, name: assets[0].name, area: assets[0].current_area_id };
  other = { id: assets[1].id, name: assets[1].name };
  worker = (await (await ctx.get("/api/workers")).json())[0].id;
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

test("readings are flagged against the approved limits in force, never corrected", async ({ request }) => {
  const profile = await request.put(`/api/maintenance/assets/${pool.id}/profile`, { data: { asset_id: pool.id, kind: "Pool", indoor: false, contractor: "Pool contractor", version: 0 } });
  expect(profile.ok(), await profile.text()).toBeTruthy();
  expect((await profile.json()).profile).toMatchObject({ kind: "Pool", version: 0 });
  expect((await request.put(`/api/maintenance/assets/${pool.id}/profile`, { data: { asset_id: pool.id, kind: "Pool", version: 5 } })).status(), "stale profile").toBe(409);

  const limits = (approved_by_name: string, min: number, max: number) => ({ data: { approved_by_name, limits: [{ parameter: "pH", min: 7.2, max: 7.8 }, { parameter: "Free chlorine", unit: "mg/L", min, max }] } });
  expect((await request.post(`/api/maintenance/assets/${pool.id}/limits`, limits("", 1, 3))).status(), "the approver is named").toBe(400);
  expect((await request.post(`/api/maintenance/assets/${pool.id}/limits`, limits("Licensed operator", 3, 1))).status(), "min above max").toBe(400);
  const v1 = await (await request.post(`/api/maintenance/assets/${pool.id}/limits`, limits("Licensed operator", 1, 3))).json();
  expect(v1.limits.map((l: { version: number }) => l.version)).toEqual([1, 1]);

  const now = () => new Date().toISOString();
  const reading = (values: object, extra: object = {}) => ({ data: { taken_at: now(), operator_name: "J. Cruz", values, ...extra } });
  const post = (body: object) => request.post(`/api/maintenance/assets/${pool.id}/readings`, body);
  expect((await post(reading({ pH: true }))).status(), "a number or a short check result").toBe(400);
  expect((await post(reading({ "Water clarity": "x".repeat(200) }))).status(), "check results are short").toBe(400);
  expect((await post({ data: { taken_at: hoursAgo(-2), operator_name: "J. Cruz", values: { pH: 7.4 } } })).status(), "not in the future").toBe(400);
  const checked = await (await post(reading({ pH: 7.4, "Water clarity": "OK" }))).json();
  expect(checked, "observation checks are kept as written").toMatchObject({ out_of_limit: [], values: { "Water clarity": "OK" } });
  const before = await (await post({ data: { taken_at: hoursAgo(5), operator_name: "J. Cruz", values: { "Free chlorine": 0.4 } } })).json();
  expect(before, "taken before any limits were approved: not judged by later ones").toMatchObject({ out_of_limit: [], limits_version: 0 });
  const low = await (await post(reading({ pH: 7.4, "Free chlorine": 0.4 }))).json();
  expect(low).toMatchObject({ out_of_limit: ["Free chlorine"], limits_version: 1, values: { "Free chlorine": 0.4 } });

  const otherReading = await request.post(`/api/maintenance/assets/${other.id}/readings`, reading({ Load: 40 }));
  expect(otherReading.ok(), "readings don't need a profile").toBeTruthy();
  expect((await post(reading({ "Free chlorine": 1.5 }, { retest_of: (await otherReading.json()).id }))).status(), "a retest follows the same equipment").toBe(400);
  const retest = await (await post(reading({ pH: 7.4, "Free chlorine": 1.5 }, { retest_of: low.id }))).json();
  expect(retest.out_of_limit).toEqual([]);

  const v2 = await (await request.post(`/api/maintenance/assets/${pool.id}/limits`, limits("Licensed operator", 2, 4))).json();
  const later = await (await post(reading({ "Free chlorine": 1.5 }))).json();
  expect(later, "new limits apply from now on").toMatchObject({ out_of_limit: ["Free chlorine"], limits_version: 2 });
  // Written on paper between the two approvals and encoded afterwards: judged by the limits in force when it was taken.
  const mid = new Date((Date.parse(v1.limits[0].approved_at) + Date.parse(v2.limits[0].approved_at)) / 2).toISOString();
  const late = await (await post({ data: { taken_at: mid, operator_name: "J. Cruz", values: { "Free chlorine": 1.5 } } })).json();
  expect(late, "checked against the limits in force when taken").toMatchObject({ out_of_limit: [], limits_version: 1 });
  const card = await (await request.get(`/api/maintenance/assets/${pool.id}`)).json();
  expect(card.readings.find((r: { id: string }) => r.id === retest.id).limits_version, "earlier readings keep their version").toBe(1);
});

test("a breakdown takes equipment out of service until a named person authorizes its return", async ({ request }) => {
  const svc = (kind: string, extra: object = {}) => ({ data: { id: NIL, asset_id: pool.id, kind, on_date: ymd(0), description: `${kind} record`, ...extra } });
  expect((await request.post(`/api/maintenance/assets/${other.id}/services`, svc("Service"))).status(), "needs a profile first").toBe(400);
  expect((await request.post(`/api/maintenance/assets/${pool.id}/services`, svc("Service", { on_date: ymd(2) }))).status(), "not in the future").toBe(400);

  const down = await (await request.post(`/api/maintenance/assets/${pool.id}/services`, svc("Breakdown", { description: "Pump seal failed" }))).json();
  expect(down.profile).toMatchObject({ out_of_service: true, out_of_service_reason: "Pump seal failed" });
  const edit = await (await request.put(`/api/maintenance/assets/${pool.id}/profile`, { data: { ...down.profile, out_of_service: false, notes: "edited" } })).json();
  expect(edit.profile, "the profile form can't put it back in service").toMatchObject({ out_of_service: true, notes: "edited" });
  expect((await request.post(`/api/maintenance/assets/${pool.id}/services`, svc("ReturnToService"))).status(), "the authorizer is named").toBe(400);
  const back = await (await request.post(`/api/maintenance/assets/${pool.id}/services`, svc("ReturnToService", { authorized_by_name: "Facilities head", next_service_due: ymd(90) }))).json();
  expect(back.profile).toMatchObject({ out_of_service: false, next_service_due: ymd(90) });
  const cert = await (await request.post(`/api/maintenance/assets/${pool.id}/services`, svc("Certificate", { certificate_no: "WQ-1001", certificate_expiry: ymd(20) }))).json();
  expect(cert.profile).toMatchObject({ certificate_no: "WQ-1001", certificate_expiry: ymd(20) });
  expect(cert.services.map((s: { kind: string }) => s.kind)).toEqual(expect.arrayContaining(["Breakdown", "ReturnToService", "Certificate"]));
});

test("preventive tasks: generated once, missed ones kept, disruptive work on a Quiet Day flagged", async ({ request }) => {
  const vip = await userFor(request, "VipClient");
  const day7 = new Date(`${ymd(7)}T00:00:00`);
  const qd = await api(request, vip).post("/agenda/quiet-day", { title: "Family gathering", description: "", start_time: new Date(day7.getTime() + 10 * 3600_000).toISOString(), end_time: new Date(day7.getTime() + 14 * 3600_000).toISOString() });
  expect(qd.ok(), await qd.text()).toBeTruthy();

  const plan = { id: NIL, title: "Pool pump service", area_id: pool.area, asset_id: pool.id, every_days: 7, window_days: 2, disruptive: true, starts_on: ymd(-14) };
  expect((await request.post("/api/maintenance/pm/plans", { data: { ...plan, every_days: 0 } })).status()).toBe(400);
  const ana = await userFor(request, "SiteMonitor", "Ana");
  expect((await request.post("/api/maintenance/pm/plans", { ...auth(ana.token), data: plan })).status(), "plans need ManagePlans").toBe(403);
  const made = await request.post("/api/maintenance/pm/plans", { data: plan });
  expect(made.ok(), await made.text()).toBeTruthy();

  // The hourly scheduler may already have generated some of them; either way each day exists once.
  const first = await (await request.post("/api/maintenance/pm/generate", { data: { from: ymd(-14), to: ymd(14) } })).json();
  expect(first.created).toBeLessThanOrEqual(5);
  expect(await (await request.post("/api/maintenance/pm/generate", { data: { from: ymd(-14), to: ymd(14) } })).json(), "exactly once").toEqual({ created: 0, quiet_day_conflicts: 0 });

  const tasks: { id: string; due_on: string; status: string; quiet_day_conflict: boolean }[] = await (await request.get(`/api/maintenance/pm/occurrences?from=${ymd(-14)}&to=${ymd(14)}`)).json();
  const by = (d: number) => tasks.find((t) => t.due_on === ymd(d))!;
  expect(tasks.length, "one task per due day").toBe(5);
  expect(by(-14).status, "past its window: missed, and kept").toBe("Missed");
  expect(by(0).status).toBe("Due");
  expect(by(7).quiet_day_conflict).toBe(true);
  expect(by(14).quiet_day_conflict).toBe(false);

  const late = await request.post(`/api/maintenance/pm/occurrences/${by(-14).id}/done`, { data: { done_by_worker_id: worker, done_at: hoursAgo(1) } });
  expect(late.ok(), "a missed task can still be recorded as done late").toBeTruthy();
  expect((await request.post(`/api/maintenance/pm/occurrences/${by(-14).id}/done`, { data: { done_by_worker_id: worker } })).status()).toBe(409);
  expect((await request.post(`/api/maintenance/pm/occurrences/${by(7).id}/defer`, { data: { reason: "", to: ymd(9) } })).status()).toBe(400);
  expect((await request.post(`/api/maintenance/pm/occurrences/${by(7).id}/defer`, { data: { reason: "Quiet Day" } })).status(), "a deferral needs its new date").toBe(400);
  const deferred = await (await request.post(`/api/maintenance/pm/occurrences/${by(7).id}/defer`, { data: { reason: "Quiet Day; moved after the gathering", to: ymd(9) } })).json();
  expect(deferred, "still tracked, by its new date, which isn't a Quiet Day").toMatchObject({ status: "Deferred", window_end: ymd(9), quiet_day_conflict: false });
  expect(deferred.notes).toContain("moved after the gathering");
  expect((await request.get("/api/maintenance/pm/plans", auth(vip.token))).status()).toBe(403);
});

test("the Equipment care page: equipment card and preventive tasks", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/equipment-care");
  await expect(page.getByRole("link", { name: "Equipment care" })).toBeVisible();
  const row = page.getByTestId("ec-asset").filter({ hasText: pool.name });
  await row.getByTestId("ec-open").click();
  const card = page.getByTestId("ec-card");
  await expect(card.getByTestId("ec-limits")).toContainText("Licensed operator");
  await expect(card.getByTestId("ec-readings")).toContainText("outside limits");
  await card.getByTestId("rd-operator").fill("J. Cruz");
  await card.locator("[data-testid=rd-value][data-param='Free chlorine']").fill("2.5");
  await card.getByTestId("rd-save").click();
  await expect(page.getByText("Reading recorded").first()).toBeVisible();
  await page.keyboard.press("Escape");

  await page.getByTestId("ec-tab-Preventive plans").click();
  await expect(page.getByTestId("pm-task").first()).toBeVisible();
  // The only task on the Quiet Day was deferred off it, so no warning remains.
  await expect(page.getByTestId("pm-task").filter({ has: page.getByTestId("pm-quiet") })).toHaveCount(0);
});
