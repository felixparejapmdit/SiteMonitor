/**
 * Job orders at hand: the sidebar's Job Orders button (and J anywhere) while
 * anyone gets job orders, and the print approval rule. Someone who prints job
 * orders without "Approve job orders" asks first; approvers (the Office Admin
 * by default) hear at once and approve or reject in one click; "Print now"
 * appears for that exact batch only once it's approved.
 */
import { APIRequestContext, Browser, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

async function as(role: "OfficeAdmin" | "SiteMonitor" | "VipClient", name?: string) {
  const u = await userFor(undefined as unknown as APIRequestContext, role, name);
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
}

async function pageFor(browser: Browser) {
  return (await browser.newContext({ baseURL: BASE_URL })).newPage();
}

const tomorrow = () => {
  const d = new Date(Date.now() + 86_400_000);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};

test.beforeAll(async () => {
  resetDatabase();
  const admin = await as("OfficeAdmin");
  const sample = await admin.post("/api/settings/sample-data", { data: CONFIRM.sampleData });
  expect(sample.ok(), await sample.text()).toBeTruthy();
  // Jun prints (the print centre) but doesn't approve.
  const jun = (await (await admin.get("/api/access")).json()).users.find((u: { name: string }) => u.name.startsWith("Jun"));
  const save = await admin.put("/api/access", { data: { changes: [{ user_id: jun.id, access: { granted: ["PrintWorkforce"], revoked: [] } }] } });
  expect(save.ok(), await save.text()).toBeTruthy();
  await admin.dispose();
});

test("the Job Orders button sits under the header, and it or J opens job orders", async ({ page }) => {
  await openAs(page, "OfficeAdmin");
  const sidebar = page.getByTestId("sidebar");
  const quick = sidebar.getByTestId("jo-quick");
  await expect(quick).toBeVisible();
  await expect(quick).toContainText("Job Orders");
  await expect(quick.locator("kbd")).toHaveText("J");
  const [q, menu] = [await quick.boundingBox(), await sidebar.getByRole("navigation", { name: "Main" }).boundingBox()];
  expect(q!.y, "above the menu").toBeLessThan(menu!.y);
  expect(q!.width, "full width").toBeGreaterThan(180);

  // Typing a j in a field never navigates.
  await page.keyboard.press("Control+k");
  await page.keyboard.type("j");
  await expect(page).not.toHaveURL(/\/operations/);
  await page.keyboard.press("Escape");

  // Someone who encodes lands in the encoder, on Today.
  await page.keyboard.press("j");
  await expect(page).toHaveURL(/\/operations$/);
  await expect(page.getByTestId("encoder")).toBeVisible();
  await expect(page.getByTestId("encoder-today")).toHaveAttribute("aria-pressed", "true");
  // An approver prints the slip's job orders without asking.
  await expect(page.getByTestId("enc-needs-approval")).toHaveCount(0);
  await page.getByTestId("enc-print-this").click();
  await expect(page.getByTestId("enc-print").getByTestId("jo-toolbar")).toBeVisible();
  await expect(page.getByTestId("s5-print-now")).toBeVisible();
  await expect(page.getByTestId("jo-approval")).toHaveCount(0);

  await page.goto("/");
  await sidebar.getByTestId("jo-quick").click();
  await expect(page).toHaveURL(/\/operations$/);
  await expect(page.getByTestId("encoder")).toBeVisible();
});

test("someone who doesn't approve asks first; the approver hears at once and approves in one click", async ({ browser }) => {
  const office = await pageFor(browser);
  await openAs(office, "OfficeAdmin");
  await expect(office.getByTestId("jo-approvals")).toHaveCount(0);

  const jun = await pageFor(browser);
  await openAs(jun, "SiteMonitor", "/", "Jun");
  await jun.getByTestId("sidebar").getByTestId("jo-quick").click();
  await expect(jun.getByTestId("jo-toolbar")).toBeVisible();
  await expect(jun.getByTestId("s5-print-now"), "no printing before approval").toHaveCount(0);
  await jun.getByTestId("jo-ask").click();
  await expect(jun.getByTestId("jo-status")).toHaveText("Waiting for approval");
  await expect(jun.getByTestId("s5-print-now")).toHaveCount(0);

  // The approver: a toast, the banner and the button's count, without reloading.
  const banner = office.getByTestId("jo-approvals");
  await expect(banner).toBeVisible();
  await expect(banner.getByTestId("jo-pending")).toHaveCount(1);
  await expect(banner).toContainText("Jun");
  await expect(office.getByText("Job orders to approve")).toBeVisible();
  await expect(office.getByTestId("sidebar").getByTestId("jo-quick-count")).toHaveText("1");
  await banner.getByTestId("jo-approve").click();
  await expect(banner).toHaveCount(0);

  // The asker: told, and now it prints.
  await expect(jun.getByTestId("jo-status")).toHaveText("Approved");
  await expect(jun.getByText("Your job orders were approved")).toBeVisible();
  await expect(jun.getByTestId("s5-print-now")).toBeVisible();
  // A different batch (another date) needs its own approval.
  await jun.getByTestId("print-date").fill("2030-01-02");
  await expect(jun.getByTestId("jo-ask")).toBeVisible();
  await expect(jun.getByTestId("s5-print-now")).toHaveCount(0);
  await office.context().close();
  await jun.context().close();
});

test("a rejected batch stays unprintable; the server holds to who may decide", async ({ page }) => {
  const [admin, jun, ana, vip, anon] = [await as("OfficeAdmin"), await as("SiteMonitor", "Jun"), await as("SiteMonitor", "Ana"), await as("VipClient"), await pwRequest.newContext({ baseURL: BASE_URL })];
  const batch = { ids: [], date: tomorrow(), mode: "by-signatory", sig: "" };
  const asked = await jun.post("/api/job-orders/requests", { data: batch });
  expect(asked.ok(), await asked.text()).toBeTruthy();
  const r = await asked.json();
  expect(r.status).toBe("Pending");
  expect((await (await jun.post("/api/job-orders/requests", { data: batch })).json()).id, "asking again returns the same request").toBe(r.id);

  expect((await jun.post(`/api/job-orders/requests/${r.id}/approve`)).status(), "no approving your own").toBe(403);
  // Given the grant afterwards, she still can't decide her own request (B6).
  const access = (granted: string[]) => admin.put("/api/access", { data: { changes: [{ user_id: r.requested_by, access: { granted, revoked: [] } }] } });
  expect((await access(["PrintWorkforce", "ApproveJobOrders"])).ok()).toBeTruthy();
  const own = await jun.post(`/api/job-orders/requests/${r.id}/approve`);
  expect(own.status(), "not even with the grant").toBe(403);
  expect(await own.text()).toContain("Someone other than the person who asked");
  expect((await access(["PrintWorkforce"])).ok(), "back to printing only (beforeAll)").toBeTruthy();
  expect((await ana.get("/api/job-orders")).status(), "no print permission").toBe(403);
  expect((await vip.get("/api/job-orders")).status()).toBe(403);
  expect((await vip.post("/api/job-orders/requests", { data: batch })).status()).toBe(403);
  expect((await anon.get("/api/job-orders")).status()).toBe(401);
  expect((await jun.post("/api/job-orders/requests", { data: { ...batch, mode: "everything" } })).status()).toBe(400);

  const rejected = await admin.post(`/api/job-orders/requests/${r.id}/reject`);
  expect(rejected.ok(), await rejected.text()).toBeTruthy();
  expect((await rejected.json()).status).toBe("Rejected");
  expect((await admin.post(`/api/job-orders/requests/${r.id}/approve`)).status(), "decided once").toBe(409);
  const mine = await (await jun.get("/api/job-orders")).json();
  expect(mine.available).toBeGreaterThan(0);
  expect(mine.requests.every((x: { requested_by: string }) => x.requested_by === r.requested_by), "only her own").toBeTruthy();

  // In the print view: asked (with what the job orders say), then rejected.
  await openAs(page, "SiteMonitor", "/", "Jun");
  await page.keyboard.press("j");
  await page.getByTestId("print-by").selectOption("by-signatory");
  await page.getByTestId("jo-ask").click();
  await expect(page.getByTestId("jo-status")).toHaveText("Waiting for approval");
  const waiting = (await (await admin.get("/api/job-orders")).json()).requests.find((x: { status: string }) => x.status === "Pending");
  expect((await admin.post(`/api/job-orders/requests/${waiting.id}/reject`)).ok()).toBeTruthy();
  await expect(page.getByTestId("jo-status")).toHaveText("Not approved");
  await expect(page.getByTestId("jo-ask")).toBeVisible();
  await expect(page.getByTestId("s5-print-now")).toHaveCount(0);
  for (const c of [admin, jun, ana, vip, anon]) await c.dispose();
});

const label = (offset: number) =>
  new Date(Date.now() + offset * 86_400_000).toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" });

test("the encoder: Today and Tomorrow, zone quick-fill, and typed work kept by the shortcuts", async ({ page }) => {
  const admin = await as("OfficeAdmin");
  const people = async () => (await admin.get("/api/workers")).json();
  await openAs(page, "OfficeAdmin");
  await page.keyboard.press("j");
  const enc = page.getByTestId("encoder");
  await expect(page.getByTestId("encoder-today")).toContainText(`Today${label(0)}`);
  await expect(page.getByTestId("encoder-tomorrow")).toContainText(`Tomorrow${label(1)}`);
  await page.getByTestId("encoder-tomorrow").click();
  await expect(page.getByTestId("encoder-tomorrow")).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByTestId("encoder-today")).toHaveAttribute("aria-pressed", "false");

  // Zone, then sub-zone, fill the common area with the map's own label.
  await enc.getByTestId("enc-master-zone").selectOption({ label: "Main Residence 1" });
  await expect(enc.getByTestId("enc-master-area")).toHaveValue("Main Residence 1");
  await enc.getByTestId("enc-master-subzone").selectOption({ label: "South Wing › Library" });
  const library = "Main Residence 1 › South Wing › Library";
  await expect(enc.getByTestId("enc-master-area")).toHaveValue(library);
  await enc.getByTestId("enc-master-task").fill("Fix the shelves");
  await enc.getByTestId("enc-overwrite").check();
  await enc.getByTestId("enc-fill").click();
  await expect.poll(async () => (await people()).filter((w: any) => w.tomorrow === "Fix the shelves").length).toBeGreaterThan(0);
  expect((await people()).filter((w: any) => w.tomorrow === "Fix the shelves").every((w: any) => w.tomorrow_area === library)).toBeTruthy();
  expect((await people()).some((w: any) => w.task === "Fix the shelves"), "today's tasks untouched").toBeFalsy();

  // Typed but still in the field: Ctrl+Enter saves it and moves to the next slip.
  await expect(enc.getByTestId("enc-slip-pos")).toContainText("Slip 1 of");
  await enc.locator("[data-testid=enc-slip-row] [data-testid=enc-specificTask]:enabled").first().fill("Typed then Ctrl+Enter");
  await page.keyboard.press("Control+Enter");
  await expect(enc.getByTestId("enc-slip-pos")).toContainText("Slip 2 of");
  await expect.poll(async () => (await people()).filter((w: any) => w.tomorrow === "Typed then Ctrl+Enter").length).toBe(1);
  // Ctrl+Shift+S saves without leaving.
  await enc.locator("[data-testid=enc-slip-row] [data-testid=enc-specificTask]:enabled").first().fill("Saved with Ctrl+Shift+S");
  await page.keyboard.press("Control+Shift+S");
  await expect(page.getByText("Changes saved")).toBeVisible();
  await expect(enc.getByTestId("enc-slip-pos")).toContainText("Slip 2 of");
  await expect.poll(async () => (await people()).filter((w: any) => w.tomorrow === "Saved with Ctrl+Shift+S").length).toBe(1);

  // ↑/↓ in a task move to the next or previous person's task.
  await enc.getByTestId("enc-view-grid").click();
  const tasks = enc.locator("[data-testid=enc-specificTask]:enabled");
  await tasks.nth(0).focus();
  await page.keyboard.press("ArrowDown");
  await expect(tasks.nth(1)).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(tasks.nth(0)).toBeFocused();
  await admin.dispose();
});

test("an encoder who doesn't approve asks from the slip, and asks again after a mid-day change", async ({ browser }) => {
  const admin = await as("OfficeAdmin");
  const users = (await (await admin.get("/api/access")).json()).users;
  const junId = users.find((u: { name: string }) => u.name.startsWith("Jun")).id;
  const save = await admin.put("/api/access", { data: { changes: [{ user_id: junId, access: { granted: ["PrintWorkforce", "ManageWorkforce"], revoked: [] } }] } });
  expect(save.ok(), await save.text()).toBeTruthy();

  const jun = await pageFor(browser);
  await openAs(jun, "SiteMonitor", "/", "Jun");
  await jun.keyboard.press("j");
  const enc = jun.getByTestId("encoder");
  await expect(enc.getByTestId("enc-needs-approval")).toBeVisible();
  await enc.getByTestId("enc-print-this").click();
  const print = jun.getByTestId("enc-print");
  await expect(print.getByTestId("jo-toolbar")).toBeVisible();
  await expect(jun.getByTestId("s5-print-now"), "no printing before approval").toHaveCount(0);
  await print.getByTestId("jo-ask").click();
  await expect(print.getByTestId("jo-status")).toHaveText("Waiting for approval");

  const pending = (await (await admin.get("/api/job-orders")).json()).requests.find((r: any) => r.status === "Pending");
  expect(pending.batch.fingerprint).toMatch(/^[0-9a-f]{16}$/);
  expect(pending.batch.ids.length, "this group's people").toBeGreaterThan(0);
  expect((await admin.post(`/api/job-orders/requests/${pending.id}/approve`)).ok()).toBeTruthy();
  await expect(print.getByTestId("jo-status")).toHaveText("Approved");
  await expect(jun.getByTestId("s5-print-now")).toBeVisible();

  // Tasking changes mid-day: the approved job orders no longer say what will be printed.
  const task = enc.locator("[data-testid=enc-slip-row] [data-testid=enc-specificTask]:enabled").first();
  await task.fill("Changed at noon");
  await task.press("Tab");
  await expect(print.getByTestId("jo-ask")).toBeVisible();
  await expect(jun.getByTestId("s5-print-now")).toHaveCount(0);
  await jun.context().close();
  await admin.dispose();
});

test("with no one getting job orders the button goes away, and J still opens them", async ({ page }) => {
  const admin = await as("OfficeAdmin");
  expect((await admin.post("/api/settings/clear-data", { data: CONFIRM.clearData })).ok()).toBeTruthy();
  await admin.dispose();
  await openAs(page, "OfficeAdmin");
  await expect(page.getByTestId("sidebar")).toBeVisible();
  await expect(page.getByTestId("jo-quick")).toHaveCount(0);
  await page.keyboard.press("j");
  await expect(page).toHaveURL(/\/operations$/);
  await expect(page.getByTestId("encoder")).toBeVisible();
});
