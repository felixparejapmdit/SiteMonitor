/**
 * Phase 30 / B5: schedule and controls, on the guarded sample database.
 * - The critical path over linked activities on a project calendar; loops refused; the next to start; holidays.
 * - Baselines: one Original; a variation is approved by someone else (never the requester) and revises it.
 * - Quality: an inspection decided by someone else; a failure raises a deficiency; a fix is verified by someone else.
 * - Equipment can't be double booked.
 * - The scheduler raises a late-start alert, which is acknowledged and resolved.
 * - The page, as the scheduler: the plan, saving a duration, the baseline tab.
 * Helpers follow 75-construction-materials.spec.ts.
 */
import { APIRequestContext, Browser, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "schedule passphrase 2026";
const ALL_DAYS = 127;

let office: APIRequestContext;
let admin: User, manager: User, approver: User, encoder: User, verifier: User, reader: User;
let area: string, personnel: unknown;

const manila = (d = 0) => new Date(Date.now() + 8 * 3_600_000 + d * 86_400_000).toISOString().slice(0, 10);

async function call(u: User, method: "GET" | "POST" | "PUT" | "DELETE", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

async function grant(u: User, granted: string[]) {
  const r = await office.put("/api/access", { data: { changes: [{ user_id: u.id, access: { granted, revoked: [] } }] } });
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

type Dates = { early_start: string; early_finish: string; float_days: number; critical: boolean };
type Schedule = {
  finish: string | null; problem: string | null; next_three: string[];
  activities: { id: string; code: string; version: number; dates: Dates | null; variance_days: number | null }[];
  baselines: { kind: string; finish: string }[]; variations: { id: string; state: string }[];
  inspections: { id: string; state: string }[]; deficiencies: { id: string; state: string; version: number }[];
  alerts: { id: string; rule: string; state: string; severity: string }[];
};

const schedule = async (u: User, id: string): Promise<Schedule> => (await call(u, "GET", `/api/construction/projects/${id}/schedule`)).json();
const act = (s: Schedule, code: string) => s.activities.find((a) => a.code === code)!;

/** A project with activities (codes) on one phase, a seven-day calendar, and its team. */
async function project(title: string, codes: string[]): Promise<{ id: string; ids: Record<string, string> }> {
  const made = await office.post("/api/work-items", {
    data: {
      domain: "Construction", area_id: area, stream: "CapitalProject", title, description: "Synthetic", status: "InProgress",
      target_deadline: new Date(Date.now() + 90 * 86_400_000).toISOString(), personnel, phases: [{ id: null, phase_name: "Works", weight_percentage: 100 }],
    },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const id = (await made.json()).id;
  const phase = (await (await office.get(`/api/work-items/${id}`)).json()).phases[0].id;
  const ids: Record<string, string> = {};
  for (const code of codes) {
    const r = await call(manager, "POST", `/api/construction/projects/${id}/activities`, { phase_id: phase, code, name: `Work ${code}`, unit: "m", method: "Quantity", planned: 1_000_000, weight_e4: 10_000 });
    expect(r.status, r.text).toBe(200);
    ids[code] = r.json().id;
  }
  for (const [u, role] of [[approver, "Viewer"], [encoder, "Encoder"], [verifier, "Supervisor"], [reader, "Viewer"]] as const) {
    const added = await call(manager, "POST", `/api/construction/projects/${id}/members`, { user_id: u.id, role });
    expect(added.status, added.text).toBe(200);
  }
  const cal = await call(manager, "PUT", `/api/construction/projects/${id}/calendar`, { weekdays: ALL_DAYS, version: 0 });
  expect(cal.status, cal.text).toBe(200);
  return { id, ids };
}

async function dates(id: string, code: string, duration_days: number | null, planned_start: string | null, wait_days = 0): Promise<Schedule> {
  const a = act(await schedule(manager, id), code);
  const r = await call(manager, "PUT", `/api/construction/activities/${a.id}/dates`, { duration_days, planned_start, wait_days, version: a.version });
  expect(r.status, r.text).toBe(200);
  return r.json();
}

async function openAs(browser: Browser, u: User, path: string): Promise<Page> {
  const page = await browser.newPage();
  const res = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(res.ok(), await res.text()).toBeTruthy();
  await page.goto(path);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  return page;
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  manager = await account("cp76.manager", "OfficeAdmin");
  approver = await account("cp76.approver", "OfficeStaff", [area]);
  encoder = await account("cp76.encoder", "OfficeStaff", [area]);
  verifier = await account("cp76.verifier", "OfficeStaff", [area]);
  reader = await account("cp76.reader", "OfficeStaff", [area]);
  await grant(manager, ["ViewConstructionProgress", "ManageConstructionSchedule", "VerifyAccomplishments"]);
  await grant(approver, ["AccessConstruction", "ViewConstructionProgress", "ApproveVariations"]);
  await grant(encoder, ["AccessConstruction", "ViewConstructionProgress", "RecordDailyProgress"]);
  await grant(verifier, ["AccessConstruction", "ViewConstructionProgress", "RecordDailyProgress", "VerifyAccomplishments"]);
  await grant(reader, ["AccessConstruction", "ViewConstructionProgress"]);
  [manager, approver, encoder, verifier, reader] = await Promise.all([manager, approver, encoder, verifier, reader].map((u) => signIn(u.username, OWN)));
});

test("the critical path follows the links on the project calendar, and loops are refused", async () => {
  const { id, ids } = await project("B5 critical path", ["A", "B", "C"]);
  await dates(id, "A", 3, manila(10));
  await dates(id, "B", 2, null);
  await dates(id, "C", 1, null);
  for (const [p, s] of [["A", "B"], ["A", "C"]]) {
    const r = await call(manager, "POST", `/api/construction/projects/${id}/dependencies`, { pred_id: ids[p], succ_id: ids[s], lag_days: 0 });
    expect(r.status, r.text).toBe(200);
  }
  const loop = await call(manager, "POST", `/api/construction/projects/${id}/dependencies`, { pred_id: ids.B, succ_id: ids.A, lag_days: 0 });
  expect(loop.status).toBe(400);
  expect(loop.text).toContain("loop");
  expect((await call(reader, "POST", `/api/construction/projects/${id}/dependencies`, { pred_id: ids.C, succ_id: ids.B, lag_days: 0 })).status).toBe(403);
  const s = await schedule(reader, id);
  expect(s.problem).toBeNull();
  expect(act(s, "A").dates).toMatchObject({ early_start: manila(10), early_finish: manila(12), critical: true });
  expect(act(s, "B").dates).toMatchObject({ early_start: manila(13), early_finish: manila(14), critical: true });
  expect(act(s, "C").dates).toMatchObject({ early_start: manila(13), float_days: 1, critical: false });
  expect(s.finish).toBe(manila(14));
  expect(s.next_three, "B and C wait for A").toEqual([ids.A]);
  // A project holiday inside A pushes everything one day.
  const h = await call(manager, "POST", `/api/construction/projects/${id}/holidays`, { day: manila(11), name: "Test holiday", estate_wide: false });
  expect(h.status, h.text).toBe(200);
  expect(h.json().finish).toBe(manila(15));
});

test("one Original baseline; a variation is approved by someone else and revises it", async () => {
  const { id } = await project("B5 baseline", ["A", "B"]);
  await dates(id, "A", 2, manila(5));
  await dates(id, "B", 2, manila(7));
  const base = await call(manager, "POST", `/api/construction/projects/${id}/baseline`);
  expect(base.status, base.text).toBe(200);
  expect(base.json().baselines).toMatchObject([{ kind: "Original", finish: manila(8) }]);
  expect((await call(manager, "POST", `/api/construction/projects/${id}/baseline`)).status, "one Original only").toBe(400);
  // The plan slips: the variance shows against the baseline.
  const slipped = await dates(id, "B", 4, manila(7));
  expect(act(slipped, "B").variance_days).toBe(2);
  const v = await call(manager, "POST", `/api/construction/projects/${id}/variations`, { title: "Longer A", reason: "Rock found", changes: [{ activity_id: act(slipped, "A").id, duration_days: 3, planned_start: null }] });
  expect(v.status, v.text).toBe(200);
  const vid = v.json().variations[0].id;
  expect((await call(manager, "POST", `/api/construction/variations/${vid}/decide`, { approve: true, note: "" })).status, "not by the requester").toBe(403);
  expect((await call(reader, "POST", `/api/construction/variations/${vid}/decide`, { approve: true, note: "" })).status, "needs the grant").toBe(403);
  const ok = await call(approver, "POST", `/api/construction/variations/${vid}/decide`, { approve: true, note: "Agreed" });
  expect(ok.status, ok.text).toBe(200);
  const after = ok.json() as Schedule;
  expect(after.variations[0].state).toBe("Approved");
  expect(after.baselines.map((b) => b.kind)).toEqual(["Revised", "Original"]);
  expect(act(after, "B").variance_days, "the revised baseline is the plan as approved").toBe(0);
  expect((await call(approver, "POST", `/api/construction/variations/${vid}/decide`, { approve: false, note: "no" })).status, "decided once").toBe(400);
});

test("inspections and deficiencies are decided and verified by someone else", async () => {
  const { id, ids } = await project("B5 quality", ["A"]);
  const req = await call(encoder, "POST", `/api/construction/projects/${id}/inspections`, { activity_id: ids.A, title: "Rebar check" });
  expect(req.status, req.text).toBe(200);
  const iid = req.json().inspections[0].id;
  expect((await call(encoder, "POST", `/api/construction/inspections/${iid}/decide`, { approve: true, note: "" })).status, "needs VerifyAccomplishments").toBe(403);
  expect((await call(verifier, "POST", `/api/construction/inspections/${iid}/decide`, { approve: false, note: "" })).status, "a failure needs a note").toBe(400);
  const failed = await call(verifier, "POST", `/api/construction/inspections/${iid}/decide`, { approve: false, note: "Spacing too wide" });
  expect(failed.status, failed.text).toBe(200);
  const d = (failed.json() as Schedule).deficiencies[0];
  expect(d.state).toBe("Open");
  const fixed = await call(verifier, "POST", `/api/construction/deficiencies/${d.id}/fix`, { note: "Re-tied", version: d.version });
  expect(fixed.status, fixed.text).toBe(200);
  const d2 = (fixed.json() as Schedule).deficiencies[0];
  expect((await call(verifier, "POST", `/api/construction/deficiencies/${d.id}/verify`, { note: "", version: d2.version })).status, "not by the fixer").toBe(403);
  expect((await call(manager, "POST", `/api/construction/deficiencies/${d.id}/verify`, { note: "", version: d.version })).status, "a stale version").toBe(409);
  const ok = await call(manager, "POST", `/api/construction/deficiencies/${d.id}/verify`, { note: "Checked", version: d2.version });
  expect(ok.status, ok.text).toBe(200);
  expect((ok.json() as Schedule).deficiencies[0].state).toBe("Verified");
});

test("equipment can't be booked twice for overlapping days; a worker is on an activity once a day", async () => {
  const { id, ids } = await project("B5 equipment", ["A"]);
  const res = await call(manager, "GET", `/api/construction/projects/${id}/resources`);
  expect(res.status, res.text).toBe(200);
  const assets = res.json().assets as { id: string }[];
  expect(assets.length, "the sample estate has equipment").toBeGreaterThan(0);
  const book = (from: number, to: number) => call(manager, "POST", `/api/construction/projects/${id}/bookings`, { activity_id: null, asset_id: assets[0].id, starts_on: manila(from), ends_on: manila(to) });
  const first = await book(20, 25);
  expect(first.status, first.text).toBe(200);
  expect((await book(24, 27)).status).toBe(409);
  const next = await book(26, 27);
  expect(next.status, next.text).toBe(200);
  const workers = res.json().workers as { id: string }[];
  if (workers.length) {
    const assign = () => call(manager, "POST", `/api/construction/projects/${id}/assignments`, { activity_id: ids.A, worker_id: workers[0].id, day: manila(20) });
    const first = await assign();
    expect(first.status, first.text).toBe(200);
    expect((await assign()).status, "the same worker, activity and day once").toBe(400);
  }
});

test("the scheduler raises a late start, which is acknowledged and resolved", async () => {
  const { id } = await project("B5 alerts", ["A"]);
  await dates(id, "A", 3, manila(-5));
  // The sweep runs on every scheduler tick (once a minute).
  await expect.poll(async () => (await schedule(manager, id)).alerts.map((a) => `${a.rule}:${a.state}`), { timeout: 150_000, intervals: [5_000] }).toContain("LateStart:Open");
  const alert = (await schedule(manager, id)).alerts.find((a) => a.rule === "LateStart")!;
  expect(alert.severity, "a late start on the critical path").toBe("Critical");
  expect((await call(reader, "POST", `/api/construction/alerts/${alert.id}/acknowledge`, { note: "" })).status).toBe(403);
  const ack = await call(verifier, "POST", `/api/construction/alerts/${alert.id}/acknowledge`, { note: "Crew arrives Monday" });
  expect(ack.status, ack.text).toBe(200);
  expect((await call(manager, "POST", `/api/construction/alerts/${alert.id}/resolve`, { note: "" })).status, "a reason is required").toBe(400);
  const resolved = await call(manager, "POST", `/api/construction/alerts/${alert.id}/resolve`, { note: "Rescheduled" });
  expect(resolved.status, resolved.text).toBe(200);
  expect((resolved.json() as Schedule).alerts.find((a) => a.id === alert.id)!.state).toBe("Resolved");
});

test("the schedule page: the plan, saving a duration, the baseline", async ({ browser }) => {
  const { id } = await project("B5 page", ["A", "B"]);
  await dates(id, "A", 2, manila(3));
  const page = await openAs(browser, manager, `/construction/projects/${id}/schedule`);
  await expect(page.getByRole("heading", { name: "Schedule: B5 page" })).toBeVisible();
  await expect(page.getByTestId("start-A")).toContainText(/\d/);
  await expect(page.getByTestId("finish-B")).not.toContainText(/\d/);
  await page.getByTestId("duration-B").fill("4");
  await page.getByTestId("save-dates-B").click();
  await expect(page.getByTestId("finish-B")).toContainText(/\d/);
  await expect(page.getByTestId("health")).toContainText("Materials");
  await page.getByRole("tab", { name: "Baseline & changes" }).click();
  await page.getByTestId("capture-baseline").click();
  await expect(page.getByTestId("baselines")).toContainText("Original");
  await page.close();
});

test.afterAll(async () => office?.dispose());
