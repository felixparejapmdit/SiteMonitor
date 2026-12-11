/** Phase08: General classification, isolated category reads, named turnovers
 * (D-53, D-55), authorized P1 acknowledgement, the reports permission, the
 * Office Staff limits (D-01, D-56) and zone authority (D-52). */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, User, expect, resetDatabase, signIn, test, userFor, workItemByTitle } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const NIL = "00000000-0000-0000-0000-000000000000";
let office: APIRequestContext;
let officeAdmin: User;
let ana: User;
let jun: User;
let reviewer: User;
let staff: User;
let area: string;
let elsewhere: string;
const auth = (u: User) => ({ headers: { authorization: `Bearer ${u.token}` } });
const ackPath = (id: string) => `/api/maintenance/turnovers/${id}/acknowledge`;
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();
const today = () => {
  const d = new Date();
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const grant = async (id: string, granted: string[], revoked: string[] = []) => {
  const r = await office.put("/api/access", { data: { changes: [{ user_id: id, access: { granted, revoked } }] } });
  expect(r.ok(), await r.text()).toBeTruthy();
};
async function ok(p: ReturnType<APIRequestContext["get"]>) {
  const r = await p;
  expect(r.ok(), await r.text()).toBeTruthy();
  if (r.status() === 204) return undefined;
  return r.json();
}
/** Creates an account as the office does, then signs it in after its first password change. */
async function account(username: string, name: string, role: string, areas: string[]): Promise<User> {
  const first = "maintenance-first-2026";
  const own = `${username} own 2026`;
  const made = await ok(office.post("/api/users", { data: { name, username, role, phone: "", assigned_area_ids: areas, is_active: true, initial_password: first } }));
  const signed = await signIn(username, first);
  const change = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${signed.token}` } });
  await ok(change.post("/api/auth/password", { data: { current_password: first, new_password: own } }));
  await change.dispose();
  const user = await signIn(username, own);
  expect(user.id).toBe(made.id);
  return user;
}

test.beforeAll(async () => {
  resetDatabase();
  officeAdmin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${officeAdmin.token}` } });
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  await ok(office.post("/api/settings/sample-data", { data: CONFIRM.sampleData }));
  ana = await userFor(office, "SiteMonitor", "Ana");
  jun = await userFor(office, "SiteMonitor", "Jun");
  area = ana.assigned_area_ids[0];
  elsewhere = jun.assigned_area_ids[0];
  await grant(ana.id, ["ViewMaintenance", "ManageIncidents"]);
  await grant(jun.id, ["ViewMaintenance", "ManageIncidents"]);
  // The Office Admin role default has no maintenance permission (shared/src/access.rs), so this account gets the grants it acts with.
  await grant(officeAdmin.id, ["ViewMaintenance", "ManageIncidents", "ManageIssues", "EncodeInspections", "AssignMonitors"]);
  reviewer = await account("maintenance.reviewer", "Maintenance Reviewer", "OfficeAdmin", []);
});

test.afterAll(async () => {
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: false } }));
  await office.dispose();
});

test("old maintenance URLs mean General; Residential and unknown categories never return General data", async () => {
  for (const path of ["concerns", "forms", "work-orders", "assets", "incidents", "turnovers", "snapshots"]) {
    const old = await office.get(`/api/maintenance/${path}`);
    const general = await office.get(`/api/maintenance/${path}?category=General`);
    expect(old.ok(), `${path}: ${await old.text()}`).toBeTruthy();
    expect(general.ok(), `${path}: ${await general.text()}`).toBeTruthy();
    expect(await general.json()).toEqual(await old.json());
    expect((await office.get(`/api/maintenance/${path}?category=Residential`)).status()).toBe(403);
    expect((await office.get(`/api/maintenance/${path}?category=Unknown`)).status()).toBe(400);
  }
  expect((await office.post("/api/maintenance/concerns?category=Residential", { data: { area_id: area, title: "Must never be saved", priority: "P3" } })).status()).toBe(403);
  expect(JSON.stringify(await ok(office.get("/api/maintenance/concerns")))).not.toContain("Must never be saved");
});

test("legacy repairs enter category review; only an explicit office decision classifies them", async () => {
  const repair = await workItemByTitle(office, "Elevator 2 Repair");
  await ok(office.post("/api/workspaces/classify", { data: { table_name: "work_items", record_id: repair.id, domain: "Maintenance", reason: "Maintenance contractor repair" } }));
  const reviews = await ok(office.get("/api/maintenance/category-reviews"));
  expect(reviews.find((r: { record_id: string }) => r.record_id === repair.id)).toMatchObject({ table_name: "work_items", title: "Elevator 2 Repair" });
  expect(reviews.map((r: { title: string }) => r.title)).not.toContain("Swimming Pool Cleanup");
  const path = `/api/maintenance/category-reviews/work_items/${repair.id}`;
  expect((await office.get("/api/maintenance/category-reviews", auth(ana))).status()).toBe(403);
  expect((await office.post(path, { data: { category: "General", reason: " " } })).status()).toBe(400);
  expect((await office.post(path, { data: { category: "Residential", reason: "Do not guess an import" } })).status()).toBe(400);
  const body = { category: "General", reason: "Confirmed against the General Maintenance contract" };
  expect((await office.post(path, { ...auth(ana), data: body })).status()).toBe(403);
  await ok(office.post(path, { data: body }));
  expect((await ok(office.get("/api/maintenance/category-reviews"))).some((r: { record_id: string }) => r.record_id === repair.id)).toBe(false);
  expect((await office.post(path, { data: body })).status()).toBe(409);
});

test("a name-only turnover waits for a designation; a named turnover keeps the typed name and only that account acknowledges", async () => {
  const incident = async (zone: string, title: string) => (await ok(office.post("/api/maintenance/incidents", { data: { area_id: zone, occurred_at: new Date(Date.now() - 60_000).toISOString(), priority: "P2", reporter_name: "Test duty", description: title } }))).incident;
  const here = await incident(area, "Own zone open incident");
  const there = await incident(elsewhere, "Other zone incident");
  const typed = { area_id: area, outgoing_name: "Night duty", pending_actions: "Own zone actions" };

  // D-53: a typed name alone is accepted, and nobody can acknowledge it until the office designates an account.
  const legacy = await ok(office.post("/api/maintenance/turnovers", { data: { ...typed, incoming_name: "Typed duty name" } }));
  expect(legacy.incoming_name).toBe("Typed duty name");
  expect(legacy.incoming_user_id).toBeNull();
  expect((await office.post(ackPath(legacy.id), auth(ana))).status()).toBe(403);
  expect((await office.post(ackPath(legacy.id))).status()).toBe(403);

  const data = { ...typed, incoming_name: "Untrusted typed identity", incoming_user_id: ana.id };
  expect((await office.post("/api/maintenance/turnovers", { data: { ...data, incoming_user_id: jun.id } })).status(), "an account outside the zone").toBe(400);
  const t = await ok(office.post("/api/maintenance/turnovers", { data }));
  expect(t.incoming_name, "the typed name is kept as written").toBe("Untrusted typed identity");
  expect(t.incoming_user_id).toBe(ana.id);
  expect(t.open_incidents).toContain(here.id);
  expect(t.open_incidents).not.toContain(there.id);

  // D-55: the picker lists the requesting admin, as the server accepts them.
  const people = await ok(office.get(`/api/maintenance/turnover-people?area_id=${area}`));
  expect(people.some((p: { id: string }) => p.id === ana.id)).toBe(true);
  expect(people.some((p: { id: string }) => p.id === officeAdmin.id), "the requesting admin is eligible").toBe(true);
  expect(people.every((p: object) => Object.keys(p).sort().join() === "id,name")).toBe(true);

  expect((await ok(office.get("/api/maintenance/turnovers", auth(jun)))).some((x: { id: string }) => x.id === t.id)).toBe(false);
  expect((await office.post(ackPath(t.id), auth(jun))).status()).toBe(404);
  await grant(reviewer.id, ["ViewMaintenance", "ManageIncidents"]);
  expect((await office.post(ackPath(t.id), auth(reviewer))).status(), "an office account that is not the named one").toBe(403);
  expect((await office.post(ackPath(t.id))).status(), "the writer").toBe(403);
  const ackd = await ok(office.post(ackPath(t.id), auth(ana)));
  expect(ackd.acknowledged_by).toBe(ana.id);
  expect((await office.post(ackPath(t.id), auth(ana))).status()).toBe(409);
});

test("the office re-designates a turnover whose named account was deactivated", async () => {
  const monitor = await account("maintenance.monitor", "Maintenance Monitor", "SiteMonitor", [area]);
  await grant(monitor.id, ["ManageIncidents"]);
  const t = await ok(office.post("/api/maintenance/turnovers", { data: { area_id: area, outgoing_name: "Day duty", incoming_name: "Night monitor", incoming_user_id: monitor.id, pending_actions: "" } }));
  await ok(office.put(`/api/users/${monitor.id}`, { data: { name: monitor.name, role: "SiteMonitor", phone: "", username: monitor.username, assigned_area_ids: [area], is_active: false } }));

  const designate = `/api/maintenance/turnovers/${t.id}/incoming`;
  expect((await office.post(designate, { data: { incoming_user_id: ana.id, reason: " " } })).status(), "a reason is required").toBe(400);
  expect((await office.post(designate, { ...auth(ana), data: { incoming_user_id: ana.id, reason: "Office re-designation" } })).status(), "only the office designates").toBe(403);
  const moved = await ok(office.post(designate, { data: { incoming_user_id: ana.id, reason: "Night monitor account deactivated" } }));
  expect(moved.incoming_user_id).toBe(ana.id);
  expect(moved.incoming_name, "the typed name stays").toBe("Night monitor");
  const acked = await ok(office.post(ackPath(t.id), auth(ana)));
  expect(acked.acknowledged_by).toBe(ana.id);
});

test("P1 actions need management grants and estate-wide reports need ViewMaintenance", async () => {
  await grant(reviewer.id, ["EncodeInspections"], ["ManageIncidents"]);
  expect((await office.get("/api/maintenance/snapshots", auth(reviewer))).status()).toBe(403);
  expect((await office.post("/api/maintenance/alerts/sweep", auth(reviewer))).status()).toBe(403);
  await grant(reviewer.id, ["ViewMaintenance", "ViewIncidents"]);
  expect((await office.get("/api/maintenance/snapshots", auth(reviewer))).ok()).toBeTruthy();
  expect((await office.post("/api/maintenance/alerts/sweep", auth(ana))).status()).toBe(403);
  await ok(office.post("/api/maintenance/concerns", { data: { area_id: area, title: "P1 management check", priority: "P1", reporter_name: "Test duty" } }));
  // Open for more than 12 hours: only then does the sweep raise an OpenIncident alert.
  const incident = (await ok(office.post("/api/maintenance/incidents", { data: { area_id: area, occurred_at: hoursAgo(13), priority: "P1", reporter_name: "Test duty", description: "P1 incident acknowledgement check" } }))).incident;
  await ok(office.post("/api/maintenance/alerts/sweep"));
  const alerts = await ok(office.get("/api/maintenance/alerts"));
  const concern = alerts.find((a: { rule: string; priority: string }) => a.rule === "UnacknowledgedConcern" && a.priority === "P1");
  const event = alerts.find((a: { rule: string; record_id: string }) => a.rule === "OpenIncident" && a.record_id === incident.id);
  expect(concern).toBeTruthy();
  expect(event).toBeTruthy();
  expect((await office.post(`/api/maintenance/alerts/${concern.id}/ack`, auth(ana))).status()).toBe(403);
  expect((await office.post(`/api/maintenance/alerts/${event.id}/ack`, auth(reviewer))).status()).toBe(403);
  // /api/access replaces the grants: add ManageIssues to the incident grants from beforeAll.
  await grant(ana.id, ["ViewMaintenance", "ManageIncidents", "ManageIssues"]);
  expect((await office.post(`/api/maintenance/alerts/${concern.id}/ack`, auth(ana))).ok()).toBeTruthy();
  expect((await office.post(`/api/maintenance/alerts/${event.id}/ack`, auth(ana))).ok()).toBeTruthy();
});

test("Office Staff with maintenance grants: no estate-wide reports, snapshots or sweep, and a zone for every turnover", async () => {
  staff = await account("maintenance.staff", "Maintenance Staff", "OfficeStaff", [area]);
  await grant(staff.id, ["AccessMaintenance", "ViewMaintenance", "ManageIncidents"]);
  const snap = await ok(office.post("/api/maintenance/snapshots", { data: { kind: "Weekly", reason: "Staff limits check" } }));
  expect((await office.get("/api/maintenance/snapshots", auth(staff))).status()).toBe(403);
  expect((await office.post("/api/maintenance/snapshots", { ...auth(staff), data: { kind: "Weekly", reason: "Staff check" } })).status()).toBe(403);
  expect((await office.get(`/api/maintenance/snapshots/${snap.id}`, auth(staff))).status()).toBe(403);
  expect((await office.get(`/api/maintenance/snapshots/${snap.id}/csv`, auth(staff))).status()).toBe(403);
  expect((await office.post("/api/maintenance/alerts/sweep", auth(staff))).status()).toBe(403);
  expect((await office.post("/api/maintenance/turnovers", { ...auth(staff), data: { outgoing_name: "Day duty", incoming_name: "Night duty", pending_actions: "" } })).status(), "a zone is chosen").toBe(400);
});

test("a dated monitor assignment outside the account's zones opens nothing", async () => {
  const worker = (await ok(office.get("/api/workers")))[0];
  await ok(office.post("/api/maintenance/monitors", { data: { id: NIL, worker_id: worker.id, area_id: elsewhere, role: "BackupMonitor", effective_from: today(), coverage: "Mon–Sat 07:00–16:00" } }));
  await ok(office.post("/api/maintenance/concerns", { data: { area_id: elsewhere, title: "Elsewhere monitor check", priority: "P3", reporter_name: "Test duty" } }));
  // EncodeInspections passes the permission check, so the 403 below can only be the zone refusal (D-52).
  await grant(ana.id, ["ManageIssues", "EncodeInspections"]);
  expect((await office.post("/api/maintenance/concerns", { ...auth(ana), data: { area_id: elsewhere, title: "Ana in another zone", priority: "P3", reporter_name: "Test duty" } })).status()).toBe(403);
  expect(JSON.stringify(await ok(office.get("/api/maintenance/concerns", auth(ana))))).not.toContain("Elsewhere monitor check");
});
