/**
 * The workforce in the browser (integration plan, Phases 03 and 06): one shared
 * workers list (Personnel, then Crew, asks the server once), a Personnel search
 * that filters once typing pauses, "Select all N that match" beyond the 200
 * drawn rows, long lists drawn 200 at a time with "Show more", and job orders
 * that print only after the server says yes to exactly that batch.
 * Synthetic names only.
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, expect, openAs, resetDatabase, test, toast, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

/** Two people who get job orders, so the print view has forms. */
const SMALL = [
  { aNumber: "48001", name: "UI Print One", trade: "Mason", projectGroup: "Team UI", dailyStatus: "Present" },
  { aNumber: "48002", name: "UI Print Two", trade: "Mason", projectGroup: "Team UI", dailyStatus: "Present" },
];
/** Enough people for the 200-row limits. */
const LOAD = Array.from({ length: 250 }, (_, i) => ({ aNumber: String(48100 + i), name: `UI Load ${String(i + 1).padStart(3, "0")}`, trade: "Mason", dailyStatus: "Present" }));

async function importPeople(workers: object[]) {
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const res = await ctx.post("/api/workforce/import?file_name=ui.json&mode=Merge", {
    data: Buffer.from(JSON.stringify({ version: 11, workers })),
    headers: { "content-type": "application/octet-stream" },
    timeout: 120_000,
  });
  expect(res.ok(), await res.text()).toBeTruthy();
  await ctx.dispose();
}

const isWorkersList = (url: string, method: string) => method === "GET" && new URL(url).pathname === "/api/workers";

/** Everyone not archived, as the server lists them. */
async function activeCount(request: APIRequestContext) {
  return (await (await request.get("/api/workers")).json()).filter((w: { archived: boolean }) => !w.archived).length;
}

test.beforeAll(async () => {
  resetDatabase();
  await importPeople(SMALL);
});

test("Personnel and then Crew share one workers list: one GET /api/workers", async ({ page }) => {
  let lists = 0;
  page.on("response", (r) => {
    if (isWorkersList(r.url(), r.request().method())) lists += 1;
  });
  await openAs(page, "OfficeAdmin", "/personnel");
  await expect(page.getByTestId("worker-row")).toHaveCount(SMALL.length);
  // In-app navigation (a reload would start a new app and a new list).
  await page.getByTestId("sidebar").getByRole("link", { name: "Crew", exact: true }).click();
  await expect(page).toHaveURL(/\/crew$/);
  await expect(page.getByTestId("workforce-today")).toContainText(`${SMALL.length} Present`);
  // shortcut: a fixed wait for a late duplicate request; a request hook in the app would be exact.
  await page.waitForTimeout(750);
  expect(lists).toBe(1);
});

/** Replaces the print view's print() so the test can see whether it ran. */
async function watchPrinting(page: Page) {
  await page.evaluate(() => {
    (window as any).__printed = false;
    const frame = document.getElementById("s5-preview") as HTMLIFrameElement;
    (frame.contentWindow as any).print = () => {
      (window as any).__printed = true;
    };
  });
}
const printed = (page: Page) => page.evaluate(() => (window as any).__printed as boolean);

test("job orders print only once the server says yes to exactly this batch", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/operations");
  await page.getByTestId("tab-Print").click();
  await expect(page.frameLocator("#s5-preview").locator(".worker-form").filter({ hasText: "UI Print One" })).toHaveCount(1);
  await watchPrinting(page);

  // The job orders changed since they were drawn (409): the reason shows, the people reload, nothing prints.
  const changed = "The job orders changed since this batch was made. Reload and print again.";
  const sent: any[] = [];
  await page.route("**/api/job-orders/print", async (route) => {
    sent.push(route.request().postDataJSON());
    await route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ message: changed }) });
  });
  const reload = page.waitForResponse((r) => isWorkersList(r.url(), r.request().method()));
  await page.getByTestId("s5-print-now").click();
  await expect(toast(page).filter({ hasText: changed })).toBeVisible();
  await reload;
  expect(await printed(page)).toBe(false);
  expect(sent).toHaveLength(1);
  expect(Object.keys(sent[0]).sort()).toEqual(["date", "fingerprint", "ids", "mode", "sig"]);
  expect(sent[0].mode).toBe("all");
  expect(sent[0].fingerprint).toMatch(/^[0-9a-f]{16}$/);
  await page.unroute("**/api/job-orders/print");

  // Not allowed (403): the reason shows and nothing prints.
  const refused = "Ask for approval of these job orders first.";
  await page.route("**/api/job-orders/print", (route) => route.fulfill({ status: 403, contentType: "application/json", body: JSON.stringify({ message: refused }) }));
  await page.getByTestId("s5-print-now").click();
  await expect(toast(page).filter({ hasText: refused })).toBeVisible();
  expect(await printed(page)).toBe(false);
  await page.unroute("**/api/job-orders/print");

  // The real check: the server says yes, and the print view prints.
  await watchPrinting(page);
  const yes = page.waitForResponse((r) => r.url().endsWith("/api/job-orders/print") && r.request().method() === "POST");
  await page.getByTestId("s5-print-now").click();
  expect((await yes).status()).toBe(200);
  await expect.poll(() => printed(page)).toBe(true);
});

test.describe("with 250 more people", () => {
  test.beforeAll(async () => {
    await importPeople(LOAD);
  });

  test("Select all N that match ticks everyone, beyond the 200 drawn rows", async ({ page, request }) => {
    const total = await activeCount(request);
    expect(total).toBeGreaterThan(200);
    await openAs(page, "OfficeAdmin", "/personnel");
    await expect(page.getByTestId("worker-row")).toHaveCount(200);
    await page.getByTestId("select-all").check();
    await expect(page.getByTestId("bulk-bar")).toContainText(`${total} selected`);
    await page.getByTestId("select-all").uncheck();
    await expect(page.getByTestId("bulk-bar")).toHaveCount(0);
  });

  test("Personnel search filters once typing pauses, keeps every letter and shows the right rows", async ({ page }) => {
    await openAs(page, "OfficeAdmin", "/personnel");
    const list = page.getByTestId("worker-list");
    await expect(page.getByTestId("worker-row")).toHaveCount(200);
    // Each filter pass redraws the list once; count the redraws while typing.
    await list.evaluate((el) => {
      (window as any).__passes = 0;
      new MutationObserver(() => {
        (window as any).__passes += 1;
      }).observe(el, { childList: true });
    });
    const box = page.getByTestId("worker-search");
    await box.pressSequentially("UI Load 24", { delay: 25 });
    // Responsive: every typed letter stays in the box.
    await expect(box).toHaveValue("UI Load 24");
    await expect(page.getByTestId("worker-row")).toHaveCount(10);
    for (const name of await page.getByTestId("worker-row").allInnerTexts()) expect(name).toContain("UI Load 24");
    // One filter pass once typing stopped, not one per letter.
    expect(await page.evaluate(() => (window as any).__passes)).toBe(1);
  });

  test("a long list draws 200 at a time: Show more reveals the rest, and search reaches everyone", async ({ page, request }) => {
    const total = await activeCount(request);
    await openAs(page, "OfficeAdmin", "/workforce");
    await page.getByTestId("tab-Project Groups").click();
    await page.getByTestId("group-create").click();
    const members = page.getByTestId("gm-members").getByTestId("gm-member");
    await expect(members).toHaveCount(200);
    const more = page.getByTestId("gm-show-more");
    await expect(more).toContainText(`200 of ${total} shown`);
    await more.click();
    await expect(members).toHaveCount(Math.min(400, total));
    await page.getByLabel("Find a person").fill("UI Load 250");
    await expect(members).toHaveCount(1);
    await expect(more).toHaveCount(0);
  });
});
