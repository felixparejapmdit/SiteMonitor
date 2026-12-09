/**
 * Integration plan, Phase 03: large lists stay quick. Personnel draws 200
 * people at a time (a thousand at once blocked the page for ~200 ms); search
 * and "Select all" still cover everyone. Synthetic names only.
 */
import { expect, openAs, resetDatabase, test } from "./helpers";

test.describe.configure({ mode: "serial" });
test.beforeAll(() => resetDatabase());

test("Personnel draws 200 people at a time, and search still finds everyone", async ({ page, request }) => {
  const workers = Array.from({ length: 250 }, (_, i) => ({ aNumber: String(80000 + i), name: `Load Test ${String(i + 1).padStart(3, "0")}`, trade: "Mason", status: "Present" }));
  const imp = await request.post("/api/workforce/import?file_name=load.json", {
    data: Buffer.from(JSON.stringify({ version: 11, workers })), headers: { "content-type": "application/octet-stream" }, timeout: 120_000,
  });
  expect(imp.ok(), await imp.text()).toBeTruthy();
  const total = (await (await request.get("/api/workers")).json()).filter((w: { archived: boolean }) => !w.archived).length;
  expect(total).toBeGreaterThanOrEqual(250);

  await openAs(page, "OfficeAdmin", "/personnel");
  await expect(page.getByTestId("worker-row")).toHaveCount(200);
  await expect(page.getByTestId("show-more-workers")).toContainText(`200 of ${total} shown`);
  await expect(page.getByTestId("select-all")).toBeVisible();
  await expect(page.locator("label", { has: page.getByTestId("select-all") })).toContainText(`Select all ${total} that match`);
  await page.getByTestId("show-more-workers").click();
  await expect(page.getByTestId("worker-row")).toHaveCount(Math.min(400, total));

  await page.goto("/personnel");
  await expect(page.getByTestId("worker-row")).toHaveCount(200);
  await page.getByTestId("worker-search").fill("Load Test 250");
  await expect(page.getByTestId("worker-row")).toHaveCount(1);
  await expect(page.getByTestId("show-more-workers")).toHaveCount(0);
});
