/**
 * Role-aware guide and Encoder quick actions (UX fast-track). The guide is offered once on the
 * overview, replays from the Guide button, follows effective permissions, and changes nothing.
 * Synthetic accounts and the guarded, disposable sample database only.
 */
import { Locator, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, expect, openAs, resetDatabase, signIn, test, User, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

test.beforeAll(() => resetDatabase());

/** Records every request that could change data (anything but GET), minus the workspace choice. */
function writes(page: Page): string[] {
  const out: string[] = [];
  page.on("request", (r) => {
    const path = new URL(r.url()).pathname;
    if (path.startsWith("/api/") && r.method() !== "GET" && path !== "/api/auth/workspace") out.push(`${r.method()} ${path}`);
  });
  return out;
}

/** Walks the open guide with Next to the end; returns each highlighted step's title. */
async function walk(page: Page): Promise<string[]> {
  const guide = page.getByTestId("guide");
  const titles: string[] = [];
  for (let n = 0; n < 20; n++) {
    if (!(await guide.isVisible())) break;
    await expect(page.getByTestId("guide-spot")).toBeVisible({ timeout: 15_000 }).catch(() => undefined);
    if (!(await guide.isVisible())) break;
    titles.push(await page.locator("#guide-title").innerText());
    const finish = page.getByTestId("guide-finish");
    if (await finish.isVisible()) {
      await finish.click();
      break;
    }
    await page.getByTestId("guide-next").click();
  }
  await expect(guide).toHaveCount(0);
  return titles;
}

/** The User Guide button is visible, named "User Guide" (labelled where there's room), beside Change password, and inside its area and the screen. */
async function fits(page: Page, area: Locator, labelled: boolean) {
  const guide = area.getByTestId("guide-open");
  const key = area.getByTestId("change-password");
  await expect(guide).toBeVisible();
  await expect(key).toBeVisible();
  if (labelled) await expect(guide).toHaveText("User Guide");
  await expect(guide).toHaveAccessibleName("User Guide");
  // Sidebars and the phone drawer animate in; measure once the button has stopped moving.
  await expect.poll(async () => {
    const before = (await guide.boundingBox())!;
    await page.waitForTimeout(150);
    const after = (await guide.boundingBox())!;
    return before.x === after.x && before.y === after.y;
  }).toBe(true);
  const [g, a, k] = [(await guide.boundingBox())!, (await area.boundingBox())!, (await key.boundingBox())!];
  const width = page.viewportSize()!.width;
  expect(g.x).toBeGreaterThanOrEqual(Math.max(0, a.x) - 0.5);
  expect(g.x + g.width).toBeLessThanOrEqual(Math.min(width, a.x + a.width) + 0.5);
  const sameRow = Math.abs(g.y + g.height / 2 - (k.y + k.height / 2)) < 4;
  const sameColumn = Math.abs(g.x + g.width / 2 - (k.x + k.width / 2)) < 4;
  expect(sameRow || sameColumn, "beside Change password").toBe(true);
}

/** User Guide opens the library; Getting started starts from there. */
async function fromLibrary(page: Page, open: Locator) {
  await open.click();
  await expect(page.getByTestId("guide-library")).toBeVisible();
  await page.getByTestId("guide-lib-welcome").click();
  await expect(page.getByTestId("guide-library")).toHaveCount(0);
  await expect(page.getByTestId("guide")).toBeVisible();
}

async function design(u: User, look: "Classic" | "GoldenGate") {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  expect((await ctx.put("/api/auth/appearance", { data: { design: look, color: "Light", window: "FullScreen" } })).ok()).toBeTruthy();
  await ctx.dispose();
}

for (const look of ["Classic", "GoldenGate"] as const) {
  test(`${look}: the overview offers the guide once; it replays, moves both ways, closes on Escape and changes nothing`, async ({ page }) => {
    const admin = await openAs(page, "OfficeAdmin", "/");
    await design(admin, look);
    await page.reload();
    const sent = writes(page);
    // A fresh browser: the offer shows; "Not now" is remembered for this account.
    await expect(page.getByTestId("guide-offer")).toBeVisible();
    await page.getByTestId("guide-later").click();
    await expect(page.getByTestId("guide-offer")).toHaveCount(0);
    await page.reload();
    await expect(page.locator("main")).toBeVisible();
    await expect(page.getByTestId("guide-offer")).toHaveCount(0);

    // Replay from the Guide button: Next, Back, the arrow keys, then Escape returns focus to the button.
    const open = page.getByTestId("sidebar").getByTestId("guide-open");
    await fromLibrary(page, open);
    // Controls not on screen here (workspaces off, nothing waiting to print) are left out of the count.
    await expect(page.getByTestId("guide-spot")).toBeVisible({ timeout: 15_000 });
    const count = page.getByTestId("guide-count");
    await expect(count).toHaveText(/^Step 1 of \d+$/);
    await expect(page.getByTestId("guide-back")).toHaveAttribute("aria-disabled", "true");
    const first = await page.locator("#guide-title").innerText();
    await page.getByTestId("guide-next").click();
    await expect(count).toHaveText(/^Step 2 of \d+$/, { timeout: 15_000 });
    await expect(page.getByTestId("guide-back")).toHaveAttribute("aria-disabled", "false");
    await page.getByTestId("guide-back").click();
    await expect(count).toHaveText(/^Step 1 of \d+$/);
    await expect(page.locator("#guide-title")).toHaveText(first);
    await page.keyboard.press("ArrowRight");
    await expect(count).toHaveText(/^Step 2 of \d+$/, { timeout: 15_000 });
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("guide")).toHaveCount(0);
    await expect(open).toBeFocused();

    // The whole walk: the admin's own controls, then Finish. Nothing is saved on the way.
    await fromLibrary(page, open);
    const titles = await walk(page);
    expect(titles).toContain("Create a job order");
    expect(titles).toContain("Today and Tomorrow");
    expect(titles).toContain("Update worker information");
    expect(titles).toContain("Personal information changes");
    expect(sent, "the guide sent no changes").toEqual([]);
  });
}

test("the Encoder's quick actions open the existing job order slip and worker editor; Personnel rows edit too", async ({ page, request }) => {
  // The sample has no project groups (specs 10 and 18 import theirs): one worker in a group gives the slip something to show.
  const made = await request.post("/api/workers", {
    data: { name: "Slip Tester", a_number: "99782", phone: "", trade: "Mason", department: "Job-site Construction", area: "", project_group: "Team G", group_role: "Member", status: "Present", archived: false },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  await openAs(page, "OfficeAdmin", "/operations");
  await page.getByTestId("tab-Encoder").click();
  const create = page.getByTestId("qa-create-jo");
  await expect(create).toBeVisible();
  await expect(page.getByTestId("qa-update-worker")).toBeVisible();
  await expect(page.getByTestId("encoder-today")).toBeVisible();
  await expect(page.getByTestId("encoder-tomorrow")).toBeVisible();
  // The slip needs the workers list (project groups) loaded.
  await expect(page.getByTestId("enc-slip")).toBeVisible({ timeout: 15_000 });
  await page.getByTestId("enc-view-grid").click();
  await create.click();
  await expect(page.getByTestId("enc-slip")).toBeVisible();
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest("[data-testid=enc-slip]"))).toBe(true);

  // Update Worker Info: search, pick, and the usual editor opens.
  const name = (await page.getByTestId("enc-worker-name").first().locator("p").first().innerText()).trim();
  await page.getByTestId("qa-update-worker").click();
  await page.getByTestId("uwi-search").fill(name);
  await expect(page.getByTestId("uwi-pick").first()).toContainText(name);
  await page.getByTestId("uwi-pick").first().click();
  await expect(page.getByTestId("save-worker")).toBeVisible();
  await expect(page.getByTestId("worker-name")).toHaveValue(name);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("save-worker")).toHaveCount(0);

  // Each row's Edit info, and its name, open the same editor.
  await page.getByTestId("enc-edit-info").first().click();
  await expect(page.getByTestId("save-worker")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByTestId("enc-worker-name").first().click();
  await expect(page.getByTestId("save-worker")).toBeVisible();
  await page.keyboard.press("Escape");

  await page.goto("/personnel");
  await expect(page.getByTestId("edit-worker").first()).toContainText("Edit info");
  await page.getByTestId("worker-name-edit").first().click();
  await expect(page.getByTestId("save-worker")).toBeVisible();
});

test("someone who prints without approving gets the request steps, not the encoder's or the approver's", async ({ page, request }) => {
  // Jun prints without approving, as spec 37 sets up (the sample starts him with no print grant).
  const jun = (await (await request.get("/api/access")).json()).users.find((u: { name: string }) => u.name.startsWith("Jun"));
  expect((await request.put("/api/access", { data: { changes: [{ user_id: jun.id, access: { granted: ["PrintWorkforce"], revoked: [] } }] } })).ok()).toBeTruthy();
  await openAs(page, "SiteMonitor", "/", "Jun");
  const sent = writes(page);
  await fromLibrary(page, page.getByTestId("sidebar").getByTestId("guide-open"));
  const titles = await walk(page);
  expect(titles).toContain("Print approval requests");
  for (const t of ["Create a job order", "Print approval queue", "Personal information changes", "Print job orders"]) expect(titles).not.toContain(t);
  expect(sent).toEqual([]);
  await page.goto("/operations");
  await expect(page.getByTestId("jo-toolbar")).toBeVisible();
  await expect(page.getByTestId("qa-create-jo")).toHaveCount(0);
  await expect(page.getByTestId("qa-update-worker")).toHaveCount(0);
});

test("a Maytungkulin's guide stays on their own job orders and profile", async ({ browser, request }) => {
  const w = await request.post("/api/workers", {
    data: { name: "Guide Tester", a_number: "99781", phone: "", trade: "Mason", department: "Job-site Construction", area: "", project_group: "", group_role: "Member", status: "Present", archived: false },
  });
  expect(w.ok(), await w.text()).toBeTruthy();
  const first = "first-password-2026";
  const made = await request.post("/api/users", {
    data: { name: "Guide Tester", role: "Maytungkulin", phone: "", username: "guide.tester", assigned_area_ids: [], is_active: true, initial_password: first, worker_id: (await w.json()).id },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const u = await signIn("guide.tester", first);
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  expect((await ctx.post("/api/auth/password", { data: { current_password: first, new_password: "guide tester passphrase 2026" } })).ok()).toBeTruthy();
  await ctx.dispose();

  const context = await browser.newContext({ baseURL: BASE_URL });
  const page = await context.newPage();
  expect((await page.request.post("/api/auth/login", { data: { username: "guide.tester", password: "guide tester passphrase 2026" } })).ok()).toBeTruthy();
  await page.goto("/");
  await expect(page.getByTestId("portal")).toBeVisible();
  const sent = writes(page);
  await expect(page.getByTestId("guide-offer")).toBeVisible();
  await page.getByTestId("guide-start").click();
  const titles = await walk(page);
  const own = ["Your job orders", "Ask for a printed job order", "Your requests", "Your personal information", "Changes wait for approval"];
  expect(titles.length).toBeGreaterThan(1);
  for (const t of titles) expect(own, `${t} belongs to the portal`).toContain(t);
  expect(titles).toContain("Changes wait for approval");
  expect(sent).toEqual([]);
  await page.reload();
  await expect(page.getByTestId("portal")).toBeVisible();
  await expect(page.getByTestId("guide-offer")).toHaveCount(0);
  // The portal's header keeps the labelled User Guide button, on a phone too. With no library there,
  // it starts Getting started directly.
  await fits(page, page.getByTestId("portal"), true);
  await page.getByTestId("portal").getByTestId("guide-open").click();
  await expect(page.getByTestId("guide")).toBeVisible();
  await expect(page.getByTestId("guide-library")).toHaveCount(0);
  await page.getByTestId("guide-dismiss").click();
  await expect(page.getByTestId("guide")).toHaveCount(0);
  await page.setViewportSize({ width: 375, height: 740 });
  await fits(page, page.getByTestId("portal"), true);
  await context.close();
});

test("the VIP's guide points only at what they can read", async ({ page }) => {
  await openAs(page, "VipClient", "/");
  const sent = writes(page);
  await expect(page.getByTestId("guide-offer")).toBeVisible();
  await page.getByTestId("guide-start").click();
  const titles = await walk(page);
  expect(titles).toContain("Your projects");
  for (const t of titles) expect(["Your projects", "Published reports", "Financial"]).toContain(t);
  expect(sent).toEqual([]);
});

test("the User Guide button is labelled, beside Change password and on screen in every account area, in both designs", async ({ browser }) => {
  for (const look of ["Classic", "GoldenGate"] as const) {
    const desk = await browser.newContext({ baseURL: BASE_URL });
    const page = await desk.newPage();
    const admin = await openAs(page, "OfficeAdmin", "/");
    await design(admin, look);
    await page.reload();
    const sidebar = page.getByTestId("sidebar");
    await fits(page, sidebar, true);
    // The folded sidebar keeps the icon, still named User Guide.
    await sidebar.getByRole("button", { name: "Fold the menu" }).click();
    // The fold animates its width; measure once it has settled.
    await expect.poll(async () => Math.round((await sidebar.boundingBox())!.width)).toBe(72);
    await fits(page, sidebar, false);
    await sidebar.getByRole("button", { name: "Open the menu" }).click();
    await desk.close();

    const phone = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 375, height: 740 } });
    const small = await phone.newPage();
    await openAs(small, "OfficeAdmin", "/");
    await small.getByTestId("menu-open").click();
    await fits(small, small.getByTestId("mobile-drawer"), true);
    await fromLibrary(small, small.getByTestId("mobile-drawer").getByTestId("guide-open"));
    await small.getByTestId("guide-dismiss").click();
    await expect(small.getByTestId("guide")).toHaveCount(0);
    expect(await small.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await phone.close();
  }
});

test("on a phone the guide's card stays on screen", async ({ browser }) => {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 375, height: 740 } });
  const page = await context.newPage();
  await openAs(page, "OfficeAdmin", "/");
  await page.getByTestId("guide-start").click();
  const tip = page.getByTestId("guide-tip");
  await expect(tip).toBeVisible();
  // Sidebar controls are hidden on a phone, so the guide skips ahead to the first one on screen.
  await expect(page.getByTestId("guide-spot")).toBeVisible({ timeout: 15_000 });
  const box = (await tip.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(375);
  expect(box.y + box.height).toBeLessThanOrEqual(740);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.getByTestId("guide-skip").click();
  await expect(page.getByTestId("guide")).toHaveCount(0);
  await context.close();
});

test("with workspaces on and a request waiting, the admin's guide shows switching, the badge and the queue, and decides nothing", async ({ page, request }) => {
  const settings = await (await request.get("/api/settings")).json();
  expect((await request.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  // Jun asks to print tomorrow's job orders (as spec 37 does); the admin is told.
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const asJun = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${jun.token}` } });
  const d = new Date(Date.now() + 86_400_000);
  const batch = { ids: [], date: new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10), mode: "by-signatory", sig: "" };
  const asked = await asJun.post("/api/job-orders/requests", { data: batch });
  expect(asked.ok(), await asked.text()).toBeTruthy();
  expect((await asked.json()).status).toBe("Pending");
  // The admin starts in Maintenance.
  expect((await request.put("/api/auth/workspace", { data: { domain: "Maintenance" } })).status()).toBe(204);

  await openAs(page, "OfficeAdmin", "/");
  await expect(page.getByTestId("workspace-Maintenance")).toHaveAttribute("aria-checked", "true");
  const sent = writes(page);
  const switches: string[] = [];
  page.on("request", (r) => {
    if (r.url().endsWith("/api/auth/workspace") && r.method() === "PUT") switches.push(r.postDataJSON()?.domain);
  });
  await fromLibrary(page, page.getByTestId("sidebar").getByTestId("guide-open"));
  const titles = await walk(page);
  for (const t of ["Your workspaces", "Job Orders", "Waiting for you", "Print approval queue", "Create a job order", "Print job orders"]) expect(titles).toContain(t);
  expect(sent, "only the workspace choice is saved").toEqual([]);
  // Opening the encoder's steps switched to Construction, where the workforce pages belong (D-43).
  expect(switches).toEqual(["Construction"]);
  await expect(page.getByTestId("workspace-Construction")).toHaveAttribute("aria-checked", "true");
  // The request is still waiting: the guide approves nothing.
  expect((await (await asJun.post("/api/job-orders/requests", { data: batch })).json()).status).toBe("Pending");
  await asJun.dispose();
});
