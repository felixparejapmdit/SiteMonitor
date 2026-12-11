/**
 * Phase 7: the fixes from the readiness audit, end to end (synthetic data).
 * A work order covers one zone; a concern closes without work only by an
 * authorized disposition; a concern sent to the owner keeps its zone and
 * goes back to maintenance when removed from the owner's queue; a second
 * encoder can't overwrite a draft they never saw; nobody who encoded a sheet
 * reviews it; closed SM-F02 slips aren't reused; ending a monitor, a schedule
 * or a plan never rewrites the past; SM-F03 is worked out from the register;
 * critical alerts show in every workspace.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const NIL = "00000000-0000-0000-0000-000000000000";
const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();
const ymd = (days: number) => {
  const d = new Date();
  d.setDate(d.getDate() + days);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const ALL = ["ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents"];

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

let zones: string[] = [];
let anaArea = "";
let workers: { id: string; name: string }[] = [];
let forms: { id: string; serial: string }[] = [];
let template: { slug: string; items: { key: string }[] } = { slug: "", items: [] };

test.beforeAll(async () => {
  resetDatabase();
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  expect((await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).ok()).toBeTruthy();
  const users: { id: string; username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const id = (u: string) => users.find((x) => x.username === u)!.id;
  const grant = await ctx.put("/api/access", {
    data: {
      changes: [
        { user_id: id("marco"), access: { granted: ALL, revoked: [] } },
        { user_id: id("ana"), access: { granted: ["ViewMaintenance", "EncodeInspections", "ReviewInspections"], revoked: [] } },
      ],
    },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  anaArea = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  const map = await (await ctx.get("/api/estate/map")).json();
  zones = map.areas.filter((n: { area: { is_archived: boolean } }) => !n.area.is_archived).map((n: { area: { id: string } }) => n.area.id);
  expect(zones.length).toBeGreaterThanOrEqual(2);
  workers = (await (await ctx.get("/api/workers")).json()).slice(0, 4);
  // Returned SM-F01 forms in Ana's area, to encode.
  const tpl = (await (await ctx.get("/api/maintenance/templates")).json())[0];
  await ctx.post(`/api/maintenance/templates/${tpl.id}/publish`);
  template = tpl;
  const sched = await ctx.post("/api/maintenance/schedules", { data: { id: NIL, template_slug: tpl.slug, area_id: anaArea, frequency: "Daily", due_time: "16:55", starts_on: ymd(0), assignee_worker_id: workers[0].id } });
  expect(sched.ok(), await sched.text()).toBeTruthy();
  await ctx.post("/api/maintenance/occurrences/generate", { data: { from: ymd(0), to: ymd(2) } });
  const occ = await (await ctx.get(`/api/maintenance/occurrences?from=${ymd(0)}&to=${ymd(2)}`)).json();
  const issued = await (await ctx.post("/api/maintenance/forms/issue", { data: { occurrence_ids: occ.filter((o: { area_id: string }) => o.area_id === anaArea).map((o: { id: string }) => o.id) } })).json();
  forms = issued.map((p: { form: { id: string; serial: string } }) => ({ id: p.form.id, serial: p.form.serial }));
  for (const f of forms.slice(0, 2)) {
    expect((await ctx.post(`/api/maintenance/forms/${f.id}/return`, { data: { received_by: "Office clerk" } })).ok()).toBeTruthy();
  }
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

const concern = async (request: APIRequestContext, area: string, title: string, extra: object = {}) => {
  const r = await request.post("/api/maintenance/concerns", { data: { area_id: area, title, priority: "P3", reporter_name: "R. Santos", ...extra } });
  expect(r.ok(), await r.text()).toBeTruthy();
  return r.json();
};

test("a work order covers one zone; closing a concern without work needs an authorized disposition", async ({ request }) => {
  const a = await concern(request, zones[0], "Cracked tile, zone A");
  const b = await concern(request, zones[1], "Loose rail, zone B");
  const mixed = await request.post("/api/maintenance/work-orders", { data: { issue_ids: [a.id, b.id], title: "Mixed" } });
  expect(mixed.status(), "one zone per work order").toBe(400);
  expect(await mixed.text()).toContain("one zone");

  const close = (id: string, body: object, opts: object = {}) => request.post(`/api/maintenance/concerns/${id}/close`, { ...opts, data: { version: 0, ...body } });
  expect((await close(b.id, { disposition: "Duplicate", reason: "" })).status(), "the reason is kept").toBe(400);
  expect((await close(b.id, { disposition: "Because", reason: "x" })).status(), "only listed dispositions").toBe(400);
  const ana = await userFor(request, "SiteMonitor", "Ana");
  expect((await close(b.id, { disposition: "Duplicate", reason: "Same as the stairs rail" }, auth(ana.token))).status(), "needs Manage concerns").toBe(403);
  const closed = await close(b.id, { disposition: "Duplicate", reason: "Same as the stairs rail" });
  expect(closed.ok(), await closed.text()).toBeTruthy();
  expect((await closed.json()).detail).toMatchObject({ status: "Cancelled", disposition: "Duplicate", disposition_reason: "Same as the stairs rail" });
  const history = await (await request.get(`/api/maintenance/concerns/${b.id}`)).json();
  expect(history.events.map((e: { kind: string }) => e.kind)).toContain("disposition");

  expect((await request.post("/api/maintenance/work-orders", { data: { issue_ids: [a.id], title: "Tile", lead_worker_id: workers[0].id } })).ok()).toBeTruthy();
  const fresh = await (await request.get(`/api/maintenance/concerns/${a.id}`)).json();
  expect((await close(a.id, { disposition: "Resolved without a work order", reason: "x", version: fresh.concern.detail.version })).status(), "not while work is open").toBe(400);
});

test("a concern sent to the owner keeps its zone; removing it from the owner's queue sends it back to maintenance", async ({ request }) => {
  const items: { id: string; area_id: string }[] = await (await request.get("/api/work-items")).json();
  expect(items.length).toBeGreaterThanOrEqual(2);
  const c = await concern(request, zones[0], "Pump room door won't lock");
  const sent = await request.post(`/api/maintenance/concerns/${c.id}/to-owner`, { data: { work_item_id: items[0].id, reason: "Owner decides on a new lock" } });
  expect(sent.ok(), await sent.text()).toBeTruthy();
  const other = items.find((w) => w.area_id !== c.area_id) ?? items[1];
  const saved = await request.put(`/api/decisions/${c.id}`, {
    data: { work_item_id: other.id, category: "RoutineUpdate", urgency: "Standard", title: "Pump room door won't lock", issue_description: "The lock is worn.", mitigation_action_taken: "", photo_data_url: null },
  });
  expect(saved.ok(), await saved.text()).toBeTruthy();
  const after = await (await request.get(`/api/maintenance/concerns/${c.id}`)).json();
  expect(after.concern.area_id, "the concern keeps its own zone").toBe(c.area_id);

  const removed = await request.delete(`/api/decisions/${c.id}`);
  expect(removed.ok(), await removed.text()).toBeTruthy();
  expect((await removed.json()).withdrawn).toBe(true);
  const back = await (await request.get(`/api/maintenance/concerns/${c.id}`)).json();
  expect(back.concern.decision_status, "back in the maintenance registry").toBeNull();
  expect(back.events.map((e: { kind: string }) => e.kind)).toContain("withdrawn-from-owner-queue");
});

test("encoding: a second encoder can't overwrite a draft they never saw; nobody who encoded it reviews it; closed slips aren't reused", async ({ request }) => {
  const ana = await userFor(request, "SiteMonitor", "Ana");
  const [ok] = template.items;
  const body = (extra: object = {}) => ({ form_id: forms[0].id, inspector_name: "R. Santos", started_at: hoursAgo(2), answers: [{ item_key: ok.key, result: "Ok" }], ...extra });
  const first = await (await request.post("/api/maintenance/inspections/encode", { data: body() })).json();
  expect(first.inspection.version, "a new draft starts at version 1").toBe(1);
  const blind = await request.post("/api/maintenance/inspections/encode", { ...auth(ana.token), data: body({ version: 0 }) });
  expect(blind.status(), "the second encoder never saw the draft").toBe(409);
  const seen = await request.post("/api/maintenance/inspections/encode", { ...auth(ana.token), data: body({ version: first.inspection.version }) });
  expect(seen.ok(), await seen.text()).toBeTruthy();
  const draft = await seen.json();
  const submitted = await request.post(`/api/maintenance/inspections/${draft.inspection.id}/submit`, { data: { version: draft.inspection.version } });
  expect(submitted.ok(), await submitted.text()).toBeTruthy();
  const sheet = await submitted.json();
  const review = (opts: object = {}) => request.post(`/api/maintenance/inspections/${sheet.inspection.id}/review`, { ...opts, data: { accept: true, version: sheet.inspection.version } });
  // The message proves the encoder rule refused it, not a missing permission (spec 26 covers another person accepting).
  for (const [who, opts] of [["she saved it, so she can't review it", auth(ana.token)], ["nor can the one who submitted it", {}]] as const) {
    const r = await review(opts);
    expect(r.status(), who).toBe(403);
    expect(await r.text()).toContain("You encoded this one");
  }

  // A slip already closed isn't picked up again by its serial.
  const slip = await concern(request, anaArea, "Gate hinge", { f02_serial: "SM-F02-2026-9001" });
  expect((await request.post(`/api/maintenance/concerns/${slip.id}/close`, { data: { disposition: "Not a defect", reason: "Works as designed", version: slip.detail.version } })).ok()).toBeTruthy();
  const defect = template.items[2];
  const enc = await (await request.post("/api/maintenance/inspections/encode", {
    data: { form_id: forms[1].id, inspector_name: "R. Santos", started_at: hoursAgo(2), answers: [{ item_key: defect.key, result: "Defect", observation: "Hinge squeaks", f02_ref: "SM-F02-2026-9001" }] },
  })).json();
  const refused = await request.post(`/api/maintenance/inspections/${enc.inspection.id}/submit`, { data: { version: enc.inspection.version } });
  expect(refused.status()).toBe(400);
  expect(await refused.text()).toContain("already closed");
});

test("ending a monitor, a schedule or a plan never rewrites the past", async ({ request }) => {
  const assign = await request.post("/api/maintenance/monitors", { data: { id: NIL, worker_id: workers[1].id, area_id: zones[1], role: "ZoneMonitor", effective_from: ymd(0), effective_to: ymd(10) } });
  expect(assign.ok(), await assign.text()).toBeTruthy();
  const m = await assign.json();
  const end = (effective_to: string) => request.post(`/api/maintenance/monitors/${m.id}/end`, { data: { effective_to, reason: "Reassigned" } });
  expect((await end(ymd(20))).status(), "ending can't extend an assignment").toBe(400);
  expect((await end(ymd(5))).ok()).toBeTruthy();
  expect((await end(ymd(3))).status(), "an ended assignment isn't rewritten").toBe(400);

  const sched = await (await request.post("/api/maintenance/schedules", { data: { id: NIL, template_slug: template.slug, area_id: zones[1], frequency: "Daily", due_time: "08:00", starts_on: ymd(-3), assignee_worker_id: workers[1].id } })).json();
  await request.post("/api/maintenance/occurrences/generate", { data: { from: ymd(-3), to: ymd(3) } });
  expect((await request.post(`/api/maintenance/schedules/${sched.id}/end`, { data: { ended_on: ymd(-2) } })).ok()).toBeTruthy();
  const occ: { schedule_id: string; due_on: string; status: string }[] = await (await request.get(`/api/maintenance/occurrences?from=${ymd(-3)}&to=${ymd(3)}`)).json();
  const mine = occ.filter((o) => o.schedule_id === sched.id);
  expect(mine.find((o) => o.due_on === ymd(-1))!.status, "a missed inspection stays missed").toBe("Scheduled");
  expect(mine.find((o) => o.due_on === ymd(2))!.status, "upcoming ones are excepted").toBe("Excepted");

  const plan = await (await request.post("/api/maintenance/pm/plans", { data: { id: NIL, title: "Filter check", area_id: zones[1], every_days: 7, window_days: 1, starts_on: ymd(-7) } })).json();
  await request.post("/api/maintenance/pm/generate", { data: { from: ymd(-7), to: ymd(14) } });
  expect((await request.post(`/api/maintenance/pm/plans/${plan.id}/end`, { data: { ended_on: ymd(0) } })).ok()).toBeTruthy();
  const tasks: { plan_id: string; due_on: string; status: string }[] = await (await request.get(`/api/maintenance/pm/occurrences?from=${ymd(-7)}&to=${ymd(14)}`)).json();
  const left = tasks.filter((t) => t.plan_id === plan.id).map((t) => t.due_on).sort();
  expect(left, "the past (missed) and today stay; later tasks nobody did are removed").toEqual([ymd(-7), ymd(0)]);
});

test("SM-F03: the zone consolidation is worked out from the register and frozen when recorded", async ({ request }) => {
  const s = await (await request.get(`/api/maintenance/consolidation?area_id=${anaArea}&from=${ymd(0)}&to=${ymd(2)}`)).json();
  expect(s.expected).toBeGreaterThanOrEqual(forms.length);
  expect(s.received, "the two returned forms").toBeGreaterThanOrEqual(2);
  expect(s.forms.map((f: { serial: string }) => f.serial)).toEqual(expect.arrayContaining(forms.map((f) => f.serial)));
  const body = { area_id: anaArea, period_from: ymd(0), period_to: ymd(2), zone_monitor_name: "", submitted_at: new Date().toISOString() };
  expect((await request.post("/api/maintenance/consolidations", { data: body })).status(), "the zone monitor is named").toBe(400);
  const rec = await request.post("/api/maintenance/consolidations", { data: { ...body, zone_monitor_name: "Zone monitor B", unresolved_risks: "Gate hinge", endorsement: "Checked and complete" } });
  expect(rec.ok(), await rec.text()).toBeTruthy();
  expect(await rec.json()).toMatchObject({ expected: s.expected, received: s.received, missing: s.missing, zone_monitor_name: "Zone monitor B" });
  const list = await (await request.get(`/api/maintenance/consolidations?area_id=${anaArea}`)).json();
  expect(list.length).toBe(1);
});

test("an alert that comes back after it was resolved is live and unacknowledged again", async ({ request }) => {
  const asset = (await (await request.get("/api/assets")).json()).assets.find((a: { is_retired: boolean }) => !a.is_retired).id;
  let version = 0;
  const serviceDueIn = async (days: number) => {
    const saved = await request.put(`/api/maintenance/assets/${asset}/profile`, { data: { asset_id: asset, kind: "Genset", version, next_service_due: ymd(days) } });
    expect(saved.ok(), await saved.text()).toBeTruthy();
    version = (await saved.json()).profile.version;
    expect((await request.post("/api/maintenance/alerts/sweep")).ok()).toBeTruthy();
    const all: { id: string; rule: string; record_id: string; resolved_at: string | null; acknowledged_at: string | null }[] = await (await request.get("/api/maintenance/alerts?all=true")).json();
    return all.filter((a) => a.rule === "ServiceDue" && a.record_id === asset);
  };
  const [first] = await serviceDueIn(3);
  expect(first, "service due within 7 days").toBeTruthy();
  expect((await request.post(`/api/maintenance/alerts/${first.id}/ack`)).ok()).toBeTruthy();
  expect((await serviceDueIn(30)).find((a) => a.id === first.id)!.resolved_at, "resolved once it's no longer due").toBeTruthy();
  const back = (await serviceDueIn(3)).find((a) => a.id === first.id)!;
  expect(back.resolved_at, "the same alert is live again").toBeNull();
  expect(back.acknowledged_at, "and needs acknowledging again").toBeNull();
});

test("a parameter with approved limits is recorded as a number; a duplicate concern isn't a recurring problem", async ({ request }) => {
  const asset: { id: string; current_area_id: string } = (await (await request.get("/api/assets")).json()).assets.filter((a: { is_retired: boolean }) => !a.is_retired)[1];
  expect((await request.put(`/api/maintenance/assets/${asset.id}/profile`, { data: { asset_id: asset.id, kind: "Genset", version: 0 } })).ok()).toBeTruthy();
  const limits = await request.post(`/api/maintenance/assets/${asset.id}/limits`, { data: { approved_by_name: "Qualified operator", limits: [{ parameter: "Fuel level", unit: "%", min: 30 }] } });
  expect(limits.ok(), await limits.text()).toBeTruthy();
  const reading = (value: unknown) => request.post(`/api/maintenance/assets/${asset.id}/readings`, { data: { taken_at: new Date().toISOString(), operator_name: "Operator", values: { "Fuel level": value } } });
  const text = await reading("20");
  expect(text.status(), "text would never be checked against the limits").toBe(400);
  expect(await text.text()).toContain("Fuel level");
  expect((await reading(20)).ok()).toBeTruthy();

  const recurring = async () => {
    expect((await request.post("/api/maintenance/alerts/sweep")).ok()).toBeTruthy();
    const all: { rule: string; record_id: string; resolved_at: string | null }[] = await (await request.get("/api/maintenance/alerts?all=true")).json();
    return all.filter((a) => a.rule === "Recurrence" && a.record_id === asset.id && !a.resolved_at).length;
  };
  await concern(request, asset.current_area_id, "Genset won't start", { asset_id: asset.id });
  const again = await concern(request, asset.current_area_id, "Genset won't start (reported again)", { asset_id: asset.id });
  expect(await recurring(), "two concerns on the same equipment").toBe(1);
  expect((await request.post(`/api/maintenance/concerns/${again.id}/close`, { data: { disposition: "Duplicate", reason: "Same fault, reported twice", version: again.detail.version } })).ok()).toBeTruthy();
  expect(await recurring(), "a duplicate is one problem, not a recurrence").toBe(0);
});

test("critical alerts show in every workspace; switching away from a maintenance page leaves it", async ({ page, request }) => {
  await request.post("/api/maintenance/incidents", { data: { occurred_at: hoursAgo(13), area_id: zones[0], description: "Main breaker tripped", priority: "P1", reporter_name: "Guard" } });
  expect((await request.post("/api/maintenance/alerts/sweep")).ok()).toBeTruthy();
  // The Financial switch is listed only to people holding AccessFinancial, which the Office Admin lacks by default (D-44).
  const who = await userFor(request, "OfficeAdmin");
  const access = (granted: string[], revoked: string[]) => request.put("/api/access", { data: { changes: [{ user_id: who.id, access: { granted, revoked } }] } });
  // /api/access replaces the grants: keep the maintenance ones from beforeAll.
  expect((await access([...ALL, "AccessFinancial"], [])).ok()).toBeTruthy();
  await openAs(page, "OfficeAdmin", "/maintenance/work-orders");
  await expect(page.getByTestId("critical-banner")).toBeVisible();
  await page.getByTestId("workspace-Construction").click();
  await expect(page).not.toHaveURL(/\/maintenance\//);
  await expect(page.getByTestId("workspace-Construction")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("critical-banner"), "still shown in Construction").toBeVisible();
  await page.getByTestId("workspace-Financial").click();
  await expect(page.getByTestId("critical-banner"), "still shown in Financial").toBeVisible();
  await page.getByTestId("critical-open").click();
  await expect(page).toHaveURL(/\/maintenance\/alerts-reports/);
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  expect((await access(ALL, [])).ok()).toBeTruthy();
});
