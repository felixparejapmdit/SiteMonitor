/**
 * Phase 18B/18C: the offline queue keeps what the server refused (and says so), signing out asks
 * before it deletes what is still saved on the device, nothing is queued for Access pages, and the
 * administrators see the daily database package (Settings, then a warning when it is overdue).
 */
import { type Browser, type Page } from "@playwright/test";
import { api, expect, openAs, resetDatabase, test, userFor, workItemByTitle, signInPage } from "./helpers";

test.describe.configure({ mode: "serial" });
test.beforeAll(() => resetDatabase());

const queueLength = (page: Page) =>
  page.evaluate(
    () =>
      new Promise<number>((resolve) => {
        const req = indexedDB.open("sitemonitor", 1);
        req.onsuccess = () => {
          const count = req.result.transaction("staff_mutation_queue").objectStore("staff_mutation_queue").count();
          count.onsuccess = () => resolve(count.result);
        };
      }),
  );

/** The settings object as the server holds it, to put back after a test changed the daily package. */
async function dailyBackup(request: any, change: Record<string, unknown>) {
  const s = await (await request.get("/api/settings")).json();
  const res = await request.put("/api/settings", { data: { ...s, ...change } });
  expect(res.ok(), await res.text()).toBeTruthy();
  return s;
}

/** Jun completes a routine job without signal: it is saved on the device and waits for the connection. */
async function queueOffline(browser: Browser, request: any) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  const pool = await workItemByTitle(request, "Swimming Pool Cleanup");
  await openAs(page, "SiteMonitor", `/projects/${pool.id}`, "Jun");
  await expect(page.getByTestId("mark-completed")).toBeVisible();
  await context.setOffline(true);
  await expect(page.getByTestId("offline-badge")).toContainText("You're offline");
  await page.getByTestId("mark-completed").click();
  await page.getByTestId("confirm-mark-completed").click();
  await expect(page.getByTestId("offline-badge")).toContainText("1 update saved on this device");
  return { context, page };
}

/** Whatever the page writes to the server is refused with `status` and these words; counts the tries. */
async function refuseWrites(page: Page, status: number, message: string) {
  const sent = { n: 0 };
  await page.route(/\/api\/(work-items|phases)\//, (route) => {
    if (route.request().method() === "GET") return route.fallback();
    sent.n += 1;
    return route.fulfill({ status, contentType: "application/json", body: JSON.stringify({ message }) });
  });
  return sent;
}

test("the backup card: off on a test server, on after saving a time and a keep of 7", async ({ page, request }) => {
  const original = await (await request.get("/api/settings")).json();
  try {
    await openAs(page, "OfficeAdmin", "/settings");
    await page.getByTestId("tab-Backup DB").click();
    const card = page.getByTestId("backup-status");
    await expect(card).toBeVisible();
    await expect(page.getByTestId("backup-state")).toHaveText("Off");
    await expect(card).toContainText("Scheduler:");

    await page.getByTestId("backup-daily").check();
    await page.getByTestId("backup-daily-time").fill("03:30");
    await page.getByTestId("backup-daily-keep").fill("7");
    await page.getByTestId("backup-daily-save").click();
    await expect(page.getByTestId("backup-state")).toHaveText("On");
    await expect(page.getByTestId("backup-next")).toBeVisible();

    const status = await (await request.get("/api/settings/backup-status")).json();
    expect(status).toMatchObject({ daily_on: true, daily_time: "03:30", keep: 7 });
  } finally {
    await request.put("/api/settings", { data: original });
  }
});

test("bad daily package settings are refused in words", async ({ request }) => {
  const s = await (await request.get("/api/settings")).json();
  const keep = await request.put("/api/settings", { data: { ...s, daily_backup_keep: 0 } });
  expect(keep.status()).toBe(400);
  expect((await keep.json()).message).toContain("Keep between 1 and 60");
  const time = await request.put("/api/settings", { data: { ...s, daily_backup_time: "25:00" } });
  expect(time.status()).toBe(400);
  expect((await time.json()).message).toContain("must look like");
});

test("no backup warning with the daily job off; with it on and no package, the banner shows", async ({ page, request }) => {
  const original = await (await request.get("/api/settings")).json();
  try {
    await openAs(page, "OfficeAdmin", "/");
    await expect(page.getByTestId("backup-warning")).toHaveCount(0);
    await dailyBackup(request, { daily_backup: true });
    await page.reload();
    await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
    await expect(page.getByTestId("backup-warning")).toContainText(/daily database package/);
    await page.getByTestId("backup-warning-open").click();
    await expect(page.getByTestId("backup-status")).toBeVisible();
  } finally {
    await request.put("/api/settings", { data: original });
  }
});

test("a refused replay is kept and listed, never retried on its own; discard removes it", async ({ browser, request }) => {
  const { context, page } = await queueOffline(browser, request);
  const sent = await refuseWrites(page, 409, "Someone already changed this job.");
  await context.setOffline(false);
  await expect(page.getByTestId("unsent-badge")).toContainText("1 couldn't be sent", { timeout: 15_000 });
  await expect(page.getByTestId("offline-badge")).toHaveCount(0);
  // Several loop turns pass: a refused entry is not sent again.
  await page.waitForTimeout(5000);
  expect(sent.n).toBe(1);

  await page.getByTestId("unsent-open").click();
  await expect(page.getByTestId("unsent-item")).toHaveCount(1);
  await expect(page.getByTestId("unsent-item")).toContainText("Someone already changed this job.");
  await page.getByTestId("unsent-discard").click();
  await expect(page.getByTestId("unsent-item")).toHaveCount(0);
  await expect(page.getByTestId("unsent-badge")).toHaveCount(0);
  expect(await queueLength(page)).toBe(0);
  await context.close();
});

test("signing out asks first when changes are still saved on the device, then clears them", async ({ browser, request }) => {
  const { context, page } = await queueOffline(browser, request);
  await refuseWrites(page, 500, "The server could not save this.");
  await context.setOffline(false);
  await expect(page.getByTestId("unsent-badge")).toContainText("1 couldn't be sent", { timeout: 15_000 });

  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await expect(page.getByTestId("signout-ask")).toContainText("1 change saved on this device haven't been sent. Signing out deletes them.");
  // Staying signed in keeps everything.
  await page.getByTestId("signout-stay").click();
  await expect(page.getByTestId("signout-ask")).toHaveCount(0);
  expect(await queueLength(page)).toBe(1);

  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await page.getByTestId("signout-discard").click();
  await expect(page.getByTestId("login-form")).toBeVisible({ timeout: 15_000 });
  await signInPage(page, "SiteMonitor", "Jun");
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  expect(await queueLength(page)).toBe(0);
  await expect(page.getByTestId("unsent-badge")).toHaveCount(0);
  await expect(page.getByTestId("offline-badge")).toHaveCount(0);
  await context.close();
});

test("offline, an Access page save is not queued (RES-171-20)", async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  await openAs(page, "OfficeAdmin", "/access");
  await expect(page.getByTestId("access-matrix")).toBeVisible();
  const cell = page.locator('[data-testid=cell][aria-label="Ana Santos — Edit the estate map"]');
  await cell.click();
  await page.getByTestId("review-access").click();
  await context.setOffline(true);
  await page.getByTestId("confirm-access").click();
  await expect(page.getByTestId("toast").filter({ hasText: "No connection right now" })).toBeVisible();
  expect(await queueLength(page)).toBe(0);
  await context.setOffline(false);
  await context.close();
});

test("Golden Gate: the backup card and the Couldn't send list render", async ({ browser, request }) => {
  const setLook = async (who: "OfficeAdmin" | "SiteMonitor", design: "Classic" | "GoldenGate") => {
    const u = await userFor(request, who, who === "SiteMonitor" ? "Jun" : undefined);
    const res = await api(request, u).put("/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(res.status(), await res.text()).toBe(204);
  };
  try {
    await setLook("OfficeAdmin", "GoldenGate");
    const admin = await browser.newPage();
    await openAs(admin, "OfficeAdmin", "/settings");
    await admin.getByTestId("tab-Backup DB").click();
    await expect(admin.getByTestId("backup-status")).toBeVisible();
    expect(await admin.evaluate(() => document.documentElement.dataset.design)).toBe("golden-gate");
    await admin.close();

    await setLook("SiteMonitor", "GoldenGate");
    const { context, page } = await queueOffline(browser, request);
    await refuseWrites(page, 409, "Someone already changed this job.");
    await context.setOffline(false);
    await page.getByTestId("unsent-open").click({ timeout: 15_000 });
    await expect(page.getByTestId("unsent-item")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe("golden-gate");
    await context.close();
  } finally {
    await setLook("OfficeAdmin", "Classic");
    await setLook("SiteMonitor", "Classic");
  }
});
