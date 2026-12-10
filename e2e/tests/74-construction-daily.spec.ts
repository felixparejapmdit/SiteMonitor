/**
 * Phase 28 / B3: daily updates, verification, publications and the switch to activity progress,
 * on the guarded sample database.
 * - The switch is explicit (a manager, a reason, the right version), audited, and shows the percentage before and after.
 * - Entries count once per device event, only on days that have started, only on an open report; their recorder may
 *   change them (the 15-minute limit itself is checked by `shared::construction::may_edit_entry`'s unit test), then
 *   only a reversal with a reason, which is verified like any entry.
 * - Nobody verifies an update they sent or that holds their own entries; a return needs a reason.
 * - Publications are frozen, verified-only, and a new publication of the same period is a new revision.
 * - Report photos are opened only by people who reach the project.
 * - The pages: the queue, a day's update with the keyboard grid, verification, Reports and the print pages.
 * Daily publications also happen automatically after 17:00 in Manila, so assertions on revisions are relative and the
 * page test publishes a weekly report.
 * Helpers follow 73-construction-portfolio.spec.ts.
 */
import { randomUUID } from "crypto";
import { APIRequestContext, Browser, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "daily update passphrase 2026";
const PNG = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

let office: APIRequestContext;
let admin: User, manager: User, encoder: User, verifier: User, reader: User;
let area: string, personnel: unknown;
let slab: string, pour: string;

/** An estate day (Asia/Manila), `d` days from today. */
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

const form = (title: string) => ({
  domain: "Construction", area_id: area, stream: "CapitalProject", title, description: "Synthetic", status: "InProgress",
  target_deadline: new Date(Date.now() + 30 * 86_400_000).toISOString(), personnel,
  phases: [{ id: null, phase_name: "Excavation", weight_percentage: 40 }, { id: null, phase_name: "Concrete", weight_percentage: 60 }],
});

/** A project counted by phases with one planned activity (100 m³) on its Concrete phase, and a team. */
async function project(title: string): Promise<{ id: string; activity: string }> {
  const made = await office.post("/api/work-items", { data: form(title) });
  expect(made.ok(), await made.text()).toBeTruthy();
  const id = (await made.json()).id;
  const phase = (await (await office.get(`/api/work-items/${id}`)).json()).phases.find((p: { phase_name: string }) => p.phase_name === "Concrete").id;
  const act = await call(manager, "POST", `/api/construction/projects/${id}/activities`, { phase_id: phase, code: "C-1", name: "Pour slab", unit: "m³", method: "Quantity", planned: 1_000_000, weight_e4: 10_000 });
  expect(act.status, act.text).toBe(200);
  const activity = act.json().id;
  for (const [u, role] of [[encoder, "Encoder"], [verifier, "Supervisor"]] as const) {
    const added = await call(manager, "POST", `/api/construction/projects/${id}/members`, { user_id: u.id, role });
    expect(added.status, added.text).toBe(200);
  }
  return { id, activity };
}

async function switchToActivities(id: string) {
  const version = (await call(manager, "GET", `/api/construction/projects/${id}/activities`)).json().version;
  const r = await call(manager, "POST", `/api/construction/projects/${id}/mode`, { mode: "Activities", version, reason: "Daily quantities start" });
  expect(r.status, r.text).toBe(200);
  return r.json();
}

const day = (id: string, date: string) => `/api/construction/projects/${id}/daily/${date}`;
const entry = (activity_id: string, qty: number, client_event_id = randomUUID()) => ({ activity_id, qty, client_event_id });
const progress = async (id: string) => (await (await office.get(`/api/work-items/${id}`)).json()).item.calculated_progress;
const form_of = (o: Record<string, unknown>) => ({ day_kind: "Work", workers: 0, hours_e4: 0, blockers: "", inspection_concern: "", materials_concern: "", notes: "", ...o });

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
  const ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  manager = await account("cp74.manager", "OfficeAdmin");
  encoder = await account("cp74.encoder", "OfficeStaff", [area]);
  verifier = await account("cp74.verifier", "OfficeStaff", [area]);
  reader = await account("cp74.reader", "OfficeStaff", [area]);
  await grant(manager, ["ViewConstructionProgress", "RecordDailyProgress", "VerifyAccomplishments", "PublishProgressReports", "ManageConstructionSchedule", "ViewProgressAudit"]);
  await grant(encoder, ["AccessConstruction", "ViewConstructionProgress", "RecordDailyProgress"]);
  await grant(verifier, ["AccessConstruction", "ViewConstructionProgress", "VerifyAccomplishments", "PublishProgressReports"]);
  await grant(reader, ["AccessConstruction", "ViewConstructionProgress"]);
  [manager, encoder, verifier, reader] = await Promise.all([manager, encoder, verifier, reader].map((u) => signIn(u.username, OWN)));
  ({ id: slab, activity: pour } = await project("B3 slab"));
});

test("switching to activity progress is explicit, audited and shows before and after", async () => {
  expect((await call(encoder, "POST", `${day(slab, manila())}/entries`, entry(pour, 10_000))).status, "no quantities while counted by phases").toBe(400);
  const plan = (await call(manager, "GET", `/api/construction/projects/${slab}/activities`)).json();
  const mode = `/api/construction/projects/${slab}/mode`;
  expect((await call(manager, "POST", mode, { mode: "Activities", version: plan.version, reason: " " })).status, "a reason is required").toBe(400);
  expect((await call(encoder, "POST", mode, { mode: "Activities", version: plan.version, reason: "Mine" })).status, "an encoder can't switch").toBe(403);
  expect((await call(manager, "POST", mode, { mode: "Activities", version: plan.version - 1, reason: "Old copy" })).status).toBe(409);

  const change = await switchToActivities(slab);
  expect(change).toMatchObject({ mode: "Activities", before: 0, after: 0 });
  const after = (await call(manager, "GET", `/api/construction/projects/${slab}/activities`)).json();
  const milestone = (name: string) => after.phases.find((p: { phase_name: string }) => p.phase_name === name).activities.find((a: { source: string }) => a.source === "Phase");
  expect(milestone("Concrete").archived, "a phase with planned activities stops counting its milestone").toBe(true);
  expect(milestone("Excavation").archived, "a phase without any keeps it").toBe(false);
  const trail = (await call(manager, "GET", `/api/construction/projects/${slab}/audit`)).json();
  expect(trail.some((e: { action: string; reason: string }) => e.action === "mode changed" && e.reason === "Daily quantities start")).toBeTruthy();
});

test("yesterday's update: counted once, changed only by its recorder, verified by someone else", async () => {
  const y = day(slab, manila(-1));
  expect((await call(encoder, "POST", `${day(slab, manila(1))}/entries`, entry(pour, 10_000))).status, "tomorrow hasn't started").toBe(400);
  expect((await call(reader, "POST", `${y}/entries`, entry(pour, 10_000))).status, "recording needs its grant").toBe(403);
  const event = randomUUID();
  const first = await call(encoder, "POST", `${y}/entries`, entry(pour, 100_000, event));
  expect(first.status, first.text).toBe(200);
  const again = await call(encoder, "POST", `${y}/entries`, entry(pour, 100_000, event));
  expect(again.json().entries, "the same device event counts once").toHaveLength(1);
  const mine = again.json().entries[0];
  expect(mine.editable_until, "a fresh entry can still be changed").toBeTruthy();

  expect((await call(manager, "PUT", `/api/construction/entries/${mine.id}`, { qty: 50_000, version: mine.version })).status, "only its recorder").toBe(403);
  expect((await call(encoder, "PUT", `/api/construction/entries/${mine.id}`, { qty: 50_000, version: mine.version - 1 })).status).toBe(409);
  const changed = await call(encoder, "PUT", `/api/construction/entries/${mine.id}`, { qty: 120_000, version: mine.version });
  expect(changed.status, changed.text).toBe(200);
  expect(changed.json().entries[0].qty).toBe(120_000);
  const theirs = await call(manager, "POST", `${y}/entries`, entry(pour, 30_000));
  expect(theirs.status, theirs.text).toBe(200);

  let report = theirs.json();
  const blocked = await call(encoder, "PUT", y, form_of({ day_kind: "Blocked", workers: 6, hours_e4: 480_000, version: report.version }));
  expect(blocked.status, blocked.text).toBe(200);
  report = blocked.json();
  expect((await call(encoder, "PUT", y, form_of({ version: null }))).status, "a report already started needs its version").toBe(409);
  expect((await call(encoder, "POST", `${y}/submit`, { version: report.version })).status, "a blocked day says what blocked it").toBe(400);
  report = (await call(encoder, "PUT", y, form_of({ day_kind: "Blocked", workers: 6, hours_e4: 480_000, blockers: "Rain from 2 pm", version: report.version }))).json();
  const sent = await call(encoder, "POST", `${y}/submit`, { version: report.version });
  expect(sent.status, sent.text).toBe(200);
  report = sent.json();
  expect(report.state).toBe("Submitted");
  expect((await call(encoder, "POST", `${y}/entries`, entry(pour, 10_000))).status, "a sent update takes no entries").toBe(409);

  const queue = (await call(verifier, "GET", "/api/construction/daily")).json();
  expect(queue.to_verify.some((l: { work_item_id: string; work_date: string }) => l.work_item_id === slab && l.work_date === manila(-1))).toBeTruthy();
  expect((await call(manager, "POST", `${y}/verify`, { version: report.version })).status, "the manager recorded an entry on it").toBe(403);
  expect((await call(verifier, "POST", `${y}/return`, { version: report.version, reason: " " })).status).toBe(400);
  const back = await call(verifier, "POST", `${y}/return`, { version: report.version, reason: "Add the crew's hours per trade" });
  expect(back.status, back.text).toBe(200);
  report = back.json();
  expect(report).toMatchObject({ state: "Returned", return_reason: "Add the crew's hours per trade" });
  report = (await call(encoder, "POST", `${y}/submit`, { version: report.version })).json();
  expect((await call(verifier, "POST", `${y}/verify`, { version: report.version - 1 })).status).toBe(409);
  const verified = await call(verifier, "POST", `${y}/verify`, { version: report.version });
  expect(verified.status, verified.text).toBe(200);
  expect(verified.json().entries.every((e: { state: string }) => e.state === "Verified")).toBeTruthy();
  // 15 of 100 m³ on the 60% Concrete phase.
  expect(await progress(slab)).toBe(9);
});

test("today's update: a reversal with a reason, verified like any entry", async () => {
  const t = day(slab, manila());
  const queue = (await call(encoder, "GET", "/api/construction/daily")).json();
  expect(queue.to_write.some((l: { work_item_id: string; work_date: string }) => l.work_item_id === slab && l.work_date === manila())).toBeTruthy();
  const yesterday = (await call(encoder, "GET", day(slab, manila(-1)))).json();
  const managers = yesterday.entries.find((e: { qty: number }) => e.qty === 30_000);
  expect(managers.editable_until, "a verified entry can't be changed").toBeNull();
  expect((await call(encoder, "POST", `/api/construction/entries/${managers.id}/reverse`, { reason: "", client_event_id: randomUUID() })).status).toBe(400);
  const taken = await call(encoder, "POST", `/api/construction/entries/${managers.id}/reverse`, { reason: "Failed the slump test", client_event_id: randomUUID() });
  expect(taken.status, taken.text).toBe(200);
  expect(taken.json().work_date, "the reversal goes on today's update").toBe(manila());
  expect(taken.json().entries[0]).toMatchObject({ qty: -30_000, reverses_id: managers.id, reason: "Failed the slump test" });
  expect((await call(encoder, "POST", `/api/construction/entries/${managers.id}/reverse`, { reason: "Again", client_event_id: randomUUID() })).status, "taken back once").toBe(409);
  expect(await progress(slab), "a reversal counts once verified").toBe(9);
  // A fresh entry taken back at once can't then be changed (the difference would count twice).
  const slip = (await call(encoder, "POST", `${t}/entries`, entry(pour, 100_000))).json().entries.find((e: { qty: number }) => e.qty === 100_000);
  expect((await call(encoder, "POST", `/api/construction/entries/${slip.id}/reverse`, { reason: "Typed twice", client_event_id: randomUUID() })).status).toBe(200);
  expect((await call(encoder, "PUT", `/api/construction/entries/${slip.id}`, { qty: 200_000, version: slip.version })).status).toBe(409);

  let report = (await call(encoder, "POST", `${t}/entries`, entry(pour, 200_000))).json();
  report = (await call(encoder, "PUT", t, form_of({ workers: 8, hours_e4: 640_000, notes: "Second pour", version: report.version }))).json();
  report = (await call(encoder, "POST", `${t}/submit`, { version: report.version })).json();
  expect((await call(verifier, "POST", `${t}/verify`, { version: report.version })).status).toBe(200);
  // 12 + 3 − 3 + 20 = 32 of 100 m³ on the 60% phase: 19.2%, shown as 19.
  expect(await progress(slab)).toBe(19);
});

test("publications are frozen, verified-only, and revised rather than changed", async () => {
  const pubs = `/api/construction/projects/${slab}/publications`;
  expect((await call(encoder, "POST", pubs, { period: "Daily", day: manila() })).status, "publishing needs its grant").toBe(403);
  expect((await call(verifier, "POST", pubs, { period: "Daily", day: manila(1) })).status, "a period that hasn't started").toBe(400);
  const first = await call(verifier, "POST", pubs, { period: "Daily", day: manila() });
  expect(first.status, first.text).toBe(200);
  const second = (await call(verifier, "POST", pubs, { period: "Daily", day: manila() })).json();
  expect(second).toMatchObject({ revision: first.json().revision + 1, supersedes: first.json().id, automatic: false });
  expect(second.snapshot.progress).toBe(19);
  expect(second.snapshot.done).toEqual([expect.objectContaining({ code: "C-1", qty: 170_000 })]);
  const week = (await call(verifier, "POST", pubs, { period: "Weekly", day: manila() })).json();
  expect(week.period_end > week.period_start).toBeTruthy();

  const consolidated = (u: User) => call(u, "GET", `/api/construction/reports?period=Daily&day=${manila()}`);
  const mine = (await consolidated(verifier)).json().filter((p: { work_item_id: string }) => p.work_item_id === slab);
  expect(mine.map((p: { revision: number }) => p.revision), "the consolidated report shows the latest revision").toEqual([second.revision]);
  expect((await consolidated(reader)).json().some((p: { work_item_id: string }) => p.work_item_id === slab), "not on the team").toBeFalsy();
  expect((await call(reader, "GET", `/api/construction/publications/${second.id}`)).status).toBe(403);
});

test("a report photo opens only for people who reach the project", async () => {
  const added = await call(encoder, "POST", `${day(slab, manila(-2))}/photos`, { data_url: PNG, caption: "North face" });
  expect(added.status, added.text).toBe(200);
  const url = added.json().photos[0].url;
  expect((await call(encoder, "GET", url)).status).toBe(200);
  expect((await call(verifier, "GET", url)).status).toBe(200);
  expect((await call(reader, "GET", url)).status, "not on the project's team").not.toBe(200);
});

test("the pages: the queue, the keyboard grid, verification, Reports and the prints", async ({ browser }) => {
  const wall = await project("B3 garden wall");
  await switchToActivities(wall.id);

  const enc = await openAs(browser, encoder, "/");
  await enc.getByRole("link", { name: "Daily updates", exact: true }).first().click();
  await expect(enc).toHaveURL(/\/construction\/daily$/);
  await enc.getByTestId("queue-write").getByRole("link", { name: "B3 garden wall" }).click();
  await expect(enc).toHaveURL(new RegExp(`/construction/projects/${wall.id}/daily/${manila()}$`));
  // Typed day fields survive the first quantity, which is what creates the report.
  await enc.getByTestId("day-workers").fill("4");
  await enc.getByTestId("day-text-3").fill("Formwork up");
  const qty = enc.getByTestId("entry-qty").first();
  await qty.fill("12+3");
  await qty.press("Enter");
  await expect(enc.getByTestId("entry-amount")).toHaveText(["15 m³"]);
  await expect(enc.getByTestId("day-workers")).toHaveValue("4");
  await expect(enc.getByTestId("day-text-3")).toHaveValue("Formwork up");
  await enc.getByTestId("day-send").click();
  await expect(enc.getByText("Waiting for verification").first()).toBeVisible();
  await expect(enc.getByTestId("verify-box")).toHaveCount(0);
  await enc.getByTestId("paper-form").click();
  await expect(enc.getByTestId("print-page")).toHaveAttribute("data-kind", "paper-form");
  await expect(enc.getByTestId("paper-activities")).toContainText("Pour slab");
  await enc.close();

  const ver = await openAs(browser, verifier, "/construction/daily");
  await ver.getByTestId("queue-verify").getByRole("link", { name: "B3 garden wall" }).click();
  await ver.getByTestId("day-verify").click();
  await expect(ver.getByTestId("verify-box")).toHaveCount(0);
  await expect(ver.getByText("Verified by").first()).toBeVisible();
  await ver.getByRole("link", { name: "Reports", exact: true }).first().click();
  await expect(ver).toHaveURL(/\/construction\/reports$/);
  await ver.getByTestId("report-period").selectOption("Weekly");
  await ver.getByTestId("report-waiting").filter({ hasText: "B3 garden wall" }).getByTestId("publish-period").click();
  const line = ver.getByTestId("report-line").filter({ hasText: "B3 garden wall" });
  await expect(line).toContainText("Revision 1");
  await line.getByTestId("print-one").click();
  await expect(ver.getByTestId("print-page")).toHaveAttribute("data-kind", "publication");
  await expect(ver.getByTestId("publication-done")).toContainText("15 m³");
  await ver.goBack();
  await ver.getByTestId("report-period").selectOption("Weekly");
  await ver.getByTestId("print-all").click();
  await expect(ver.getByTestId("print-page")).toHaveAttribute("data-kind", "consolidated");
  await expect(ver.getByTestId("publication")).toHaveCount(2);
  await ver.close();
});
