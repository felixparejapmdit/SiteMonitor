/** Phase08 coverage: every paper-form print that exists is opened from a seeded
 * record and checked for its form number and serial (D-60). F02 has no print.
 * A routine project stays a work item and the breakdown flow and Equipment
 * Care read one asset status (D-59). */
import { APIRequestContext, APIResponse, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor, workItemByTitle, User } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const NIL = "00000000-0000-0000-0000-000000000000";
let office: APIRequestContext;
let ana: User;
let area: string;
let pool: { id: string; name: string };

async function ok(p: Promise<APIResponse>) {
  const r = await p;
  expect(r.ok(), await r.text()).toBeTruthy();
  return r.status() === 204 ? undefined : r.json();
}
/** The local calendar day `n` days from today, as YYYY-MM-DD. */
const day = (n: number) => {
  const d = new Date(Date.now() + n * 86_400_000);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();
const frameOf = (page: Page) => page.frameLocator("[data-testid=maint-print-frame]");

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } }));
  await ok(office.post("/api/settings/sample-data", { data: CONFIRM.sampleData }));
  ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  // The Office Admin role default has no maintenance permission (shared/src/access.rs); these are the grants the forms need.
  const granted = ["ViewMaintenance", "ViewIncidents", "ManageIncidents", "ManageIssues", "EncodeInspections", "ReviewInspections", "IssueForms", "ManageInspectionTemplates", "ManagePlans", "RecordReadings", "AssignWork", "LogWork", "AssignMonitors"];
  await ok(office.put("/api/access", { data: { changes: [{ user_id: admin.id, access: { granted, revoked: [] } }] } }));
  const assets = (await ok(office.get("/api/assets"))).assets.filter((a: { is_retired: boolean }) => !a.is_retired);
  pool = { id: assets[0].id, name: assets[0].name };
});

test.afterAll(async () => {
  const settings = await ok(office.get("/api/settings"));
  await ok(office.put("/api/settings", { data: { ...settings, workspaces_enabled: false } }));
  await office.dispose();
});

test("SM-F01: an issued inspection form prints from the register with its serial", async ({ page }) => {
  const template = (await ok(office.get("/api/maintenance/templates"))).find((t: { form_code: string }) => t.form_code === "SM-F01");
  await ok(office.post(`/api/maintenance/templates/${template.id}/publish`));
  await ok(office.post("/api/maintenance/schedules", { data: { id: NIL, template_slug: template.slug, area_id: area, frequency: "Daily", due_time: "16:55", starts_on: day(0) } }));
  await ok(office.post("/api/maintenance/occurrences/generate", { data: { from: day(0), to: day(0) } }));
  const occ = (await ok(office.get(`/api/maintenance/occurrences?from=${day(0)}&to=${day(0)}`))).find((o: { template_id: string }) => o.template_id === template.id);
  const [printed] = await ok(office.post("/api/maintenance/forms/issue", { data: { occurrence_ids: [occ.id] } }));
  const serial: string = printed.form.serial;
  expect(serial).toMatch(/^SM-F01-\d{4}-\d{6}$/);

  await openAs(page, "OfficeAdmin", "/maintenance/forms");
  await page.getByTestId("mf-tab-Register").click();
  await page.locator(`[data-testid=form-row][data-serial="${serial}"]`).getByTestId("form-print").click();
  await expect(frameOf(page).getByText(/SM-F01/).first()).toBeVisible();
  await expect(frameOf(page).getByText(serial).first()).toBeVisible();
});

test("SM-F03: a recorded zone consolidation prints from the Zone consolidation tab", async ({ page }) => {
  await ok(office.post("/api/maintenance/consolidations", { data: { area_id: area, period_from: day(0), period_to: day(0), zone_monitor_name: "Zone monitor A", unresolved_risks: "", endorsement: "Checked", submitted_at: new Date().toISOString() } }));

  await openAs(page, "OfficeAdmin", "/maintenance/forms");
  await page.getByTestId("mf-tab-Zone consolidation").click();
  await page.getByTestId("f03-row").first().getByTestId("f03-print").click();
  await expect(frameOf(page).getByText(/SM-F03/).first()).toBeVisible();
  await expect(frameOf(page).getByText("Zone Consolidation").first()).toBeVisible();
});

test("SM-F04, SM-F05 and SM-F06: a work order prints its packet under its WO number", async ({ page }) => {
  const concern = await ok(office.post("/api/maintenance/concerns", { data: { area_id: area, title: "Packet check gate", priority: "P3", reporter_name: "Test duty" } }));
  const made = await ok(office.post("/api/maintenance/work-orders", { data: { issue_ids: [concern.id], title: "Packet check" } }));
  const number: string = made.row.wo_number;
  expect(number).toMatch(/^WO-\d{4}-\d{6}$/);

  await openAs(page, "OfficeAdmin", "/maintenance/work-orders");
  await page.locator(`[data-testid=wo-row][data-number="${number}"]`).getByTestId("wo-open").click();
  await page.getByTestId("wo-detail").getByTestId("wo-print").click();
  for (const code of ["SM-F04", "SM-F05", "SM-F06"]) await expect(frameOf(page).getByText(code).first()).toBeVisible();
  await expect(frameOf(page).getByText(number).first()).toBeVisible();
});

test("SM-F07: a night incident prints from the Emergency response page with its number", async ({ page }) => {
  const title = "Printed night incident check";
  const inc = (await ok(office.post("/api/maintenance/incidents", { data: { area_id: area, occurred_at: hoursAgo(1), priority: "P2", reporter_name: "Test duty", description: title } }))).incident;

  await openAs(page, "OfficeAdmin", "/maintenance/emergency");
  await page.getByTestId("inc-row").filter({ hasText: inc.number }).getByTestId("inc-open").click();
  await page.getByTestId("inc-print").click();
  await expect(frameOf(page).getByText("Night Incident").first()).toBeVisible();
  await expect(frameOf(page).getByText(inc.number).first()).toBeVisible();
});

test("SM-F12: a turnover prints from the Emergency response page", async ({ page }) => {
  await ok(office.post("/api/maintenance/turnovers", { data: { area_id: area, outgoing_name: "Print night duty", incoming_name: "Print morning duty", pending_actions: "Print check" } }));

  await openAs(page, "OfficeAdmin", "/maintenance/emergency");
  await page.getByTestId("er-tab-Turnover").click();
  await page.getByTestId("to-row").filter({ hasText: "Print night duty" }).getByTestId("to-print").click();
  await expect(frameOf(page).getByText("Daily Turnover").first()).toBeVisible();
  await expect(frameOf(page).getByText(/SM-F12/).first()).toBeVisible();
});

test("SM-F08: the pool log prints from Equipment Care with the equipment profile", async ({ page }) => {
  const card = await ok(office.get(`/api/maintenance/assets/${pool.id}`));
  await ok(office.put(`/api/maintenance/assets/${pool.id}/profile`, { data: { asset_id: pool.id, kind: "Pool", indoor: false, contractor: "Pool contractor", version: card.profile ? card.profile.version : 0 } }));

  await openAs(page, "OfficeAdmin", "/maintenance/equipment-care");
  await page.locator(`[data-testid=ec-asset][data-name="${pool.name}"]`).getByTestId("ec-open").click();
  await page.getByTestId("ec-print-log").click();
  await expect(frameOf(page).getByText("SM-F08").first()).toBeVisible();
  await expect(frameOf(page).getByText(pool.name).first()).toBeVisible();
});

test("SM-F11: a preventive task prints from the Preventive plans tab", async ({ page }) => {
  const title = "Print check pump service";
  await ok(office.post("/api/maintenance/pm/plans", { data: { id: NIL, title, area_id: area, asset_id: pool.id, every_days: 7, window_days: 2, disruptive: false, starts_on: day(0) } }));
  await ok(office.post("/api/maintenance/pm/generate", { data: { from: day(0), to: day(7) } }));

  await openAs(page, "OfficeAdmin", "/maintenance/equipment-care");
  await page.getByTestId("ec-tab-Preventive plans").click();
  await page.getByTestId("pm-task").filter({ hasText: title }).first().getByTestId("pm-print").click();
  await expect(frameOf(page).getByText("SM-F11").first()).toBeVisible();
  await expect(frameOf(page).getByText(title).first()).toBeVisible();
});

test("SM-F02: a concern has no printed form and no print route", async ({ page }) => {
  const title = "Slip check with no print";
  const concern = await ok(office.post("/api/maintenance/concerns", { data: { area_id: area, title, priority: "P3", reporter_name: "Test duty" } }));

  await openAs(page, "OfficeAdmin", "/maintenance/concerns");
  await page.getByTestId("concern-row").filter({ hasText: title }).getByTestId("concern-open").click();
  await expect(page.getByRole("button", { name: /print/i })).toHaveCount(0);
  expect((await office.get(`/api/maintenance/concerns/${concern.id}/print`)).status(), "no F02 print").toBe(404);
});

test("D-59: a routine project stays a work item in its old place; the breakdown flow and Equipment Care read one asset status", async () => {
  const project = await workItemByTitle(office, "Swimming Pool Cleanup");
  const inMaintenance = (await ok(office.get("/api/work-items?domain=Maintenance"))).map((w: { id: string }) => w.id);
  const inConstruction = (await ok(office.get("/api/work-items?domain=Construction"))).map((w: { id: string }) => w.id);
  expect(inMaintenance, "its old place").toContain(project.id);
  expect(inConstruction).not.toContain(project.id);
  expect((await office.get(`/api/work-items/${project.id}`)).ok()).toBeTruthy();
  // Classified General, so it never waits in category review.
  const reviews = await ok(office.get("/api/maintenance/category-reviews"));
  expect(reviews.map((r: { record_id: string }) => r.record_id)).not.toContain(project.id);

  await ok(office.post(`/api/assets/${pool.id}/report-issue`, { data: { health: "BrokenDown", impact: "NoImpact", note: "Pump seal failed on the breakdown form" } }));
  const listed = (await ok(office.get("/api/assets"))).assets.find((a: { id: string }) => a.id === pool.id);
  const card = await ok(office.get(`/api/maintenance/assets/${pool.id}`));
  expect(listed.health).toBe("BrokenDown");
  expect(card.asset.health, "one source for the status").toBe(listed.health);
  expect(card.asset.active_issue_report).toBe("Pump seal failed on the breakdown form");
});
