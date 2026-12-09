import { expect, openAs, resetDatabase, test } from "./helpers";

const PNG = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

test.describe.configure({ mode: "serial" });
test.beforeAll(() => resetDatabase());

let root: string, child: string, worker: any;
const workerForm = (name: string, a: string) => ({
  name, a_number: a, phone: "", trade: "Mason", department: "Job-site Construction",
  area: "", project_group: "", group_role: "Member", status: "Present", archived: false,
});
const profile = async (request: any) => (await request.get(`/api/workers/${worker.id}/profile`)).json();

test("map zones appear in Workforce before anyone is assigned", async ({ page, request }) => {
  const parent = await request.post("/api/estate/areas", { data: {
    name: "Deployment Garden", parent_id: null, zone_class: "Recreational",
    polygon_points: [{ x: 2, y: 2 }, { x: 30, y: 2 }, { x: 30, y: 30 }, { x: 2, y: 30 }],
  } });
  expect(parent.ok(), await parent.text()).toBeTruthy();
  root = (await parent.json()).id;
  const sub = await request.post("/api/estate/areas", { data: {
    name: "Nursery", parent_id: root, zone_class: "Recreational",
    polygon_points: [{ x: 4, y: 4 }, { x: 12, y: 4 }, { x: 12, y: 12 }, { x: 4, y: 12 }],
  } });
  expect(sub.ok(), await sub.text()).toBeTruthy();
  child = (await sub.json()).id;
  await openAs(page, "OfficeAdmin", "/workforce");
  await page.getByTestId("tab-Areas & zones").click();
  await expect(page.locator("main")).toContainText("Deployment Garden");
  await expect(page.locator("main")).toContainText("Nursery");
});

test("volunteer profile saves deployability and a canonical sub-zone, including map renames", async ({ page, request }) => {
  const response = await request.post("/api/workers", { data: workerForm("UI Deployment Volunteer", "99001") });
  expect(response.ok(), await response.text()).toBeTruthy();
  worker = await response.json();
  expect(worker.deployable_to_jobsites).toBe(true);
  await openAs(page, "OfficeAdmin", "/personnel");
  const row = page.getByTestId("worker-row").filter({ hasText: "UI Deployment Volunteer" });
  await row.getByTestId("profile-worker").click();
  await page.getByTestId("ptab-trade").click();
  await expect(page.getByTestId("pf-assignedZoneId")).toHaveCount(0);
  await page.getByTestId("pf-deployableToJobsites").uncheck();
  await page.getByTestId("pf-assignedZoneId").selectOption(child);
  await page.getByTestId("profile-save").click();
  await expect.poll(async () => (await profile(request)).assignedZoneId).toBe(child);
  expect((await profile(request)).deployableToJobsites).toBe(false);
  expect((await request.put(`/api/estate/areas/${root}`, { data: { name: "Deployment East Garden" } })).ok()).toBeTruthy();
  await page.reload();
  await row.getByTestId("profile-worker").click();
  await page.getByTestId("ptab-trade").click();
  await expect(page.getByTestId("pf-deployableToJobsites")).not.toBeChecked();
  await expect(page.getByTestId("pf-assignedZoneId")).toHaveValue(child);
  await expect(page.getByTestId("pf-assignedZoneId").locator(`option[value="${child}"]`)).toContainText("Deployment East Garden › Nursery");
  await page.getByTestId("pf-deployableToJobsites").check();
  await page.getByTestId("profile-save").click();
  await expect.poll(async () => (await profile(request)).deployableToJobsites).toBe(true);
  expect((await profile(request)).assignedZoneId).toBeNull();
});

test("new-volunteer form includes deployment and hierarchy selectors", async ({ page, request }) => {
  await openAs(page, "OfficeAdmin", "/personnel");
  await page.getByTestId("add-worker").click();
  await page.getByTestId("worker-name").fill("UI Nursery Volunteer");
  await page.getByTestId("worker-a-number").fill("99002");
  await page.getByTestId("worker-deployableToJobsites").uncheck();
  await page.getByTestId("worker-assignedZoneId").selectOption(child);
  await page.getByTestId("save-worker").click();
  await expect.poll(async () => {
    const people = await (await request.get("/api/workers")).json();
    return people.find((w: any) => w.a_number === "99002")?.assigned_zone_id;
  }).toBe(child);
});

test("deployability totals follow the checkbox independently of department", async ({ page, request }) => {
  expect((await request.put(`/api/workers/${worker.id}/profile`, { data: { department: "Residential Only", deployableToJobsites: true } })).ok()).toBeTruthy();
  const people = (await (await request.get("/api/workers")).json()).filter((w: any) => !w.archived);
  const deployable = people.filter((w: any) => w.status === "Present" && w.deployable_to_jobsites).length;
  await openAs(page, "OfficeAdmin", "/workforce");
  await page.getByTestId("tab-Departments").click();
  const departments = page.frameLocator('[data-testid="s5-page-departments"]');
  await expect(departments.locator("#dist-deployability-banner")).toContainText(`${deployable} of ${people.length}`);
});

test("work areas retain map identity through renames and invalid deployment zones are rejected", async ({ request }) => {
  const assigned = await request.put(`/api/workers/${worker.id}/profile`, { data: { workAreaId: child } });
  expect(assigned.ok(), await assigned.text()).toBeTruthy();
  const inferred = await request.post("/api/workers", { data: { ...workerForm("UI Canonical Area Volunteer", "99003"), area: "Deployment East Garden › Nursery" } });
  expect(inferred.ok(), await inferred.text()).toBeTruthy();
  const inferredWorker = await inferred.json();
  expect(inferredWorker.work_area_id).toBe(child);
  expect((await request.put("/api/workforce/records/project_groups_meta/areas", { data: { "Nursery Team": "Deployment East Garden › Nursery" } })).ok()).toBeTruthy();
  expect((await request.put(`/api/estate/areas/${child}`, { data: { name: "Seedling House" } })).ok()).toBeTruthy();
  const people = await (await request.get("/api/workers")).json();
  const current = people.find((w: any) => w.id === worker.id);
  expect(current.work_area_id).toBe(child);
  expect(current.area).toBe("Deployment East Garden › Seedling House");
  expect(people.find((w: any) => w.id === inferredWorker.id).area).toBe(current.area);
  const groups = await (await request.get("/api/workforce/records/project_groups_meta")).json();
  expect(groups.find((g: any) => g.id === "areas")["Nursery Team"]).toBe(current.area);
  expect((await request.put(`/api/workers/${worker.id}/profile`, { data: { workAreaId: null } })).ok()).toBeTruthy();
  const cleared = await profile(request);
  expect(cleared.workAreaId).toBeNull();
  expect(cleared.area).toBe("");
  expect((await request.put(`/api/workers/${worker.id}/profile`, { data: { deployableToJobsites: false, assignedZoneId: "invalid" } })).status()).toBe(400);
  expect((await request.put(`/api/estate/areas/${root}`, { data: { is_archived: true } })).ok()).toBeTruthy();
  expect((await request.put(`/api/workers/${worker.id}/profile`, { data: { deployableToJobsites: false, assignedZoneId: child } })).status()).toBe(400);
  expect((await request.put(`/api/estate/areas/${root}`, { data: { is_archived: false } })).ok()).toBeTruthy();
});

test("tonight's roster: 10 people per column, Service 5's area order, photos, one column on phones", async ({ page, request }) => {
  const date = new Date();
  const today = new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 10);
  // One rostered person on file with a photo; the rest are known only by A#.
  // (A# 991xx: earlier tests here already use 99001-99003.)
  const backup = { version: 11, workers: [{ aNumber: "99101", name: "Roster Photo", trade: "Mason", dailyStatus: "Present" }] };
  expect((await request.post("/api/workforce/import?file_name=roster.json&mode=Merge", { data: Buffer.from(JSON.stringify(backup)), headers: { "content-type": "application/octet-stream" } })).ok()).toBeTruthy();
  const pictured = (await (await request.get("/api/workers")).json()).find((w: any) => w.a_number === "99101");
  expect((await request.put(`/api/workers/${pictured.id}/profile`, { data: { photoUrl: PNG } })).ok()).toBeTruthy();
  expect((await request.put("/api/workforce/records/duty_areas/ui-roster", { data: { name: "UI Roster Gate" } })).ok()).toBeTruthy();
  expect((await request.put("/api/workforce/records/duty_areas/ui-roster-cc", { data: { name: "CC | UI Water", color: "#ef4444" } })).ok()).toBeTruthy();
  const gate = Array.from({ length: 11 }, (_, i) => ({ areaId: "ui-roster", aNumber: String(99101 + i) }));
  expect((await request.put(`/api/workforce/records/duty_schedules/${today}`, { data: {
    dateStr: today, assignments: [...gate, { areaId: "ui-roster-cc", aNumber: "99112" }],
  } })).ok()).toBeTruthy();
  await openAs(page, "OfficeAdmin", "/workforce/dashboard");
  const roster = page.getByTestId("wf-tonight");
  const grid = roster.getByTestId("wf-tonight-grid");
  await expect(grid.getByTestId("wf-tonight-person")).toHaveCount(12);
  const columns = () => grid.evaluate(el => getComputedStyle(el).gridTemplateColumns.split(" ").length);
  expect(await columns()).toBe(2);
  // CC areas first; 10 people in the left column, the gate continuing on the right under its own header.
  const [left, right] = [grid.locator(":scope > div").nth(0), grid.locator(":scope > div").nth(1)];
  await expect(left.getByTestId("wf-tonight-person")).toHaveCount(10);
  await expect(right.getByTestId("wf-tonight-person")).toHaveCount(2);
  await expect(left.getByTestId("wf-tonight-area").first()).toHaveText(/CC \| UI Water\s*1/);
  await expect(right.getByTestId("wf-tonight-area")).toHaveText(/UI Roster Gate\s*11/);
  expect(await left.getByTestId("wf-tonight-person").first().evaluate(el => getComputedStyle(el).backgroundColor)).not.toBe("rgba(0, 0, 0, 0)");
  // The person's photo beside the name.
  await expect(grid.getByTestId("wf-tonight-person").filter({ hasText: "Roster Photo" }).getByTestId("worker-photo")).toBeVisible();
  // On wide screens, to the right of this week's absentees and the wider of the two, tops aligned; the stale-task alerts below both.
  const [absentees, stale] = [page.getByTestId("wf-absentees"), page.getByTestId("wf-stale")];
  const [a, t, s] = [(await absentees.boundingBox())!, (await roster.boundingBox())!, (await stale.boundingBox())!];
  expect(Math.abs(t.y - a.y)).toBeLessThanOrEqual(1);
  expect(t.x).toBeGreaterThan(a.x + a.width);
  expect(t.width / (t.width + a.width)).toBeGreaterThan(0.55);
  expect(s.y).toBeGreaterThan(Math.max(a.y + a.height, t.y + t.height));
  // The stale-task alerts fill their own row.
  expect(s.width).toBeGreaterThan(a.width + t.width);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(columns).toBe(1);
  const [ap, tp, sp] = [(await absentees.boundingBox())!, (await roster.boundingBox())!, (await stale.boundingBox())!];
  expect(tp.y).toBeGreaterThanOrEqual(ap.y + ap.height); // stacked on phones
  expect(sp.y).toBeGreaterThanOrEqual(tp.y + tp.height);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(1);
  await page.getByTestId("wf-tonight-next").click();
  await expect(roster).toContainText("No duty roster for this night.");
  await page.getByTestId("wf-tonight-today").click();
  await expect(grid.getByTestId("wf-tonight-person")).toHaveCount(12);
  await page.getByTestId("wf-tonight-manage").click();
  await expect(page).toHaveURL(/\/operations$/);
  await expect(page.getByTestId("s5-page-duty")).toBeVisible();
});
