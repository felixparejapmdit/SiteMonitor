import { expect, openAs, resetDatabase, test } from "./helpers";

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
  await expect(page.getByTestId("wf-deploy")).toContainText("Job-site deployable");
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

test("tonight's roster uses two columns on desktop and one on phones", async ({ page, request }) => {
  const date = new Date();
  const today = new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 10);
  expect((await request.put("/api/workforce/records/duty_areas/ui-roster", { data: { name: "UI Roster Gate" } })).ok()).toBeTruthy();
  expect((await request.put(`/api/workforce/records/duty_schedules/${today}`, { data: {
    dateStr: today, assignments: [{ areaId: "ui-roster", aNumber: "99001" }, { areaId: "ui-roster", aNumber: "99002" }],
  } })).ok()).toBeTruthy();
  await openAs(page, "OfficeAdmin", "/workforce");
  const roster = page.getByTestId("wf-tonight");
  const grid = roster.getByTestId("wf-tonight-grid");
  await expect(grid.getByTestId("wf-tonight-person")).toHaveCount(2);
  const columns = () => grid.evaluate(el => getComputedStyle(el).gridTemplateColumns.split(" ").length);
  expect(await columns()).toBe(2);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(columns).toBe(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(1);
  await page.getByTestId("wf-tonight-next").click();
  await expect(roster).toContainText("No duty roster for this night.");
  await page.getByTestId("wf-tonight-today").click();
  await expect(grid.getByTestId("wf-tonight-person")).toHaveCount(2);
});
