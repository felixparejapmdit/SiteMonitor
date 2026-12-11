/**
 * Phase 06 hardening of a Maytungkulin's portal: the access log names details,
 * never values; staff deep links land on the portal; portal replies aren't
 * cached; a form left open never undoes the office's later change; job order
 * requests are bounded; GET /api/portal is quick; and an office edit reaches an
 * open portal live. Synthetic workers and accounts on the sample estate only.
 */
import { APIRequestContext, Browser, BrowserContextOptions, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const FIRST = "first-password-2026";
const OWN = "portal own passphrase 2026";

type Portal = {
  worker: { id: string; details: [string, string][] } | null;
  job_order_requests: { id: string }[];
  profile_requests: { id: string }[];
};
type ProfileRequest = { id: string; worker_id: string; status: string; changes: { field: string; old: string; new: string }[] };

let office: APIRequestContext;
let wLog: string, wStale: string, wBounds: string, wLive: string, wRelink: string, wOther: string;
let mLog: User, mStale: User, mBounds: User, mRelink: User;

/** A date in Asia/Manila (UTC+8 all year, C-12), `offset` days from today. */
const manilaDay = (offset: number) => new Date(Date.now() + 8 * 3_600_000 + offset * 86_400_000).toISOString().slice(0, 10);

let added = 0;
/** A synthetic worker, added the way the office adds one; returns its id. */
async function worker(name: string, phone: string): Promise<string> {
  const r = await office.post("/api/workers", {
    data: { name, a_number: `9944${added++}`, phone, trade: "Mason", department: "Job-site Construction", area: "", project_group: "",
      group_role: "Member", status: "Present", archived: false },
  });
  expect(r.ok(), await r.text()).toBeTruthy();
  return (await r.json()).id;
}

/** A Maytungkulin account linked to `workerId`, signed in with its own password (as spec 39 does). */
async function account(username: string, workerId: string): Promise<User> {
  const made = await office.post("/api/users", {
    data: { name: `Test ${username}`, role: "Maytungkulin", phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, worker_id: workerId },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const c = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${first.token}` } });
  expect((await c.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } })).ok()).toBeTruthy();
  await c.dispose();
  return signIn(username, OWN);
}

/** Calls the API as `u`; returns the raw response. */
async function as(u: User, method: "GET" | "POST", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(`/api${path}`, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

const saveUser = (u: User, changes: Record<string, unknown>) =>
  office.put(`/api/users/${u.id}`, { data: { name: u.name, role: u.role, phone: "", username: u.username, assigned_area_ids: [], is_active: true, ...changes } });
const waitingAbout = async (workerId: string): Promise<ProfileRequest> =>
  (await (await office.get("/api/profile-requests")).json()).find((r: ProfileRequest) => r.worker_id === workerId && r.status === "Pending");
const accessLog = async (): Promise<{ summary: string; actor_name: string; target_name: string }[]> => (await (await office.get("/api/access")).json()).audit;

/** Opens `path` signed in as `username`, once the portal shows and the server has greeted its live connection. */
async function openPortal(browser: Browser, username: string, path = "/", options: BrowserContextOptions = {}) {
  const context = await browser.newContext({ baseURL: BASE_URL, ...options });
  const page = await context.newPage();
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    if (r.url().includes("/api/") && r.status() >= 400) problems.push(`${r.status()} ${new URL(r.url()).pathname}`);
  });
  let live = false;
  page.on("websocket", (ws) => ws.on("framereceived", (f) => {
    if (String(f.payload).includes("Hello")) live = true;
  }));
  expect((await page.request.post("/api/auth/login", { data: { username, password: OWN } })).ok()).toBeTruthy();
  await page.goto(path);
  await expect(page.getByTestId("portal")).toBeVisible({ timeout: 30_000 });
  // An office change made before the greeting would never reach this page.
  await expect.poll(() => live, { message: "the live connection is up", timeout: 15_000 }).toBe(true);
  return { context, page, problems };
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const sample = await office.post("/api/settings/sample-data", { data: CONFIRM.sampleData });
  expect(sample.ok(), await sample.text()).toBeTruthy();
  wLog = await worker("Log Check Worker", "0917 000 4401");
  wStale = await worker("Stale Form Worker", "0917 000 4402");
  wBounds = await worker("Bounds Check Worker", "0917 000 4403");
  wLive = await worker("Live Check Worker", "0917 000 4404");
  wRelink = await worker("Relink Check Worker", "0917 000 4405");
  wOther = await worker("Relink Other Worker", "0917 000 4406");
  mLog = await account("portal.log", wLog);
  mStale = await account("portal.stale", wStale);
  mBounds = await account("portal.bounds", wBounds);
  await account("portal.live", wLive);
  mRelink = await account("portal.relink", wRelink);
});

test.afterAll(async () => office?.dispose());

test("the access log names the details asked for and decided, never their values", async () => {
  const asked = await as(mLog, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: "0917 000 4401", new: "0917 000 4499" }], reason: "New SIM" });
  expect(asked.status, asked.text).toBe(200);
  expect((await accessLog()).some((e) => e.summary === "Asked the office to change: Mobile number" && e.actor_name === mLog.name), "the ask is logged").toBeTruthy();
  const ok = await office.post(`/api/profile-requests/${asked.json().id}/approve`, { data: { note: "Updated." } });
  expect(ok.ok(), await ok.text()).toBeTruthy();
  expect((await accessLog()).some((e) => e.summary === "Approved a profile change: Mobile number" && e.target_name === mLog.name), "the approval is logged").toBeTruthy();
  const moved = await as(mLog, "POST", "/portal/profile-requests", { changes: [{ field: "address", old: "", new: "44 Log Street" }], reason: "" });
  expect(moved.status, moved.text).toBe(200);
  const no = await office.post(`/api/profile-requests/${moved.json().id}/reject`, { data: { note: "Please bring proof." } });
  expect(no.ok(), await no.text()).toBeTruthy();
  const log = JSON.stringify(await accessLog());
  expect(log).toContain("Did not approve a profile change: Home address");
  for (const value of ["0917 000 4401", "0917 000 4499", "44 Log Street", "New SIM", "Please bring proof."]) {
    expect(log, "labels only, never values").not.toContain(value);
  }
});

test("deep links to staff pages land on the portal", async ({ browser }) => {
  const { context, page, problems } = await openPortal(browser, "portal.log");
  for (const path of ["/people", "/workforce", "/settings"]) {
    await page.goto(path);
    await expect(page.getByTestId("portal"), path).toContainText("My page · Service 5 Management");
    await expect(page.getByTestId("portal-today"), path).toBeVisible();
    await expect(page.getByTestId("sidebar"), path).toHaveCount(0);
  }
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

// The header comes from WP1, which marks every /api reply `Cache-Control: no-store`.
test("portal replies are never stored by the browser or a proxy", async () => {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${mLog.token}` } });
  const r = await ctx.get("/api/portal");
  expect(r.status()).toBe(200);
  expect(r.headers()["cache-control"] ?? "", "a worker's own record").toContain("no-store");
  await ctx.dispose();
});

test("a profile form left open follows the office's later change and never undoes it", async ({ browser }) => {
  const jo = await as(mStale, "POST", "/portal/job-orders/requests", { date: manilaDay(1) });
  expect(jo.status, jo.text).toBe(200);
  // No service worker, so the page's own requests can be held back further down.
  const { context, page, problems } = await openPortal(browser, "portal.stale", "/", { serviceWorkers: "block" });
  await page.getByTestId("tab-My Profile").click();
  await expect(page.getByTestId("portal-field-phone")).toHaveValue("0917 000 4402");

  // The office changes the phone, then answers the job order: the open form reloads without a remount.
  const edited = await office.put(`/api/workers/${wStale}/profile`, { data: { phone: "0917 000 4410" } });
  expect(edited.ok(), await edited.text()).toBeTruthy();
  expect((await office.post(`/api/job-orders/requests/${jo.json().id}/approve`)).ok()).toBeTruthy();
  await expect(page.getByTestId("portal-field-phone"), "an untouched field follows the server").toHaveValue("0917 000 4410");
  await expect(page.getByTestId("portal-profile-send"), "nothing typed, nothing to send").toBeDisabled();

  await page.getByTestId("portal-field-address").fill("44 Sample Street");
  await page.getByTestId("portal-profile-send").click();
  await expect(page.getByTestId("portal-waiting")).toBeVisible();
  const asked = await waitingAbout(wStale);
  expect(asked.changes, "only the field the worker touched").toEqual([{ field: "address", old: "", new: "44 Sample Street" }]);
  const ok = await office.post(`/api/profile-requests/${asked.id}/approve`, { data: { note: "" } });
  expect(ok.ok(), await ok.text()).toBeTruthy();
  const now = Object.fromEntries(((await as(mStale, "GET", "/portal")).json() as Portal).worker!.details);
  expect(now, "the office's phone stays").toMatchObject({ phone: "0917 000 4410", address: "44 Sample Street" });
  await expect(page.getByTestId("portal-waiting")).toHaveCount(0);

  // A send refused as out of date reloads the details and keeps only what the worker typed.
  const seen = await (await page.request.get("/api/portal")).json();
  let sent = false;
  page.on("request", (r) => {
    if (r.method() === "POST" && r.url().endsWith("/api/portal/profile-requests")) sent = true;
  });
  // Until the worker sends, the page keeps the record it has, whatever live signal arrives.
  await page.route("**/api/portal", (route) => (sent ? route.continue() : route.fulfill({ json: seen })));
  await page.getByTestId("portal-field-address").fill("45 Sample Street");
  const moved = await office.put(`/api/workers/${wStale}/profile`, { data: { address: "46 Office Street", emergencyContact: "Office Contact" } });
  expect(moved.ok(), await moved.text()).toBeTruthy();
  await page.getByTestId("portal-profile-send").click();
  await expect(page.getByTestId("toast").filter({ hasText: "changed since you opened this page" })).toBeVisible();
  await expect(page.getByTestId("portal-field-emergencyContact"), "reloaded").toHaveValue("Office Contact");
  await expect(page.getByTestId("portal-field-address"), "what the worker typed stays").toHaveValue("45 Sample Street");
  await page.getByTestId("portal-profile-send").click();
  await expect(page.getByTestId("portal-waiting")).toBeVisible();
  expect((await waitingAbout(wStale)).changes).toEqual([{ field: "address", old: "46 Office Street", new: "45 Sample Street" }]);
  expect(problems.filter((p) => p.startsWith("script error")), problems.join("\n")).toEqual([]);
  await context.close();
});

test("job order requests: yesterday to two weeks ahead in Manila, and at most 3 waiting", async () => {
  // Not across Manila midnight: the test and the server must agree on today.
  const left = 86_400_000 - ((Date.now() + 8 * 3_600_000) % 86_400_000);
  if (left < 10_000) await new Promise((r) => setTimeout(r, left + 1_000));
  for (const [offset, when] of [[-2, "two days ago"], [15, "15 days ahead"], [365, "a year ahead"]] as const) {
    const r = await as(mBounds, "POST", "/portal/job-orders/requests", { date: manilaDay(offset) });
    expect(r.status, `${when}: ${r.text}`).toBe(400);
    expect(r.text).toContain("up to two weeks ahead");
  }
  expect((await as(mBounds, "POST", "/portal/job-orders/requests", { date: "next week" })).status).toBe(400);
  const ids: string[] = [];
  for (const offset of [-1, 1, 14]) {
    const r = await as(mBounds, "POST", "/portal/job-orders/requests", { date: manilaDay(offset) });
    expect(r.status, r.text).toBe(200);
    ids.push(r.json().id);
  }
  const fourth = await as(mBounds, "POST", "/portal/job-orders/requests", { date: manilaDay(2) });
  expect(fourth.status, "a 4th waiting request").toBe(409);
  expect(fourth.text).toContain("waiting for the office");
  // Once the office answers one, the worker can ask again.
  expect((await office.post(`/api/job-orders/requests/${ids[0]}/approve`)).ok()).toBeTruthy();
  const again = await as(mBounds, "POST", "/portal/job-orders/requests", { date: manilaDay(2) });
  expect(again.status, again.text).toBe(200);
});

test("after a relink the portal lists only requests about the worker linked now", async () => {
  const asked = await as(mRelink, "POST", "/portal/profile-requests", { changes: [{ field: "address", old: "", new: "47 Sample Street" }], reason: "" });
  expect(asked.status, asked.text).toBe(200);
  const jo = await as(mRelink, "POST", "/portal/job-orders/requests", { date: manilaDay(1) });
  expect(jo.status, jo.text).toBe(200);
  expect((await saveUser(mRelink, { worker_id: wOther })).ok()).toBeTruthy();
  let me = await signIn("portal.relink", OWN);
  const other = await as(me, "GET", "/portal");
  expect(other.json().worker.id).toBe(wOther);
  expect(other.json().profile_requests, "nothing asked about the earlier worker").toEqual([]);
  expect(other.json().job_order_requests).toEqual([]);
  expect(other.text, "the earlier worker appears nowhere").not.toContain(wRelink);
  // Linked back, they show again: hidden, not lost.
  expect((await saveUser(me, { worker_id: wRelink })).ok()).toBeTruthy();
  me = await signIn("portal.relink", OWN);
  const back: Portal = (await as(me, "GET", "/portal")).json();
  expect(back.profile_requests.map((r) => r.id)).toEqual([asked.json().id]);
  expect(back.job_order_requests.map((r) => r.id)).toEqual([jo.json().id]);
});

test("GET /api/portal answers in under 300 ms (p95 of 20), and the portal opens promptly", async ({ browser }) => {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${mBounds.token}` } });
  expect((await ctx.get("/api/portal")).ok(), "warm-up").toBeTruthy();
  const ms: number[] = [];
  for (let i = 0; i < 20; i++) {
    const t = performance.now();
    const r = await ctx.get("/api/portal");
    ms.push(performance.now() - t);
    expect(r.ok()).toBeTruthy();
  }
  await ctx.dispose();
  ms.sort((a, b) => a - b);
  const p = (q: number) => Math.round(ms[Math.ceil((q / 100) * ms.length) - 1]);
  console.log(`GET /api/portal x${ms.length}: p50 ${p(50)} ms, p95 ${p(95)} ms, max ${p(100)} ms`);
  expect(p(95), "a typical API read (10_PERFORMANCE_REQUIREMENTS)").toBeLessThan(300);

  const context = await browser.newContext({ baseURL: BASE_URL });
  const page = await context.newPage();
  expect((await page.request.post("/api/auth/login", { data: { username: "portal.bounds", password: OWN } })).ok()).toBeTruthy();
  const t0 = Date.now();
  await page.goto("/");
  await expect(page.getByTestId("portal-today")).toBeVisible({ timeout: 30_000 });
  const opened = Date.now() - t0;
  console.log(`portal opened (load to today's card): ${opened} ms`);
  expect(opened, "a generous ceiling: a cold start loads the whole app").toBeLessThan(15_000);
  await context.close();
});

// Needs WP3A: a Maytungkulin hears only signals addressed to them, so the server must
// signal the account linked to a changed worker. WP7's sync.rs change covers reconnects.
test("an office change to the worker's assignment reaches the open portal within about 5 s", async ({ browser }) => {
  const { context, page } = await openPortal(browser, "portal.live");
  await expect(page.getByTestId("portal-today")).toBeVisible();
  const task = "Live check: point the east wall";
  const t0 = Date.now();
  const r = await office.put(`/api/workers/${wLive}/assignment`, { data: { specific_task: task } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await expect(page.getByTestId("portal-today")).toContainText(task, { timeout: 5_000 });
  console.log(`portal live update: shown ${Date.now() - t0} ms after the office's change`);
  await context.close();
});
