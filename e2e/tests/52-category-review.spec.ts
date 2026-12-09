/** The General Maintenance category-review panel (Settings > Workspaces) in both designs. */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, resetDatabase, signInPage, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

let office: APIRequestContext;
let pending: { record_id: string; title: string }[];

async function setLook(design: "Classic" | "GoldenGate") {
  const res = await office.put("/api/auth/appearance", { data: { design, color: "Light", window: "FullScreen" } });
  expect(res.status(), await res.text()).toBe(204);
}

async function setWorkspaces(on: boolean) {
  const settings = await (await office.get("/api/settings")).json();
  const res = await office.put("/api/settings", { data: { ...settings, workspaces_enabled: on } });
  expect(res.ok(), await res.text()).toBeTruthy();
}

/** Script errors, console errors and failed API calls on the page. */
function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && problems.push(`console error: ${m.text()}`));
  page.on("response", (r) => r.url().includes("/api/") && r.status() >= 400 && problems.push(`${r.status()} ${new URL(r.url()).pathname}`));
  return problems;
}

async function openWorkspacesTab(page: Page) {
  await page.goto("/settings");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await page.getByTestId("tab-Workspaces").click();
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  await setWorkspaces(true);
  expect((await office.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).ok()).toBeTruthy();
  // Reactive repairs placed in Maintenance wait for a category decision (classification.rs).
  for (const title of ["Elevator 2 Repair", "Generator Recalibration"]) {
    const items = await (await office.get("/api/work-items")).json();
    const w = items.find((x: { title: string }) => x.title === title);
    const r = await office.post("/api/workspaces/classify", { data: { table_name: "work_items", record_id: w.id, domain: "Maintenance", reason: "Maintenance contractor repair" } });
    expect(r.ok(), await r.text()).toBeTruthy();
  }
  pending = await (await office.get("/api/maintenance/category-reviews")).json();
  expect(pending.length).toBeGreaterThanOrEqual(2);
});

test.afterAll(async () => {
  await setLook("Classic");
  await setWorkspaces(false);
  await office.dispose();
});

for (const [index, design, attr] of [[0, "Classic", "classic"], [1, "GoldenGate", "golden-gate"]] as const) {
  test(`[critique-spec52] the category-review panel shows a pending repair and clears it once General is accepted (${design})`, async ({ page }) => {
    await setLook(design);
    const problems = watch(page);
    await signInPage(page, "OfficeAdmin");
    await openWorkspacesTab(page);
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(attr);
    const panel = page.getByTestId("maintenance-category-review");
    await expect(panel).toBeVisible();
    const row = panel.getByTestId("maintenance-category-review-row").filter({ hasText: pending[index].title });
    await expect(row).toBeVisible();
    await row.getByRole("textbox").fill("Confirmed against the General Maintenance contract");
    await row.getByRole("button", { name: "Confirm General Maintenance" }).click();
    await expect(row).toHaveCount(0);
    expect((await (await office.get("/api/maintenance/category-reviews")).json()).map((r: { record_id: string }) => r.record_id)).not.toContain(pending[index].record_id);
    expect(problems, problems.join("\n")).toEqual([]);
  });
}

test("[critique-spec52] the panel shows nothing while the Workspaces module is off", async ({ page }) => {
  await setWorkspaces(false);
  await signInPage(page, "OfficeAdmin");
  await openWorkspacesTab(page);
  await expect(page.getByTestId("workspace-review-row").or(page.getByText("Workspace review")).first()).toBeVisible();
  await expect(page.getByTestId("maintenance-category-review")).toHaveCount(0);
  await setWorkspaces(true);
});
