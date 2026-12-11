/**
 * Phase 20 (D-120): regression tests for what exists, one per item, asserting today's behaviour as a
 * person sees it. Synthetic data only, on the guarded, disposable sample database.
 *
 *   HOST-149-04  the owner's "Coming up" cards (agenda and home)
 *   HOST-164-03  utility and contractor zones get an "In short" summary; front-of-house zones don't
 *   HOST-182-03  finished phases are locked (one can't be removed; with every phase done the editor is locked)
 *   HOST-182-04  the "target handover" schedule item follows the deadline (an edit, then a delay)
 *   HOST-182-05  cancelling needs a reason; deleting works only without progress
 *   HOST-230-03  the staff home: stat tiles, quick actions, the Quiet Day alert, owner notes, active jobs
 *                (the setup checklist shows on a fresh installation, last, and not on the full sample)
 *   HOST-238-17  printable equipment log sheets (SM-F08 pool, SM-F09 elevator, SM-F10 utility)
 *   HOST-292-04  Monthly Attendance: the month, the people and the days
 *   PHASE_04_REPORT.md:76 (HOST-434-08, HOST-463-08)  the handover report's equipment list
 *
 * Not written here, because specs already assert them: the Quiet Day (specs 02 and 03), the scheduler's
 * jobs (spec 01 and the scheduler unit tests), maintenance work orders' cancel and delete (spec 27).
 * Every item exists in the code, so none is left as a comment. One finding: the handover report's text
 * says its equipment "joins this zone's permanent maintenance schedule", and nothing reads it
 * (HOST-463-08); the last-but-one test asserts the list and the words as they are today.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, SETUP_PASSWORD, User, completeSetup, expect, openAs, resetDatabase, resetDatabaseEmpty, test, userFor, workItemByTitle } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const TAG = `${Date.now()}`;
const DAY = 86_400_000;
// ManagePlans sets the asset profiles the log-sheet test prints.
const MAINT = ["ViewMaintenance", "RecordReadings", "ViewIncidents", "ManagePlans"];

let office: APIRequestContext;
let admin: User, vip: User;
let area = "";
let personnel: unknown;

async function call(u: User, method: "GET" | "POST" | "PUT" | "DELETE", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

/** Script errors and failed API calls the test didn't expect. */
function watch(page: Page, allowed: RegExp[] = []) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const line = `${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`;
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400 && !allowed.some((x) => x.test(line))) problems.push(line);
  });
  return problems;
}

const near = (a: string, b: string | number, ms = 1500) => Math.abs(Date.parse(a) - (typeof b === "number" ? b : Date.parse(b))) <= ms;

type Phase = { id: string | null; phase_name: string; weight_percentage: number };
const ONE: Phase[] = [{ id: null, phase_name: "Build", weight_percentage: 100 }];
const TWO: Phase[] = [{ id: null, phase_name: "Dig", weight_percentage: 50 }, { id: null, phase_name: "Pour", weight_percentage: 50 }];

/** The body of the project form, for a create or an edit. */
const form = (title: string, deadline: number, phases: Phase[], over: Record<string, unknown> = {}) => ({
  domain: "Construction", area_id: area, stream: "CapitalProject", title, description: "Synthetic", status: "InProgress",
  target_deadline: new Date(deadline).toISOString(), personnel, phases, ...over,
});

async function makeProject(title: string, deadline: number, phases: Phase[] = ONE, areaId = area) {
  const r = await office.post("/api/work-items", { data: form(title, deadline, phases, { area_id: areaId }) });
  expect(r.ok(), await r.text()).toBeTruthy();
  return (await r.json()) as { id: string; title: string; current_target_deadline: string };
}
const detailOf = async (id: string) => (await (await office.get(`/api/work-items/${id}`)).json());
const finish = async (phaseId: string) => {
  const r = await office.post(`/api/phases/${phaseId}/complete`, { data: {} });
  expect(r.ok(), await r.text()).toBeTruthy();
  return r.json();
};
const find = (nodes: any[], name: string): any => {
  for (const n of nodes) {
    if (n.area.name === name) return n;
    const c = find(n.children, name);
    if (c) return c;
  }
};

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const first = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await first.get("/api/settings")).json();
  expect((await first.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const grant = await first.put("/api/access", { data: { changes: [{ user_id: admin.id, access: { granted: MAINT, revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  await first.dispose();
  // Saving access may end the old sessions.
  const again = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  admin = again;
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  vip = await userFor(office, "VipClient");
  area = (await (await office.get("/api/estate/map")).json()).areas[0].area.id;
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
});

test.afterAll(async () => {
  await office?.dispose();
  resetDatabase();
});

test("HOST-149-04: a project due within 48 hours puts a 'Coming up' card on the owner's agenda and home page", async ({ page }) => {
  const title = `Coming up check ${TAG}`;
  await makeProject(title, Date.now() + DAY);
  const run = await office.post("/api/admin/jobs/deadline-monitor/run");
  expect(run.ok(), await run.text()).toBeTruthy();
  expect((await run.json()).summary).toMatch(/owner anticipation cards added/);
  const notices = (await call(vip, "GET", "/api/notifications")).json();
  const card = notices.find((n: { kind: string; title: string }) => n.kind === "AnticipationCard" && n.title.startsWith(title));
  expect(card, "the owner has the anticipation card").toBeTruthy();
  expect(card.title).toBe(`${title} — handover in about 2 days`);
  expect(card.body).toContain("Your team is in the final stretch");
  const problems = watch(page);
  await openAs(page, "VipClient", "/agenda");
  const onAgenda = page.getByTestId("anticipation-card").filter({ hasText: title });
  await expect(onAgenda).toHaveCount(1);
  await expect(onAgenda).toContainText("Coming up");
  await expect(onAgenda).toContainText("handover in about 2 days");
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  const onHome = page.getByTestId("notice-card").filter({ hasText: title });
  await expect(onHome).toHaveCount(1);
  await expect(onHome).toContainText("Coming up");
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-164-03: utility and contractor zones show an 'In short' summary, front-of-house zones don't", async ({ page }) => {
  const map = await (await office.get("/api/estate/map")).json();
  const power = find(map.areas, "Power House");
  const warehouse = find(map.areas, "Contractor Warehouse");
  const house = find(map.areas, "Main Residence 1");
  expect(power.executive_summary).toContain("Battery array");
  expect(warehouse.executive_summary).toContain("Material deliveries");
  expect(house.executive_summary, "front-of-house zones carry no summary").toBeNull();
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", `/zones/${power.area.id}`);
  await expect(page.getByTestId("zone-page")).toContainText("In short");
  await expect(page.getByTestId("zone-page")).toContainText("Battery array");
  await page.goto(`/zones/${warehouse.area.id}`);
  await expect(page.getByTestId("zone-page")).toContainText("In short");
  await expect(page.getByTestId("zone-page")).toContainText("Material deliveries");
  await page.goto(`/zones/${house.area.id}`);
  await expect(page.getByTestId("zone-page")).toBeVisible();
  await expect(page.getByTestId("zone-page").getByText("In short")).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-182-03: a finished phase can't be removed, and with every phase done the editor locks the phases and status", async ({ page }) => {
  const title = `Phase lock ${TAG}`;
  const made = await makeProject(title, Date.now() + 30 * DAY, TWO);
  const [dig, pour] = (await detailOf(made.id)).phases;
  await finish(dig.id);
  const edit = (phases: Phase[], status = "InProgress") => office.put(`/api/work-items/${made.id}`, { data: form(title, Date.parse(made.current_target_deadline), phases, { status }) });
  // A finished phase stays.
  const removed = await edit([{ id: pour.id, phase_name: "Pour", weight_percentage: 100 }]);
  expect(removed.status(), await removed.text()).toBe(400);
  expect(await removed.text()).toContain("already finished");
  // Finishing the last one hands the project to the handover workflow: the status and phases can't be changed.
  const last = await finish(pour.id);
  expect(last.item.status).toBe("PendingSignOff");
  const tried = await edit([], "Planning");
  expect(tried.ok(), await tried.text()).toBeTruthy();
  const after = await detailOf(made.id);
  expect(after.item.status, "the status is the workflow's").toBe("PendingSignOff");
  expect(after.phases.map((p: { weight_percentage: number }) => p.weight_percentage)).toEqual([50, 50]);
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", `/projects/${made.id}`);
  await page.getByTestId("edit-project").click();
  await expect(page.getByText("Every phase is finished, so the phases are locked while the handover is under way.")).toBeVisible();
  await expect(page.getByText("Set by the handover workflow.")).toBeVisible();
  await expect(page.getByTestId("proj-status")).toBeDisabled();
  await expect(page.getByTestId("phase-name")).toHaveCount(2);
  await expect(page.getByTestId("phase-name").first()).toBeDisabled();
  await expect(page.getByTestId("phase-weight").first()).toBeDisabled();
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-182-04: the 'target handover' schedule item follows the project's title and deadline, an edit and then a delay", async ({ page }) => {
  const title = `Handover follows ${TAG}`;
  const deadline = Date.now() + 30 * DAY;
  const made = await makeProject(title, deadline);
  const item = async () => {
    const agenda = await (await office.get("/api/agenda")).json();
    return agenda.items.find((i: { work_item_id: string | null; event_type: string }) => i.work_item_id === made.id && i.event_type === "TargetDeadline");
  };
  let entry = await item();
  expect(entry, "creating a construction project adds its handover to the schedule").toBeTruthy();
  expect(entry.title).toBe(`${title} — target handover`);
  expect(near(entry.end_time, deadline)).toBe(true);
  expect(near(entry.start_time, deadline - 3_600_000)).toBe(true);
  // An edit moves the date and the name.
  const phases = (await detailOf(made.id)).phases.map((p: { id: string; phase_name: string; weight_percentage: number }) => ({ id: p.id, phase_name: p.phase_name, weight_percentage: p.weight_percentage }));
  const later = deadline + 5 * DAY;
  const renamed = `${title} renamed`;
  const edited = await office.put(`/api/work-items/${made.id}`, { data: form(renamed, later, phases) });
  expect(edited.ok(), await edited.text()).toBeTruthy();
  entry = await item();
  expect(entry.title).toBe(`${renamed} — target handover`);
  expect(near(entry.end_time, later)).toBe(true);
  expect(near(entry.start_time, later - 3_600_000)).toBe(true);
  // A logged delay moves it again.
  const delayed = await office.post(`/api/work-items/${made.id}/delay`, { data: { category: "Weather", days: 3, title: "", note: "Rain for three days" } });
  expect(delayed.ok(), await delayed.text()).toBeTruthy();
  entry = await item();
  expect(near(entry.end_time, later + 3 * DAY)).toBe(true);
  // The owner reads it on the agenda as a handover.
  const problems = watch(page);
  await openAs(page, "VipClient", "/agenda");
  const row = page.getByTestId("agenda-item").filter({ hasText: `${renamed} — target handover` });
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("Handover");
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-182-05: cancelling needs a reason, and deleting works only for a project with no progress", async ({ page }) => {
  const problems = watch(page);
  // 1. Cancel: no reason, no cancel; with one, the project stays in History with its reason.
  const toCancel = await makeProject(`Cancel me ${TAG}`, Date.now() + 30 * DAY, TWO);
  const blank = await office.post(`/api/work-items/${toCancel.id}/cancel`, { data: { reason: "   " } });
  expect(blank.status()).toBe(400);
  expect(await blank.text()).toContain("say why");
  await openAs(page, "OfficeAdmin", `/projects/${toCancel.id}`);
  await page.getByTestId("edit-project").click();
  await page.getByTestId("cancel-project").click();
  await expect(page.getByTestId("cancel-confirm")).toBeDisabled();
  await page.getByTestId("cancel-reason").fill("The owner changed plans");
  await expect(page.getByTestId("cancel-confirm")).toBeEnabled();
  await page.getByTestId("cancel-confirm").click();
  await expect.poll(async () => (await detailOf(toCancel.id)).item.status).toBe("Cancelled");
  expect(JSON.stringify((await detailOf(toCancel.id)).timeline), "the reason is on the timeline").toContain("The owner changed plans");
  const again = await office.post(`/api/work-items/${toCancel.id}/cancel`, { data: { reason: "Twice" } });
  expect(again.status()).toBe(400);
  expect(await again.text()).toContain("Only an ongoing project can be cancelled");
  // 2. Delete with progress is refused, and the page doesn't offer it.
  const started = await makeProject(`Started ${TAG}`, Date.now() + 30 * DAY, TWO);
  await finish((await detailOf(started.id)).phases[0].id);
  const refused = await office.delete(`/api/work-items/${started.id}`);
  expect(refused.status()).toBe(400);
  expect(await refused.text()).toContain("already has progress");
  await page.goto(`/projects/${started.id}`);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await page.getByTestId("edit-project").click();
  await expect(page.getByTestId("cancel-project")).toBeVisible();
  await expect(page.getByTestId("delete-project")).toHaveCount(0);
  // 3. Delete with no progress works.
  const mistake = await makeProject(`Made by mistake ${TAG}`, Date.now() + 30 * DAY, TWO);
  await page.goto(`/projects/${mistake.id}`);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await page.getByTestId("edit-project").click();
  await page.getByTestId("delete-project").click();
  await page.getByTestId("delete-confirm").click();
  await expect.poll(async () => (await office.get(`/api/work-items/${mistake.id}`)).status()).toBe(404);
  expect(problems.filter((p) => !/^404 GET \/api\/work-items\//.test(p)), problems.join("\n")).toEqual([]);
});

test("HOST-230-03: the staff home shows stat tiles, quick actions, the Quiet Day alert, owner notes and active jobs", async ({ page }) => {
  // An owner note pinned on a photo, and a Quiet Day over the Deepwell descaling.
  const project = await workItemByTitle(office, "Master Suite Refit");
  const photos = (await (await office.get(`/api/work-items/${project.id}`)).json()).photos;
  expect(photos.length, "the sample project has photos").toBeGreaterThan(0);
  const pin = await call(vip, "POST", `/api/photos/${photos[0].photo.id}/callouts`, { x_percent: 40, y_percent: 70, comment: "Please check the window frame" });
  expect(pin.status, pin.text).toBeLessThan(300);
  // With workspaces on, the Office Admin's home counts the clashes its Construction view shows; the sample's
  // Deepwell descaling is a Maintenance item, so the Quiet Day goes over an intrusive Construction one.
  const agenda = await (await office.get("/api/agenda?domain=Construction")).json();
  const descale = agenda.items.find((i: { event_type: string; intrusion_level: string; start_time: string }) =>
    i.event_type !== "VipSpecialOccasion" && ["NoiseHeavy", "UtilityCut"].includes(i.intrusion_level) && Date.parse(i.start_time) > Date.now());
  expect(descale, "the Construction view has an intrusive item ahead").toBeTruthy();
  const quiet = await call(vip, "POST", "/api/agenda/quiet-day", { title: `Garden Lunch ${TAG}`, description: "", start_time: new Date(Date.parse(descale.start_time) - 3_600_000).toISOString(), end_time: new Date(Date.parse(descale.end_time) + 3_600_000).toISOString() });
  expect(quiet.status, quiet.text).toBeLessThan(300);

  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/");
  await expect(page.locator("main h1").first()).toHaveText("Operations overview");
  const main = page.locator("main");
  // The full sample has everything in place, so there is no setup checklist.
  await expect(page.getByTestId("setup-checklist")).toHaveCount(0);
  // Stat tiles.
  for (const label of ["Crew on site", "Owner notes to answer", "Reports to review", "Equipment down"]) await expect(main).toContainText(label);
  // Quick actions.
  for (const label of ["Move equipment", "Report breakdown", "Report an issue"]) await expect(main.getByRole("link", { name: label })).toBeVisible();
  // The Quiet Day alert, and the owner's note to answer.
  await expect(page.getByTestId("quiet-day-alert")).toContainText("must move for the owner's Quiet Day");
  await expect(page.getByTestId("owner-notes")).toContainText("Owner notes to answer");
  await expect(page.getByTestId("owner-notes")).toContainText("Please check the window frame");
  // Active jobs.
  await expect(main.getByRole("heading", { name: "Active jobs" })).toBeVisible();
  expect(await page.getByTestId("job-row").count()).toBeGreaterThan(0);
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-238-17: pool, elevator and utility equipment print their log sheets (SM-F08, SM-F09, SM-F10)", async ({ page }) => {
  const assets = (await (await office.get("/api/assets")).json()).assets.filter((a: { is_retired: boolean }) => !a.is_retired).slice(0, 3);
  expect(assets).toHaveLength(3);
  const kinds: [string, string][] = [["Pool", "SM-F08"], ["Elevator", "SM-F09"], ["Genset", "SM-F10"]];
  for (const [i, [kind]] of kinds.entries()) {
    const card = await (await office.get(`/api/maintenance/assets/${assets[i].id}`)).json();
    const saved = await office.put(`/api/maintenance/assets/${assets[i].id}/profile`, { data: { asset_id: assets[i].id, kind, indoor: false, contractor: "Synthetic contractor", version: card.profile ? card.profile.version : 0 } });
    expect(saved.ok(), await saved.text()).toBeTruthy();
  }
  const problems = watch(page);
  for (const [i, [, code]] of kinds.entries()) {
    await openAs(page, "OfficeAdmin", "/maintenance/equipment-care");
    await page.locator(`[data-testid=ec-asset][data-name="${assets[i].name}"]`).getByTestId("ec-open").click();
    await page.getByTestId("ec-print-log").click();
    const sheet = page.frameLocator("[data-testid=maint-print-frame]");
    await expect(sheet.getByText(code).first()).toBeVisible();
    await expect(sheet.getByText(assets[i].name).first()).toBeVisible();
  }
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-292-04: Monthly Attendance shows the month, the people and the days, with today's mark", async ({ page }) => {
  // The sample estate has no workforce; load a small synthetic one, as spec 09 does.
  const backup = { version: 11, workers: [
    { aNumber: "691", name: "Attendance One", groupRole: "Member", projectGroup: "Team A", trade: "Mason", dailyStatus: "Present" },
    { aNumber: "692", name: "Attendance Two", groupRole: "Member", projectGroup: "Team A", trade: "Painter", dailyStatus: "Present" },
  ] };
  const loaded = await office.post("/api/workforce/import?file_name=attendance.json&mode=Merge", { data: Buffer.from(JSON.stringify(backup)), headers: { "content-type": "application/octet-stream" } });
  expect(loaded.ok(), await loaded.text()).toBeTruthy();
  const workers = (await (await office.get("/api/workers")).json()).filter((w: { archived: boolean }) => !w.archived);
  expect(workers.length, "the workforce has people").toBeGreaterThan(0);
  const worker = workers[0];
  const marked = await office.put(`/api/workers/${worker.id}/status`, { data: { status: "Absent", reason: "Synthetic check" } });
  expect(marked.ok(), await marked.text()).toBeTruthy();
  const now = new Date();
  const [y, m, today] = [now.getFullYear(), now.getMonth() + 1, now.getDate()];
  const month = `${y}-${String(m).padStart(2, "0")}`;
  const problems = watch(page);
  await openAs(page, "OfficeAdmin", "/operations");
  await page.getByTestId("tab-Monthly Attendance").click();
  await expect(page.getByTestId("att-month")).toHaveValue(month);
  const sheet = page.getByTestId("attendance-sheet");
  await expect(sheet).toBeVisible();
  // The days: a name column and one column per day of the month.
  await expect(sheet.locator("thead th")).toHaveCount(new Date(y, m, 0).getDate() + 1);
  // The people: every active person has a row, and today's mark for the absent one is an A.
  await expect(sheet.locator("tbody tr")).toHaveCount(workers.length);
  const row = sheet.locator("tbody tr").filter({ hasText: worker.name }).first();
  await expect(row.locator("td").nth(today)).toHaveText("A");
  // Another month has its own number of days.
  const previous = new Date(y, m - 2, 1);
  await page.getByTestId("att-month").fill(`${previous.getFullYear()}-${String(previous.getMonth() + 1).padStart(2, "0")}`);
  await expect(sheet.locator("thead th")).toHaveCount(new Date(previous.getFullYear(), previous.getMonth() + 1, 0).getDate() + 1);
  expect(problems, problems.join("\n")).toEqual([]);
});

test("PHASE_04 parked item (HOST-434-08): the handover report lists the zone's built-in equipment, and says it joins the maintenance schedule", async ({ page }) => {
  const assets = (await (await office.get("/api/assets")).json()).assets;
  const fixed = assets.find((a: { mobility: string; is_retired: boolean }) => a.mobility === "FixedInfrastructure" && !a.is_retired);
  expect(fixed, "the sample has built-in equipment").toBeTruthy();
  const made = await makeProject(`Equipment handover ${TAG}`, Date.now() + 10 * DAY, ONE, fixed.current_area_id);
  const done = await finish((await detailOf(made.id)).phases[0].id);
  expect(done.handover_created).toBe(true);
  const report = (await detailOf(made.id)).handover;
  expect(report.handed_over_assets.map((a: { name: string }) => a.name), "the zone's built-in equipment is the list").toContain(fixed.name);
  const problems = watch(page);
  await openAs(page, "VipClient", `/handover/${made.id}`);
  const shown = page.getByTestId("handover-report");
  await expect(shown).toContainText("Equipment handed over");
  await expect(shown).toContainText("These built-in systems now join this zone's permanent maintenance schedule.");
  await expect(shown).toContainText(fixed.name);
  expect(problems, problems.join("\n")).toEqual([]);
});

test("HOST-230-03 (checklist): a fresh installation's staff home shows the setup checklist", async ({ page }) => {
  // Last, on its own: this leaves a fresh installation (afterAll puts the sample back).
  resetDatabaseEmpty();
  await completeSetup();
  const problems = watch(page);
  const login = await page.request.post("/api/auth/login", { data: { username: "first.admin", password: SETUP_PASSWORD } });
  expect(login.ok(), await login.text()).toBeTruthy();
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.getByTestId("setup-checklist")).toBeVisible();
  await expect(page.getByTestId("setup-step")).toHaveCount(5);
  await expect(page.getByTestId("setup-checklist")).toContainText(/\d of 5 done/);
  await expect(page.getByTestId("setup-checklist")).toContainText("Set up your estate");
  expect(problems, problems.join("\n")).toEqual([]);
});
