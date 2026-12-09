/**
 * Phase 1B: the maintenance foundation. Monitor assignments (effective-dated,
 * no overlapping primaries, no new work in archived zones), versioned
 * checklists, schedules whose inspections are generated exactly once, and the
 * paper form register (serials never reused). Every maintenance permission is
 * off until granted, the owner never gets one, and Site Monitors only see
 * their own zones.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const MAINT = ["ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms"];
const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });

async function setWorkspaces(on: boolean) {
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await ctx.get("/api/settings")).json();
  const res = await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: on } });
  if (!res.ok()) throw new Error(`could not switch workspaces: ${await res.text()}`);
  await ctx.dispose();
}

type Node = { area: { id: string; name: string; parent_id: string | null }; children: Node[] };
function flatten(nodes: Node[], out: Node["area"][] = []) {
  for (const n of nodes) {
    out.push(n.area);
    flatten(n.children, out);
  }
  return out;
}
const today = () => {
  const d = new Date();
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const plus = (day: string, n: number) => {
  const d = new Date(`${day}T12:00:00Z`);
  d.setUTCDate(d.getUTCDate() + n);
  return d.toISOString().slice(0, 10);
};

let areas: Node["area"][] = [];
const zone = (name: string) => {
  const a = areas.find((x) => x.name === name);
  if (!a) throw new Error(`zone ${name} not found`);
  return a.id;
};
let workers: { id: string; name: string }[] = [];

test.beforeAll(async ({ playwright }) => {
  resetDatabase();
  await setWorkspaces(true);
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await playwright.request.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  // The sample estate with its workforce (people to assign as monitors).
  const sample = await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData });
  if (!sample.ok()) throw new Error(`sample data: ${await sample.text()}`);
  areas = flatten((await (await ctx.get("/api/estate/map")).json()).areas);
  workers = await (await ctx.get("/api/workers")).json();
  await ctx.dispose();
});

test.afterAll(async () => {
  await setWorkspaces(false);
});

async function userIds(request: APIRequestContext) {
  const users: { id: string; username: string }[] = await (await request.get("/api/users")).json();
  return (u: string) => users.find((p) => p.username === u)!.id;
}

test("maintenance permissions are off for everyone until granted, and never reach the owner", async ({ request }) => {
  expect((await request.get("/api/maintenance/monitors")).status(), "even the Office Admin starts without them").toBe(403);
  const id = await userIds(request);
  const grant = await request.put("/api/access", {
    data: { changes: [{ user_id: id("marco"), access: { granted: MAINT, revoked: [] } }, { user_id: id("victoria"), access: { granted: MAINT, revoked: [] } }] },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  expect((await request.get("/api/maintenance/monitors")).status()).toBe(200);
  const victoria = await userFor(request, "VipClient");
  expect((await request.get("/api/maintenance/monitors", auth(victoria.token))).status(), "the owner is refused even when ticked").toBe(403);
});

test("monitor assignments: right level, no overlapping primaries, archived zones refused, history kept", async ({ request }) => {
  const [a, b] = workers;
  const assign = (data: object) => request.post("/api/maintenance/monitors", { data: { id: "00000000-0000-0000-0000-000000000000", ...data } });
  const garden = zone("Grand Garden");
  const rose = zone("Rose Garden & Gazebo");
  expect((await assign({ worker_id: a.id, area_id: rose, role: "ZoneMonitor", effective_from: today() })).status(), "zone monitor on a sub-zone").toBe(400);
  expect((await assign({ worker_id: a.id, area_id: garden, role: "SubZoneMonitor", effective_from: today() })).status(), "sub-zone monitor on a zone").toBe(400);
  expect((await assign({ worker_id: a.id, area_id: zone("Old Tool Shed"), role: "ZoneMonitor", effective_from: today() })).status(), "archived zone").toBe(400);

  const zm = await assign({ worker_id: a.id, area_id: garden, role: "ZoneMonitor", effective_from: today(), coverage: "Mon–Sat 07:00–16:00" });
  expect(zm.ok(), await zm.text()).toBeTruthy();
  const clash = await assign({ worker_id: b.id, area_id: garden, role: "ZoneMonitor", effective_from: plus(today(), 3) });
  expect(clash.status(), "a second zone monitor for the same days").toBe(409);
  expect((await assign({ worker_id: b.id, area_id: garden, role: "BackupMonitor", effective_from: today() })).ok(), "backups may overlap").toBeTruthy();
  expect((await assign({ worker_id: b.id, area_id: rose, role: "SubZoneMonitor", effective_from: today() })).ok()).toBeTruthy();

  const id = (await zm.json()).id;
  expect((await request.post(`/api/maintenance/monitors/${id}/end`, { data: { effective_to: today(), reason: " " } })).status(), "ending needs a reason").toBe(400);
  expect((await request.post(`/api/maintenance/monitors/${id}/end`, { data: { effective_to: today(), reason: "Moved to the villas" } })).ok()).toBeTruthy();
  const tomorrow = await (await request.get(`/api/maintenance/coverage?on=${plus(today(), 1)}`)).json();
  const gardenRow = tomorrow.find((c: { area_id: string }) => c.area_id === garden);
  expect(gardenRow.gap, "no zone monitor after the end date").toBe(true);
  expect(gardenRow.backups).toHaveLength(1);
  const history = await (await request.get("/api/maintenance/monitors")).json();
  expect(history.find((m: { id: string }) => m.id === id).ended_reason).toBe("Moved to the villas");
});

test("checklists are versioned: schedules need a published one, and one draft at a time", async ({ request }) => {
  const list = await (await request.get("/api/maintenance/templates")).json();
  expect(list).toHaveLength(1);
  expect(list[0]).toMatchObject({ form_code: "SM-F01", version: 1, status: "Draft" });
  const schedule = { id: "00000000-0000-0000-0000-000000000000", template_slug: "sm-f01-daily", area_id: zone("Rose Garden & Gazebo"), frequency: "Daily", due_time: "16:55", starts_on: today() };
  expect((await request.post("/api/maintenance/schedules", { data: schedule })).status(), "unpublished checklist").toBe(400);
  expect((await request.post(`/api/maintenance/templates/${list[0].id}/publish`)).ok()).toBeTruthy();
  const sched = await request.post("/api/maintenance/schedules", { data: schedule });
  expect(sched.ok(), await sched.text()).toBeTruthy();
  expect((await request.post("/api/maintenance/schedules", { data: { ...schedule, due_time: "25:00" } })).status()).toBe(400);
});

test("inspections are generated exactly once, with the checklist version in force", async ({ request }) => {
  const week = { from: today(), to: plus(today(), 6) };
  const first = await (await request.post("/api/maintenance/occurrences/generate", { data: week })).json();
  expect(first.created).toBe(7);
  const again = await (await request.post("/api/maintenance/occurrences/generate", { data: week })).json();
  expect(again.created, "generating the same week twice creates nothing").toBe(0);
  const occ = await (await request.get(`/api/maintenance/occurrences?from=${week.from}&to=${week.to}`)).json();
  expect(occ).toHaveLength(7);
  const subZoneMonitor = workers[1].id;
  expect(occ.every((o: { assignee_worker_id: string }) => o.assignee_worker_id === subZoneMonitor), "the sub-zone monitor on the day").toBe(true);

  // A new published version applies going forward only.
  const v1 = (await (await request.get("/api/maintenance/templates")).json())[0];
  const draft = await request.post("/api/maintenance/templates", { data: { slug: v1.slug, form_code: v1.form_code, name: v1.name, items: [...v1.items, { key: "", label: "Pool fence latch" }] } });
  expect(draft.ok(), await draft.text()).toBeTruthy();
  expect((await request.post("/api/maintenance/templates", { data: { slug: v1.slug, form_code: v1.form_code, name: v1.name, items: v1.items } })).status(), "one draft at a time").toBe(409);
  const v2 = await draft.json();
  expect((await request.post(`/api/maintenance/templates/${v2.id}/publish`)).ok()).toBeTruthy();
  await request.post("/api/maintenance/occurrences/generate", { data: { from: plus(today(), 7), to: plus(today(), 8) } });
  const later = await (await request.get(`/api/maintenance/occurrences?from=${today()}&to=${plus(today(), 8)}`)).json();
  expect(later.filter((o: { template_id: string }) => o.template_id === v1.id)).toHaveLength(7);
  expect(later.filter((o: { template_id: string }) => o.template_id === v2.id)).toHaveLength(2);
});

test("the form register: unique serials, never reused; reprint, return, void and missing are recorded", async ({ request }) => {
  const occ = await (await request.get(`/api/maintenance/occurrences?from=${today()}&to=${plus(today(), 2)}`)).json();
  const issued = await (await request.post("/api/maintenance/forms/issue", { data: { occurrence_ids: [occ[0].id, occ[1].id] } })).json();
  const year = new Date().getFullYear();
  expect(issued.map((p: { form: { serial: string } }) => p.form.serial)).toEqual([`SM-F01-${year}-000001`, `SM-F01-${year}-000002`]);
  expect((await request.post("/api/maintenance/forms/issue", { data: { occurrence_ids: [occ[0].id] } })).status(), "one live form per inspection").toBe(409);

  const [f1, f2] = issued.map((p: { form: { id: string } }) => p.form.id);
  expect((await request.post(`/api/maintenance/forms/${f1}/void`, { data: { reason: "" } })).status()).toBe(400);
  expect((await request.post(`/api/maintenance/forms/${f1}/void`, { data: { reason: "Printed for the wrong zone" } })).ok()).toBeTruthy();
  const reissued = await (await request.post("/api/maintenance/forms/issue", { data: { occurrence_ids: [occ[0].id] } })).json();
  expect(reissued[0].form.serial, "the void serial is never reused").toBe(`SM-F01-${year}-000003`);

  const reprint = await (await request.post(`/api/maintenance/forms/${f2}/reprint`, { data: { reason: "Original got wet" } })).json();
  expect(reprint.form.print_count).toBe(2);
  expect((await request.post(`/api/maintenance/forms/${f2}/return`, { data: { received_by: "" } })).status()).toBe(400);
  expect((await request.post(`/api/maintenance/forms/${f2}/return`, { data: { received_by: "Office clerk" } })).ok()).toBeTruthy();
  const f3 = reissued[0].form.id;
  expect((await request.post(`/api/maintenance/forms/${f3}/missing`, { data: { reason: "Not with the zone monitor" } })).ok()).toBeTruthy();

  const forms = await (await request.get("/api/maintenance/forms")).json();
  const status = (id: string) => forms.find((f: { id: string }) => f.id === id).status;
  expect([status(f1), status(f2), status(f3)]).toEqual(["Void", "Returned", "Missing"]);
  const events = await (await request.get(`/api/maintenance/forms/${f2}/events`)).json();
  expect(events.map((e: { kind: string }) => e.kind)).toEqual(["issued", "reprinted", "returned"]);
  const after = await (await request.get(`/api/maintenance/occurrences?from=${today()}&to=${plus(today(), 2)}`)).json();
  expect(after.find((o: { id: string }) => o.id === occ[1].id).status).toBe("Returned");
  expect(after.find((o: { id: string }) => o.id === occ[0].id).status).toBe("Missing");
});

test("Site Monitors see only their zones", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const id = await userIds(request);
  expect((await request.put("/api/access", { data: { changes: [{ user_id: id("jun"), access: { granted: ["ViewMaintenance"], revoked: [] } }] } })).ok()).toBeTruthy();
  const users = await (await request.get("/api/users")).json();
  const mine: string[] = users.find((u: { username: string }) => u.username === "jun").assigned_area_ids;
  const inMine = (start: string) => {
    let cur: string | null = start;
    while (cur) {
      if (mine.includes(cur)) return true;
      const next: string | null = areas.find((a) => a.id === cur)?.parent_id ?? null;
      cur = next;
    }
    return false;
  };
  const forms = await (await request.get("/api/maintenance/forms", auth(jun.token))).json();
  expect(forms.every((f: { area_id: string }) => inMine(f.area_id))).toBe(true);
  expect(forms.length, "the three forms are in the Rose Garden").toBe(inMine(zone("Rose Garden & Gazebo")) ? 3 : 0);
  expect((await request.post("/api/maintenance/occurrences/generate", { ...auth(jun.token), data: {} })).status(), "viewing is not issuing").toBe(403);
});

test("the pages: sidebar entries, coverage, the register and the printed SM-F01", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/forms");
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  const sidebar = page.getByTestId("sidebar");
  await expect(sidebar).toContainText("Monitor assignments");
  await expect(sidebar).toContainText("Paper forms");
  await page.getByTestId("mf-tab-Register").click();
  const row = page.getByTestId("form-row").filter({ hasText: "000002" });
  await expect(row).toHaveAttribute("data-status", "Returned");
  await row.getByTestId("form-print").click();
  const frame = page.frameLocator("[data-testid=maint-print-frame]");
  await expect(frame.getByText(/SM-F01-\d{4}-000002/).first()).toBeVisible();
  await expect(frame.getByText("Maayos").first()).toBeVisible();
  await expect(frame.getByText("Pool fence latch")).toHaveCount(0); // printed with its own version (v1)
  await page.getByRole("button", { name: "Close" }).first().click();

  await page.goto("/maintenance/monitors");
  await expect(page.getByTestId("coverage")).toBeVisible();
  await expect(page.getByTestId("coverage-row").first()).toBeVisible();
  await expect(page.getByTestId("monitor-row").first()).toBeVisible();
});
