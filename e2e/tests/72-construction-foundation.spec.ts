/**
 * Phase 26 / B1: the construction progress foundation, through the API, on the guarded sample database.
 * - Legacy projects keep working: older clients save without a version; a save from an older copy is refused (409).
 * - Every phase has one milestone activity; finishing a phase the old way shows the same percentage in the plan.
 * - Plans, teams, templates and the audit trail are reached only with the Construction progress grants, the project's
 *   workspace and zone, and (once a project has a team) a role on it. The owner gets none of them yet (D9).
 * Helpers follow 62-financial-links.spec.ts (copied: that file exports none).
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "construction passphrase 2026";
const ALL = [
  "ViewConstructionProgress", "RecordDailyProgress", "VerifyAccomplishments", "PublishProgressReports", "ManageConstructionSchedule",
  "ManageMaterials", "ManageStock", "ApproveVariations", "ViewProgressAudit",
];

let office: APIRequestContext;
let admin: User, manager: User, reader: User, member: User, vip: User;
let area: string, personnel: unknown;
let project: { id: string; version: number };
let phases: { id: string; phase_name: string; weight_percentage: number }[];

async function call(u: User, method: "GET" | "POST" | "PUT" | "DELETE", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

async function grant(u: User, granted: string[], revoked: string[] = []) {
  const r = await office.put("/api/access", { data: { changes: [{ user_id: u.id, access: { granted, revoked } }] } });
  expect(r.ok(), await r.text()).toBeTruthy();
}

async function account(username: string, role: string, assigned_area_ids: string[] = []): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids, is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

const keep = () => phases.map((p) => ({ id: p.id, phase_name: p.phase_name, weight_percentage: p.weight_percentage }));

const form = (o: Record<string, unknown> = {}) => ({
  domain: "Construction", area_id: area, stream: "CapitalProject", title: "B1 slab", description: "Synthetic", status: "Planning",
  target_deadline: new Date(Date.now() + 30 * 86_400_000).toISOString(), personnel,
  phases: [{ id: null, phase_name: "Excavation", weight_percentage: 40 }, { id: null, phase_name: "Concrete", weight_percentage: 60 }],
  ...o,
});

const activity = (phase_id: string, o: Record<string, unknown> = {}) => ({
  phase_id, code: "C-1", name: "Pour slab", unit: "m³", method: "Quantity", planned: 1_200_000, weight_e4: 50_000, ...o,
});

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  manager = await account("cp72.manager", "OfficeAdmin");
  reader = await account("cp72.reader", "OfficeStaff", [area]);
  member = await account("cp72.member", "OfficeStaff", [area]);
  vip = await userFor(office, "VipClient");
  await grant(manager, ALL);
  await grant(reader, ["AccessConstruction", "ViewConstructionProgress"]);
  await grant(member, ["AccessConstruction", "ViewConstructionProgress"]);
  [manager, reader, member] = await Promise.all([manager, reader, member].map((u) => signIn(u.username, OWN)));
});

test("legacy projects keep saving, and a save from an older copy is refused", async () => {
  const made = await office.post("/api/work-items", { data: form() });
  expect(made.ok(), await made.text()).toBeTruthy();
  project = await made.json();
  expect(project.version).toBe(1);
  expect((project as unknown as { category: string }).category).toBe("Construction");
  phases = (await (await office.get(`/api/work-items/${project.id}`)).json()).phases;

  const old = await office.put(`/api/work-items/${project.id}`, { data: form({ title: "B1 slab (no version)", phases: keep() }) });
  expect(old.status(), "an older client without a version still saves").toBe(200);
  const now = await old.json();
  expect(now.version).toBe(2);

  const stale = await office.put(`/api/work-items/${project.id}`, { data: form({ title: "Stale", version: 1, phases: keep() }) });
  expect(stale.status(), await stale.text()).toBe(409);
  const fresh = await office.put(`/api/work-items/${project.id}`, { data: form({ title: "B1 slab", version: now.version, category: "Renovation", phases: keep() }) });
  expect(fresh.status(), await fresh.text()).toBe(200);
  project = await fresh.json();
  expect(project.version).toBe(3);
  expect((project as unknown as { category: string }).category).toBe("Renovation");

  const repair = await office.post("/api/work-items", { data: form({ stream: "ReactiveRepair", phases: [], category: "Renovation" }) });
  expect(repair.status(), "only construction projects have a category").toBe(400);
});

test("every phase has its milestone, and finishing a phase shows the same percentage", async () => {
  const plan = await call(manager, "GET", `/api/construction/projects/${project.id}/activities`);
  expect(plan.status, plan.text).toBe(200);
  const p = plan.json();
  expect(p.mode).toBe("Phases");
  expect(p.phases.map((x: { activities: unknown[] }) => x.activities.length)).toEqual([1, 1]);
  expect(p.phases[0].activities[0]).toMatchObject({ source: "Phase", method: "Milestone", name: "Excavation" });
  expect(p.phases[0].activities[0].code).toMatch(/^PH-/);

  const done = await office.post(`/api/phases/${phases[0].id}/complete`, { data: {} });
  expect(done.ok(), await done.text()).toBeTruthy();
  expect((await done.json()).item.calculated_progress).toBe(40);
  const after = (await call(manager, "GET", `/api/construction/projects/${project.id}/activities`)).json();
  expect(after.progress).toEqual({ physical_e4: 400_000, verified_e4: 400_000, accepted_e4: 0 });
  expect(after.phases[0].activities[0].verified).toBe(10_000);
});

test("activities: checked, versioned, archived with a reason, and logged", async () => {
  const phase = phases[1].id;
  const add = (o: Record<string, unknown>) => call(manager, "POST", `/api/construction/projects/${project.id}/activities`, activity(phase, o));
  const made = await add({});
  expect(made.status, made.text).toBe(200);
  const a = made.json();
  expect(a).toMatchObject({ code: "C-1", source: "Plan", planned: 1_200_000, version: 1 });
  expect((await add({ code: "c-1" })).status, "codes are unique, ignoring case").toBe(400);
  expect((await add({ code: "PH-1" })).status, "PH- is kept for milestones").toBe(400);
  expect((await add({ code: "C-2", planned: 0 })).status).toBe(400);
  expect((await add({ code: "C-3", phase_id: "00000000-0000-0000-0000-000000000000" })).status, "a phase outside this project").toBe(400);

  const edit = (o: Record<string, unknown>) => call(manager, "PUT", `/api/construction/activities/${a.id}`, activity(phase, o));
  const edited = await edit({ name: "Pour slab (east)", version: 1 });
  expect(edited.status, edited.text).toBe(200);
  expect(edited.json().version).toBe(2);
  expect((await edit({ name: "Stale", version: 1 })).status).toBe(409);
  expect((await edit({ name: "No version" })).status).toBe(400);

  expect((await call(manager, "POST", `/api/construction/activities/${a.id}/archive`, { version: 2, reason: " " })).status, "a reason is needed").toBe(400);
  const archived = await call(manager, "POST", `/api/construction/activities/${a.id}/archive`, { version: 2, reason: "Merged into C-4" });
  expect(archived.status, archived.text).toBe(200);
  expect(archived.json().archived).toBe(true);

  // The milestone only takes a new weight; its name and code keep following the phase.
  const milestone = (await call(manager, "GET", `/api/construction/projects/${project.id}/activities`)).json().phases[1].activities.find((x: { source: string }) => x.source === "Phase");
  const w = await call(manager, "PUT", `/api/construction/activities/${milestone.id}`, activity(phase, { code: "X-1", name: "Renamed", method: "Milestone", weight_e4: 20_000, version: milestone.version }));
  expect(w.status, w.text).toBe(200);
  expect(w.json()).toMatchObject({ name: "Concrete", code: milestone.code, weight_e4: 20_000 });

  const trail = await call(manager, "GET", `/api/construction/projects/${project.id}/audit`);
  expect(trail.status, trail.text).toBe(200);
  const actions = trail.json().map((e: { action: string; reason: string }) => `${e.action}${e.reason ? `: ${e.reason}` : ""}`);
  expect(actions).toEqual(expect.arrayContaining(["created", "changed", "archived: Merged into C-4"]));
  // On Phases mode the percentage is still the legacy one.
  expect((await (await office.get(`/api/work-items/${project.id}`)).json()).item.calculated_progress).toBe(40);
});

test("teams, grants and the owner decide who reaches a plan", async () => {
  const plan = (u: User) => call(u, "GET", `/api/construction/projects/${project.id}/activities`);
  const team = `/api/construction/projects/${project.id}/members`;
  expect((await plan(reader)).status, "no team yet: workspace and zone decide reading").toBe(200);
  expect((await call(reader, "GET", `/api/construction/projects/${project.id}/audit`)).status, "the audit trail needs its own grant").toBe(403);
  expect((await call(reader, "POST", `/api/construction/projects/${project.id}/activities`, activity(phases[1].id, { code: "R-1" }))).status).toBe(403);
  expect((await plan(vip)).status, "D9: not the owner yet").toBe(403);
  expect((await plan(admin)).status, "an admin without the grant").toBe(403);

  const added = await call(manager, "POST", team, { user_id: member.id, role: "Encoder" });
  expect(added.status, added.text).toBe(200);
  expect(added.json().map((m: { role: string }) => m.role)).toEqual(["Encoder"]);
  expect((await call(manager, "POST", team, { user_id: member.id, role: "Viewer" })).status).toBe(409);
  expect((await call(manager, "POST", team, { user_id: vip.id, role: "Viewer" })).status, "only staff join teams").toBe(400);
  expect((await plan(reader)).status, "with a team, only its members").toBe(403);
  expect((await plan(member)).status).toBe(200);

  expect((await call(manager, "PUT", `${team}/${member.id}`, { previous: "Viewer", role: "Supervisor" })).status, "the role changed meanwhile").toBe(409);
  expect((await call(manager, "PUT", `${team}/${member.id}`, { previous: "Encoder", role: "Supervisor" })).status).toBe(200);
  expect((await call(member, "POST", team, { user_id: reader.id, role: "Viewer" })).status, "managing the team needs its grant").toBe(403);
  expect((await call(manager, "DELETE", `${team}/${member.id}`)).status).toBe(204);
  expect((await plan(reader)).status, "no team again").toBe(200);
});

test("templates are versioned and only the current version is offered", async () => {
  const items = [
    { phase_name: "Walls", phase_weight: 40, code: "W1", name: "Plaster", unit: "m²", method: "Quantity", planned: 500_000, weight_e4: 10_000 },
    { phase_name: "Floors", phase_weight: 60, code: "F1", name: "Tiles", unit: "m²", method: "Quantity", planned: 800_000, weight_e4: 10_000 },
  ];
  const save = (u: User, o: Record<string, unknown>) => call(u, "POST", "/api/construction/templates", { slug: "interior-72", name: "Interior", category: "Renovation", items, ...o });
  const first = await save(manager, {});
  expect(first.status, first.text).toBe(200);
  expect(first.json().version).toBe(1);
  expect((await save(manager, { items: items.slice(0, 1) })).status, "shares must add up to 100").toBe(400);
  expect((await save(manager, { name: "Interior (rev)" })).json().version).toBe(2);
  const offered = (await call(reader, "GET", "/api/construction/templates")).json().filter((t: { slug: string }) => t.slug === "interior-72");
  expect(offered.map((t: { version: number }) => t.version)).toEqual([2]);
  expect((await save(reader, { slug: "x-72" })).status).toBe(403);
});
