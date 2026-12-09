/**
 * Phase 6: maintenance alerts and report snapshots. One alert per
 * rule/record/window; escalation counts from the original age and stops when
 * acknowledged; snoozing needs a reason and an expiry; cleared conditions
 * resolve. Reports cover their period (the prior week and month for the
 * weekly and monthly ones), are frozen once, revised only with a reason and
 * approved by someone other than the taker; the existing Construction jobs
 * and reports are untouched.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();
const ymd = (d: Date) => new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

let asset = "";
let reading = "";
let area = "";
let approver = "";

test.beforeAll(async () => {
  resetDatabase();
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  expect((await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).ok()).toBeTruthy();
  // A second office account, to approve reports someone else took.
  const username = "reports.approver";
  const made = await ctx.post("/api/users", { data: { name: "Reports Approver", role: "OfficeAdmin", phone: "", username, assigned_area_ids: [], is_active: true, initial_password: "first-password-2026" } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, "first-password-2026");
  const changed = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${first.token}` } });
  expect((await changed.post("/api/auth/password", { data: { current_password: "first-password-2026", new_password: "approver-own-secret-2026" } })).ok()).toBeTruthy();
  await changed.dispose();
  approver = (await signIn(username, "approver-own-secret-2026")).token;
  const users: { id: string; username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const id = (u: string) => users.find((x) => x.username === u)!.id;
  const grant = await ctx.put("/api/access", {
    data: {
      changes: [
        { user_id: id("marco"), access: { granted: ["ViewMaintenance", "EncodeInspections", "ManageIssues", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents"], revoked: [] } },
        { user_id: id("ana"), access: { granted: ["ViewMaintenance"], revoked: [] } },
        { user_id: id(username), access: { granted: ["ViewMaintenance"], revoked: [] } },
      ],
    },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  area = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  const a = (await (await ctx.get("/api/assets")).json()).assets.find((x: { is_retired: boolean }) => !x.is_retired);
  asset = a.id;
  expect((await ctx.put(`/api/maintenance/assets/${asset}/profile`, { data: { asset_id: asset, kind: "Pool", version: 0 } })).ok()).toBeTruthy();
  await ctx.post(`/api/maintenance/assets/${asset}/limits`, { data: { approved_by_name: "Licensed operator", limits: [{ parameter: "pH", min: 7.2, max: 7.8 }] } });
  const r = await (await ctx.post(`/api/maintenance/assets/${asset}/readings`, { data: { taken_at: new Date().toISOString(), operator_name: "J. Cruz", values: { pH: 8.4 } } })).json();
  reading = r.id;
  await ctx.post("/api/maintenance/concerns", { data: { area_id: area, title: "Loose handrail", priority: "P2", reporter_name: "R. Santos" } });
  await ctx.post("/api/maintenance/incidents", { data: { occurred_at: hoursAgo(13), area_id: area, description: "Gate motor failed", priority: "P2", reporter_name: "Guard" } });
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

type Alert = { id: string; rule: string; record_id: string; priority: string; escalation_level: number; acknowledged_at: string | null; resolved_at: string | null; version: number };

test("one alert per condition; escalation keeps the original age; acknowledging stops it", async ({ request }) => {
  const first = await (await request.post("/api/maintenance/alerts/sweep")).json();
  expect(first.summary).toMatch(/new alerts/);
  const again = await (await request.post("/api/maintenance/alerts/sweep")).json();
  expect(again.summary, "deduplicated").toContain(" 0 new alerts");

  const live: Alert[] = await (await request.get("/api/maintenance/alerts")).json();
  expect(live.map((a) => a.rule)).toEqual(expect.arrayContaining(["OutOfLimitReading", "UnacknowledgedConcern", "OpenIncident"]));
  const incident = live.find((a) => a.rule === "OpenIncident")!;
  expect(incident, "13 hours old against a 30-minute P2 target: escalated to the cap").toMatchObject({ priority: "P2", escalation_level: 3 });
  const out = live.find((a) => a.rule === "OutOfLimitReading")!;
  expect(out).toMatchObject({ record_id: reading, priority: "P2" });

  const critical: Alert[] = await (await request.get("/api/maintenance/alerts/critical")).json();
  expect(critical.map((a) => a.id), "escalated alerts show in every workspace").toContain(incident.id);

  const acked = await request.post(`/api/maintenance/alerts/${out.id}/ack`);
  expect(acked.ok(), await acked.text()).toBeTruthy();
  expect((await request.post(`/api/maintenance/alerts/${out.id}/ack`)).status()).toBe(409);

  const ana = await userFor(request, "SiteMonitor", "Ana");
  const hers: Alert[] = await (await request.get("/api/maintenance/alerts", auth(ana.token))).json();
  expect(hers.map((a) => a.rule), "incident alerts need the incident permissions").not.toContain("OpenIncident");
  const hersCritical: Alert[] = await (await request.get("/api/maintenance/alerts/critical", auth(ana.token))).json();
  expect(hersCritical.map((a) => a.rule)).not.toContain("OpenIncident");
  const herStats = await (await request.get("/api/maintenance/dashboard", auth(ana.token))).json();
  expect(herStats.incidents_open, "incident counts are restricted too").toBeNull();
  const victoria = await userFor(request, "VipClient");
  expect((await request.get("/api/maintenance/alerts", auth(victoria.token))).status()).toBe(403);
  expect((await request.get("/api/maintenance/alerts/critical", auth(victoria.token))).status()).toBe(403);
});

test("snoozing needs a reason and an expiry; a cleared condition resolves", async ({ request }) => {
  const live: Alert[] = await (await request.get("/api/maintenance/alerts")).json();
  const concern = live.find((a) => a.rule === "UnacknowledgedConcern")!;
  const tomorrow = new Date(Date.now() + 86_400_000).toISOString();
  expect((await request.post(`/api/maintenance/alerts/${concern.id}/snooze`, { data: { until: tomorrow, reason: "" } })).status()).toBe(400);
  expect((await request.post(`/api/maintenance/alerts/${concern.id}/snooze`, { data: { until: new Date(Date.now() + 9 * 86_400_000).toISOString(), reason: "Later" } })).status()).toBe(400);
  const snoozed = await request.post(`/api/maintenance/alerts/${concern.id}/snooze`, { data: { until: tomorrow, reason: "Handrail team on site tomorrow" } });
  expect(snoozed.ok(), await snoozed.text()).toBeTruthy();
  expect((await snoozed.json()).snoozed_by, "the snooze records who").toBeTruthy();

  // A passing retest clears the out-of-limit reading.
  await request.post(`/api/maintenance/assets/${asset}/readings`, { data: { taken_at: new Date().toISOString(), operator_name: "J. Cruz", values: { pH: 7.5 }, retest_of: reading } });
  const swept = await (await request.post("/api/maintenance/alerts/sweep")).json();
  expect(swept.summary).toMatch(/[1-9]\d* resolved/);
  const after: Alert[] = await (await request.get("/api/maintenance/alerts")).json();
  expect(after.map((a) => a.rule)).not.toContain("OutOfLimitReading");
  const history: Alert[] = await (await request.get("/api/maintenance/alerts?all=true")).json();
  expect(history.find((a) => a.rule === "OutOfLimitReading")!.resolved_at, "kept, resolved").toBeTruthy();

  const stats = await (await request.get("/api/maintenance/dashboard")).json();
  expect(stats.concerns_open[1]).toBeGreaterThanOrEqual(1);
  expect(stats.incidents_open).toBe(1);
});

test("reports cover their period, are frozen once, revised with a reason and approved by someone else", async ({ request }) => {
  const a = await request.post("/api/maintenance/snapshots", { data: { kind: "Weekly" } });
  expect(a.ok(), await a.text()).toBeTruthy();
  const weekly = await a.json();
  // The weekly report covers the last full Monday-to-Sunday week.
  const today = new Date();
  const monday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - ((today.getDay() + 6) % 7) - 7);
  const sunday = new Date(monday.getFullYear(), monday.getMonth(), monday.getDate() + 6);
  expect(weekly).toMatchObject({ revision: 1, period_start: ymd(monday), period_end: ymd(sunday), confidentiality: "Internal: maintenance office only" });
  expect(weekly.period_key).toMatch(/^\d{4}-W\d{2}$/);
  expect((await request.post("/api/maintenance/snapshots", { data: { kind: "Weekly" } })).status(), "taken once; a revision needs its reason").toBe(409);
  const rev = await (await request.post("/api/maintenance/snapshots", { data: { kind: "Weekly", reason: "Late SM-F01 forms encoded" } })).json();
  expect(rev).toMatchObject({ revision: 2, revision_reason: "Late SM-F01 forms encoded", period_key: weekly.period_key });
  const weeklies = (await (await request.get("/api/maintenance/snapshots")).json()).filter((s: { kind: string }) => s.kind === "Weekly");
  expect(weeklies.map((s: { revision: number }) => s.revision).sort(), "earlier revisions are kept").toEqual([1, 2]);

  const monthly = await (await request.post("/api/maintenance/snapshots", { data: { kind: "Monthly" } })).json();
  const lastMonth = new Date(today.getFullYear(), today.getMonth() - 1, 1);
  expect(monthly.period_start, "the monthly report covers the prior month").toBe(ymd(lastMonth));

  expect((await request.post(`/api/maintenance/snapshots/${rev.id}/approve`)).status(), "not by the person who took it").toBe(403);
  const ok = await request.post(`/api/maintenance/snapshots/${rev.id}/approve`, auth(approver));
  expect(ok.ok(), await ok.text()).toBeTruthy();
  expect((await ok.json()).approved_at).toBeTruthy();
  expect((await request.post(`/api/maintenance/snapshots/${rev.id}/approve`, auth(approver))).status()).toBe(409);

  const csv = await request.get(`/api/maintenance/snapshots/${rev.id}/csv`);
  expect(csv.headers()["content-type"]).toContain("text/csv");
  const text = await csv.text();
  for (const line of ["Confidentiality", "Inspection completion", "Critical risk", "How it is worked out: Inspection completion"]) expect(text).toContain(line);
  const ana = await userFor(request, "SiteMonitor", "Ana");
  expect((await request.get("/api/maintenance/snapshots", auth(ana.token))).status(), "estate-wide counts are for the office").toBe(403);
});

test("the Alerts & reports page", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/alerts-reports");
  await expect(page.getByRole("link", { name: "Alerts & reports" })).toBeVisible();
  await expect(page.getByTestId("mx-stats")).toContainText("Inspection completion");
  await expect(page.getByTestId("critical-banner"), "critical alerts show in the app bar").toBeVisible();
  await expect(page.getByTestId("al-row").first()).toBeVisible();
  await page.getByTestId("al-row").filter({ hasText: "still open" }).getByTestId("al-ack").click();
  await expect(page.getByText("Acknowledged").first()).toBeVisible();
  await page.getByTestId("snap-row").filter({ hasText: "rev. 2" }).first().getByTestId("snap-print").click();
  await expect(page.frameLocator("[data-testid=maint-print-frame]").getByText("Open concerns P1 / P2 / P3 / P4")).toBeVisible();
});
