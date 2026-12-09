/**
 * Phase 1A: Construction and Maintenance workspaces. Records are classified on
 * the server (capital projects → Construction, routine maintenance →
 * Maintenance, reactive repairs → admin review), every list and record is
 * checked against the person's workspace permissions, and the switcher only
 * changes what is shown. Off by default: nothing changes until it is switched on.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, expect, openAs, resetDatabase, test, userFor, workItemByTitle } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

async function setWorkspaces(on: boolean) {
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await ctx.get("/api/settings")).json();
  const res = await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: on } });
  if (!res.ok()) throw new Error(`could not switch workspaces: ${await res.text()}`);
  await ctx.dispose();
}

const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
const titles = (items: { title: string }[]) => items.map((w) => w.title);

test.beforeAll(async () => {
  resetDatabase();
  await setWorkspaces(false);
});

test.afterAll(async () => {
  await setWorkspaces(false);
});

test("off by default: pages are unchanged, while the server already classifies every project", async ({ page, request }) => {
  const items = await (await request.get("/api/work-items")).json();
  expect(items).toHaveLength(11);
  const domainOf = (t: string) => items.find((w: { title: string }) => w.title === t).domain;
  expect(domainOf("Rose Garden Gazebo Build")).toBe("Construction");
  expect(domainOf("Swimming Pool Cleanup")).toBe("Maintenance");
  expect(domainOf("Elevator 2 Repair"), "reactive repairs are never guessed").toBeNull();
  const reviews = await (await request.get("/api/workspaces/reviews")).json();
  expect(reviews.filter((r: { status: string }) => r.status === "Pending").map((r: { title: string }) => r.title).sort()).toEqual([
    "Elevator 2 Repair",
    "Generator Recalibration",
  ]);

  await openAs(page, "OfficeAdmin", "/");
  await expect(page.getByTestId("sidebar")).toBeVisible();
  await expect(page.getByTestId("workspace-switcher")).toHaveCount(0);
  await page.goto("/access");
  await expect(page.locator("th").filter({ hasText: "Construction workspace" }).first()).toBeVisible();
  await expect(page.locator("th").filter({ hasText: "Maintenance workspace" }).first()).toBeVisible();
  await expect(page.getByTestId("module-workspaces")).toHaveAttribute("aria-checked", "false");
});

test("switched on: each workspace lists its own work plus shared and unreviewed items", async ({ request }) => {
  await setWorkspaces(true);
  const construction = titles(await (await request.get("/api/work-items?domain=Construction")).json());
  const maintenance = titles(await (await request.get("/api/work-items?domain=Maintenance")).json());
  expect(construction).toContain("Rose Garden Gazebo Build");
  expect(construction).not.toContain("Swimming Pool Cleanup");
  expect(maintenance).toContain("Swimming Pool Cleanup");
  expect(maintenance).not.toContain("Rose Garden Gazebo Build");
  // Unreviewed repairs stay reachable from both until an admin decides.
  expect(construction).toContain("Elevator 2 Repair");
  expect(maintenance).toContain("Elevator 2 Repair");
  // Issues follow their project; the sample's routine-job issue is Maintenance only.
  const issues = (q: string) => request.get(`/api/decisions?domain=${q}`).then((r) => r.json());
  const all = await (await request.get("/api/decisions")).json();
  const c = await issues("Construction");
  const m = await issues("Maintenance");
  expect(c.length + m.length).toBe(all.length);
  expect(m.length).toBeGreaterThan(0);
});

test("the switcher names the open workspace, rescopes the sidebar and is remembered", async ({ page, request }) => {
  await openAs(page, "OfficeAdmin", "/");
  const switcher = page.getByTestId("workspace-switcher");
  await expect(switcher).toBeVisible();
  await expect(page.getByTestId("workspace-Construction")).toHaveAttribute("aria-checked", "true");
  const sidebar = page.getByTestId("sidebar");
  await expect(sidebar).toContainText("Shared services");
  await expect(page).toHaveTitle(/Construction/);

  await page.getByTestId("workspace-Maintenance").click();
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  await expect(page).toHaveTitle(/Maintenance/);
  await expect(sidebar).toContainText("Maintenance");
  const remembered = async () => {
    const me = await (await request.get("/api/auth/me")).json();
    return (me.user ?? me).last_workspace;
  };
  await expect.poll(remembered).toBe("Maintenance");

  await page.reload();
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  // The first load after sign-in is scoped too: no Construction owner notes or jobs on the Maintenance overview.
  const notes = await (await request.get("/api/callouts/open?domain=Maintenance")).json();
  expect(JSON.stringify(notes)).not.toContain("Parking Conversion to Multi-Purpose Hall");
  await expect(page.getByText("Swimming Pool Cleanup").first()).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(page.getByText("Parking Conversion to Multi-Purpose Hall")).toHaveCount(0);
});

test("a link to a project opens the workspace it belongs to", async ({ page, request }) => {
  const pool = await workItemByTitle(request, "Swimming Pool Cleanup");
  await openAs(page, "OfficeAdmin", "/");
  await page.getByTestId("workspace-Construction").click();
  await expect(page.getByTestId("workspace-Construction")).toHaveAttribute("aria-checked", "true");
  await page.goto(`/projects/${pool.id}`);
  await expect(page.getByText("Swimming Pool Cleanup").first()).toBeVisible();
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
});

test("Workforce records and Operations are shared without changing the selected workspace", async ({ page }) => {
  const sidebar = page.getByTestId("sidebar");
  const links = (path: string) => sidebar.locator(`a[href="${path}"]`);
  // Still in Maintenance from the last test: both shared menus remain available.
  await openAs(page, "OfficeAdmin", "/");
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  await expect(sidebar).toContainText("Shared services");
  await expect(links("/workforce").first()).toBeVisible();
  await expect(links("/operations").first()).toBeVisible();
  for (const path of ["/workforce", "/operations"]) {
    await page.goto(path);
    await expect(page).toHaveURL(new RegExp(`${path}$`));
    await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
    await expect(links("/workforce").first()).toBeVisible();
    await expect(links("/operations").first()).toBeVisible();
  }
  await page.getByTestId("workspace-Construction").click();
  await expect(page.getByTestId("workspace-Construction")).toHaveAttribute("aria-checked", "true");
  await expect(page).toHaveURL(/\/operations$/);
  // Match this switch's own save: the Construction PUT above may still be in flight.
  const saved = page.waitForResponse((r) => r.url().endsWith("/api/auth/workspace") && r.request().method() === "PUT" && r.request().postDataJSON()?.domain === "Maintenance");
  await page.getByTestId("workspace-Maintenance").click();
  expect((await saved).status()).toBe(204);
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  await page.reload();
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  await expect(page).toHaveURL(/\/operations$/);
  await expect(links("/workforce").first()).toBeVisible();
  await expect(links("/operations").first()).toBeVisible();
});

test("an admin classifies a reactive repair with a reason; the decision is kept", async ({ page, request }) => {
  const elevator = await workItemByTitle(request, "Elevator 2 Repair");
  // A reason is required, and only admins may classify.
  const noReason = await request.post("/api/workspaces/classify", { data: { table_name: "work_items", record_id: elevator.id, domain: "Maintenance", reason: " " } });
  expect(noReason.status()).toBe(400);
  const jun = await userFor(request, "SiteMonitor", "Jun");
  expect((await request.get("/api/workspaces/reviews", auth(jun.token))).status()).toBe(403);

  await openAs(page, "OfficeAdmin", "/settings");
  await page.getByTestId("tab-Workspaces").click();
  const row = page.getByTestId("workspace-review-row").filter({ hasText: "Elevator 2 Repair" });
  await expect(row).toBeVisible();
  await row.getByTestId("classify-Maintenance").click();
  await expect(page.getByText("Write the reason first").first()).toBeVisible();
  await row.getByTestId("review-reason").fill("Lift contractor repair under the maintenance plan");
  await row.getByTestId("classify-Maintenance").click();
  await expect(page.getByTestId("workspace-review-row").filter({ hasText: "Elevator 2 Repair" })).toHaveCount(0);

  expect((await workItemByTitle(request, "Elevator 2 Repair")).domain).toBe("Maintenance");
  expect(titles(await (await request.get("/api/work-items?domain=Construction")).json())).not.toContain("Elevator 2 Repair");
  const decided = (await (await request.get("/api/workspaces/reviews")).json()).find((r: { title: string }) => r.title === "Elevator 2 Repair");
  expect(decided.status).toBe("Decided");
  expect(decided.decided_domain).toBe("Maintenance");
});

test("without the Maintenance workspace, its records don't exist for that person", async ({ page, request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const save = await request.put("/api/access", { data: { changes: [{ user_id: jun.id, access: { granted: [], revoked: ["AccessMaintenance"] } }] } });
  expect(save.ok(), await save.text()).toBeTruthy();
  const pool = await workItemByTitle(request, "Swimming Pool Cleanup");

  const list = titles(await (await request.get("/api/work-items", auth(jun.token))).json());
  expect(list).not.toContain("Swimming Pool Cleanup");
  expect(list).toContain("Rose Garden Gazebo Build");
  expect((await request.get(`/api/work-items/${pool.id}`, auth(jun.token))).status()).toBe(404);
  expect((await request.post(`/api/work-items/${pool.id}/complete-task`, { ...auth(jun.token), data: {} })).status()).toBe(404);
  expect((await request.put("/api/auth/workspace", { ...auth(jun.token), data: { domain: "Maintenance" } })).status()).toBe(403);
  const map = await (await request.get("/api/estate/map", auth(jun.token))).json();
  expect(JSON.stringify(map)).not.toContain("Swimming Pool Cleanup");

  await openAs(page, "SiteMonitor", "/", "Jun");
  await expect(page.getByTestId("workspace-label")).toContainText("Construction");
  await expect(page.getByTestId("workspace-Maintenance")).toHaveCount(0);

  const restore = await request.put("/api/access", { data: { changes: [{ user_id: jun.id, access: { granted: [], revoked: [] } }] } });
  expect(restore.ok()).toBeTruthy();
});

test("the owner keeps the Showcase: no switcher, and both kinds of work as before", async ({ page, request }) => {
  const victoria = await userFor(request, "VipClient");
  const list = titles(await (await request.get("/api/work-items", auth(victoria.token))).json());
  expect(list).toContain("Swimming Pool Cleanup");
  expect(list).toContain("Rose Garden Gazebo Build");
  await openAs(page, "VipClient", "/");
  await expect(page.getByTestId("workspace-switcher")).toHaveCount(0);
});
