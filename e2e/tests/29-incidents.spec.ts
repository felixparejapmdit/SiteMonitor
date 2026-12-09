/**
 * Phase 5: night incidents (SM-F07) linked to the Overnight Duty roster, and
 * the morning turnover (SM-F12). Nights cross midnight; the roster is a
 * snapshot; times follow each other and corrections need a note; incident
 * records are restricted to the incident permissions.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
/** A local wall-clock time `days` from today, as an ISO instant. */
const localAt = (days: number, h: number, m = 0) => {
  const d = new Date();
  d.setDate(d.getDate() + days);
  d.setHours(h, m, 0, 0);
  return d.toISOString();
};
const ymd = (days: number) => {
  const d = new Date();
  d.setDate(d.getDate() + days);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

let area = "";
let worker = "";
let late = { id: "", version: 0 };
let open = { id: "", number: "" };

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
        { user_id: id("marco"), access: { granted: ["ViewMaintenance", "ManageIncidents", "ManageIssues"], revoked: [] } },
        { user_id: id("ana"), access: { granted: ["ViewMaintenance", "ManageIncidents"], revoked: [] } },
        { user_id: id("jun"), access: { granted: ["ViewMaintenance"], revoked: [] } },
      ],
    },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  area = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  worker = (await (await ctx.get("/api/workers")).json())[0].id;
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

const incident = (occurred_at: string, extra: object = {}) => ({ data: { occurred_at, area_id: area, description: "Burst pipe in the pantry", priority: "P1", reporter_name: "Night guard", category: "Water leak", ...extra } });

test("an incident belongs to the duty night it happened in, with who was rostered", async ({ request }) => {
  expect((await request.post("/api/maintenance/incidents", incident(localAt(1, 2)))).status(), "not in the future").toBe(400);
  expect((await request.post("/api/maintenance/incidents", incident(localAt(-1, 23), { description: " " }))).status()).toBe(400);
  expect((await request.post("/api/maintenance/incidents", incident(localAt(-1, 23), { priority: null }))).status()).toBe(400);

  const evening = await request.post("/api/maintenance/incidents", incident(localAt(-1, 23, 30)));
  expect(evening.ok(), await evening.text()).toBeTruthy();
  const e = (await evening.json()).incident;
  late = { id: e.id, version: e.version };
  expect(e.number).toMatch(/^INC-\d{4}-\d{6}$/);
  expect(e).toMatchObject({ duty_date: ymd(-1), outside_duty_hours: false, status: "Open" });
  const roster = await (await request.get(`/api/maintenance/duty/roster?night=${ymd(-1)}`)).json();
  expect(roster.slots.length).toBeGreaterThan(0);
  expect(e.on_duty.map((s: { a_number: string }) => s.a_number), "the roster for that night, kept with the incident").toEqual(roster.slots.map((s: { a_number: string }) => s.a_number));
  expect(e.on_duty.every((s: { name: string }) => s.name.length > 0), "rostered numbers resolve to Personnel").toBeTruthy();

  const early = await (await request.post("/api/maintenance/incidents", incident(localAt(-1, 2, 15), { priority: "P2", form_serial: "SM-F07-0001" }))).json();
  expect(early.incident.duty_date, "02:15 belongs to the previous evening's duty").toBe(ymd(-2));
  open = { id: early.incident.id, number: early.incident.number };
  expect((await request.post("/api/maintenance/incidents", incident(localAt(-1, 3), { form_serial: "sm-f07-0001" }))).status(), "a paper form is recorded once").toBe(409);
  const afternoon = await (await request.post("/api/maintenance/incidents", incident(localAt(-1, 15), { priority: "P3" }))).json();
  expect(afternoon.incident, "before the first shift starts").toMatchObject({ duty_date: ymd(-1), outside_duty_hours: true });

  const jun = await userFor(request, "SiteMonitor", "Jun");
  expect((await request.get("/api/maintenance/incidents", auth(jun.token))).status(), "maintenance viewers don't see incidents").toBe(403);
  const victoria = await userFor(request, "VipClient");
  expect((await request.get("/api/maintenance/incidents", auth(victoria.token))).status()).toBe(403);
  const ana = await userFor(request, "SiteMonitor", "Ana");
  expect((await (await request.get("/api/maintenance/incidents", auth(ana.token))).json()).length).toBe(3);
});

test("the timeline: times follow each other, corrections need a note, closed stays closed", async ({ request }) => {
  const upd = async (body: object) => request.post(`/api/maintenance/incidents/${late.id}/update`, { data: { version: late.version, ...body } });
  const keep = async (r: Awaited<ReturnType<typeof upd>>) => {
    expect(r.ok(), await r.text()).toBeTruthy();
    const f = await r.json();
    late.version = f.incident.version;
    return f;
  };
  expect((await upd({ dispatched_at: localAt(-1, 23, 0) })).status(), "dispatch before it happened").toBe(400);
  expect((await upd({ status: "Responding" })).status(), "responding needs a dispatch time").toBe(400);
  expect((await upd({ arrived_at: localAt(-1, 23, 40) })).status(), "arrival needs a dispatch").toBe(400);
  await keep(await upd({ dispatched_at: localAt(-1, 23, 35), status: "Responding", responders: [worker] }));
  expect((await upd({ arrived_at: localAt(-1, 23, 33) })).status(), "arrival before dispatch").toBe(400);
  await keep(await upd({ arrived_at: localAt(-1, 23, 45), acknowledged_at: localAt(-1, 23, 36), external_contact: "Water utility hotline" }));
  expect((await upd({ dispatched_at: localAt(-1, 23, 34) })).status(), "correcting a recorded time needs a note").toBe(400);
  await keep(await upd({ dispatched_at: localAt(-1, 23, 34), note: "Guard's log shows 23:34" }));
  expect((await upd({ status: "Mitigated", mitigated_at: localAt(-1, 23, 55) })).status(), "how it was made safe").toBe(400);
  await keep(await upd({ status: "Mitigated", mitigated_at: localAt(-1, 23, 55), mitigation: "Main valve closed" }));
  expect((await upd({ status: "Closed", closed_at: localAt(0, -18) })).status()).toBe(400);
  const closed = await keep(await upd({ status: "Closed", closed_at: localAt(-1, 23, 59), handover_notes: "Plumber booked for 08:00" }));
  expect(closed.incident.status).toBe("Closed");
  expect(closed.responders).toEqual([worker]);
  expect(closed.events.map((e: { kind: string }) => e.kind)).toEqual(["recorded", "status", "update", "update", "status", "status"]);
  expect(closed.events.find((e: { note: string }) => e.note === "Guard's log shows 23:34")).toBeTruthy();
  expect((await upd({ actions: "more" })).status(), "closed incidents don't change").toBe(400);
});

test("an incident opens one linked concern; the turnover lists open incidents and the incoming duty acknowledges it", async ({ request }) => {
  const repair = { data: { title: "Pantry pipe repair", description: "Replace the burst section under the sink" } };
  expect((await request.post(`/api/maintenance/incidents/${open.id}/concern`, { data: { title: "", description: "" } })).status(), "the repair is described").toBe(400);
  const made = await request.post(`/api/maintenance/incidents/${open.id}/concern`, repair);
  expect(made.ok(), await made.text()).toBeTruthy();
  const issue = (await made.json()).incident.issue_id;
  const concern = await (await request.get(`/api/maintenance/concerns/${issue}`)).json();
  expect(concern.concern.title.startsWith(open.number)).toBeTruthy();
  expect(JSON.stringify(concern), "the restricted incident narrative stays on the incident").not.toContain("Burst pipe in the pantry");
  expect((await request.post(`/api/maintenance/incidents/${open.id}/concern`, repair)).status()).toBe(409);

  expect((await request.post("/api/maintenance/turnovers", { data: { outgoing_name: "", incoming_name: "Day duty" } })).status()).toBe(400);
  const ana = await userFor(request, "SiteMonitor", "Ana");
  const t = await (await request.post("/api/maintenance/turnovers", { data: { area_id: area, outgoing_name: "Night duty", incoming_user_id: ana.id, pending_actions: "Plumber at 08:00" } })).json();
  expect(t.open_incidents, "every incident still open is handed over").toContain(open.id);
  expect(t.open_incidents, "closed ones are not").not.toContain(late.id);
  expect((await request.post(`/api/maintenance/turnovers/${t.id}/acknowledge`)).status(), "not by the writer").toBe(403);
  const ack = await request.post(`/api/maintenance/turnovers/${t.id}/acknowledge`, auth(ana.token));
  expect(ack.ok(), await ack.text()).toBeTruthy();
  expect((await request.post(`/api/maintenance/turnovers/${t.id}/acknowledge`, auth(ana.token))).status()).toBe(409);
});

test("the Emergency response page: incidents, the record, SM-F07 and tonight's roster", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/emergency");
  await expect(page.getByRole("link", { name: "Emergency response" })).toBeVisible();
  await expect(page.getByTestId("inc-row")).toHaveCount(3);
  await page.getByTestId("inc-row").filter({ hasText: "P3" }).getByTestId("inc-open").click();
  const detail = page.getByTestId("inc-detail");
  await expect(detail.getByTestId("inc-roster")).toContainText("outside rostered hours");
  await detail.getByTestId("inc-set-dispatched_at").click();
  await expect(detail).toHaveAttribute("data-status", "Responding");
  await detail.getByTestId("inc-print").click();
  await expect(page.frameLocator("[data-testid=maint-print-frame]").getByText("Night Incident")).toBeVisible();
  await page.getByRole("dialog", { name: "Print preview" }).getByRole("button", { name: "Close" }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Close" }).first().click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByTestId("er-tab-Turnover").click();
  await expect(page.getByTestId("to-row")).toHaveCount(1);
});
