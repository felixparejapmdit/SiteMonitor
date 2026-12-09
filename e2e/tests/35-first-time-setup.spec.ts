/**
 * First-time setup and account safety. A fresh install has no accounts and
 * opens on the setup screen; only the one-time setup code creates the first
 * Office Admin, exactly once. "Add people" alone can't create, promote or take
 * over an administrator, and the last administrator stays one even under
 * concurrent changes. A package from another installation brings history,
 * never sign-in. Private photos don't outlive the session in the browser.
 */
import { APIRequestContext, APIResponse, request as pwRequest } from "@playwright/test";
import {
  BASE_URL,
  CONFIRM,
  DEMO_PASSWORD,
  SETUP_PASSWORD,
  completeSetup,
  expect,
  pngBuffer,
  resetDatabase,
  resetDatabaseEmpty,
  setupCode,
  signIn,
  signInPage,
  test,
  userFor,
} from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const as = (token: string) => pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${token}` } });
const anon = () => pwRequest.newContext({ baseURL: BASE_URL });
const FIRST = "first password 2026";
const ADMINISTRATION = ["ManagePeople", "ManageAccess", "ManageSettings"];
const PASS = "package passphrase 35";
const hexPass = (p: string) => ({ "x-backup-passphrase": Buffer.from(p, "utf8").toString("hex") });

type Person = { id: string; name: string; role: string; phone: string; username: string; assigned_area_ids: string[]; is_active: boolean; permissions: string[] };
const newPerson = (username: string, role: string) => ({ name: `Person ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST });
const edit = (u: Person) => ({ name: u.name, role: u.role, phone: u.phone, username: u.username, assigned_area_ids: u.assigned_area_ids, is_active: u.is_active });

/** Signs a new account in and sets its own password (new accounts must first). */
async function firstSignIn(username: string, own: string): Promise<APIRequestContext> {
  const ctx = await anon();
  const session = await (await ctx.post("/api/auth/login", { data: { username, password: FIRST } })).json();
  await ctx.dispose();
  const me = await as(session.token);
  const changed = await me.post("/api/auth/password", { data: { current_password: FIRST, new_password: own } });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  return me;
}

async function refused(res: Promise<APIResponse>, what: string, status = 403) {
  const r = await res;
  expect(r.status(), `${what}: ${await r.text()}`).toBe(status);
}

// Later specs expect the sample estate with the demo accounts.
test.afterAll(() => resetDatabase());

test("a fresh install opens on first-time setup; only the setup code creates the administrator, once", async ({ browser }) => {
  resetDatabaseEmpty();
  const page = await browser.newPage();
  await page.goto("/");
  await expect(page.getByTestId("setup-box")).toBeVisible();
  await expect(page.getByTestId("login-form")).toHaveCount(0);

  const code = await setupCode();
  const ctx = await anon();
  const attempt = (data: object) => ctx.post("/api/setup", { data: { code, name: "Liza Marquez", username: "liza", password: SETUP_PASSWORD, ...data } });
  await refused(attempt({ code: "AAAA-BBBB-CCCC-DDDD" }), "a wrong code");
  await refused(attempt({ password: ` ${SETUP_PASSWORD}` }), "a leading space is refused, not trimmed", 400);
  await refused(attempt({ username: "x" }), "a too-short username", 400);
  await refused(ctx.post("/api/auth/login", { data: { username: "marco", password: DEMO_PASSWORD } }), "no demo accounts exist", 401);

  // The screen sends nothing until the confirmation matches.
  await page.getByTestId("setup-code").fill(code.toLowerCase());
  await page.getByTestId("setup-name").fill("Liza Marquez");
  await page.getByTestId("setup-username").fill("liza");
  await page.getByTestId("setup-password").fill(SETUP_PASSWORD);
  await page.getByTestId("setup-confirm").fill(`${SETUP_PASSWORD}x`);
  await expect(page.getByTestId("setup-submit")).toBeDisabled();
  await page.getByTestId("setup-confirm").fill(SETUP_PASSWORD);
  await page.getByTestId("setup-submit").click();
  const sidebar = page.getByTestId("sidebar");
  await expect(sidebar.getByRole("link", { name: "People", exact: true })).toBeVisible();

  // Done for good: the options, the same code and a reload all find it closed.
  expect((await (await ctx.get("/api/auth/options")).json()).setup_needed).toBe(false);
  const again = await attempt({ username: "second" });
  expect(again.status()).toBe(403);
  expect(await again.text()).toContain("already set up");
  await page.reload();
  await expect(sidebar).toBeVisible();
  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await expect(page.getByTestId("login-form")).toBeVisible();
  await expect(page.getByTestId("setup-box")).toHaveCount(0);

  const liza = await signIn("liza", SETUP_PASSWORD);
  expect(liza.role).toBe("OfficeAdmin");
  expect(liza.permissions).toEqual(expect.arrayContaining(ADMINISTRATION));
  await ctx.dispose();
  await page.close();
});

test("concurrent setup requests create exactly one administrator", async () => {
  resetDatabaseEmpty();
  const code = await setupCode();
  const ctx = await anon();
  const results = await Promise.all(
    ["one", "two", "three", "four", "five"].map((n) => ctx.post("/api/setup", { data: { code, name: `Admin ${n}`, username: `admin.${n}`, password: SETUP_PASSWORD } })),
  );
  const statuses = results.map((r) => r.status());
  expect(statuses.filter((s) => s === 200), statuses.join(",")).toHaveLength(1);
  expect(statuses.filter((s) => s !== 200).every((s) => s === 403), statuses.join(",")).toBe(true);
  const winner = await results.find((r) => r.ok())!.json();
  const admin = await as(winner.token);
  expect(await (await admin.get("/api/users")).json()).toHaveLength(1);
  await ctx.dispose();
});

test("the first administrator adds people; 'Add people' alone can't create, promote or take over an administrator", async () => {
  resetDatabaseEmpty();
  const admin = await as((await completeSetup()).token);
  const create = async (ctx: APIRequestContext, username: string, role: string) => ctx.post("/api/users", { data: newPerson(username, role) });
  const made = async (username: string, role: string): Promise<Person> => {
    const r = await create(admin, username, role);
    expect(r.ok(), await r.text()).toBeTruthy();
    return r.json();
  };
  const second = await made("second.admin", "OfficeAdmin");
  const clerkUser = await made("clerk", "SiteMonitor");
  const monitor = await made("monitor", "SiteMonitor");
  const grant = await admin.put("/api/access", { data: { changes: [{ user_id: clerkUser.id, access: { granted: ["ManagePeople"], revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  const clerk = await firstSignIn("clerk", "clerk own passphrase");

  await refused(create(clerk, "sneaky.admin", "OfficeAdmin"), "creating an Office Admin");
  await refused(clerk.post(`/api/users/${second.id}/reset-password`), "resetting an administrator's password");
  await refused(clerk.put(`/api/users/${monitor.id}`, { data: { ...edit(monitor), role: "OfficeAdmin" } }), "promoting a Site Monitor");
  await refused(clerk.put(`/api/users/${second.id}`, { data: { ...edit(second), is_active: false } }), "switching an administrator off");
  await refused(create(clerk, "owner.two", "VipClient"), "access the clerk doesn't hold");
  await refused(clerk.put("/api/access", { data: { changes: [{ user_id: clerkUser.id, access: { granted: ["ManagePeople", "ManageAccess"], revoked: [] } }] } }), "granting itself Change access");

  // Within their own access it still works, and the administrator can do all of it.
  expect((await create(clerk, "helper", "SiteMonitor")).ok()).toBeTruthy();
  expect((await clerk.post(`/api/users/${monitor.id}/reset-password`)).ok()).toBeTruthy();
  expect((await admin.post(`/api/users/${second.id}/reset-password`)).ok()).toBeTruthy();
  const staff = await (await admin.get("/api/users")).json();
  expect(staff.map((u: Person) => u.username).sort()).toEqual(["clerk", "first.admin", "helper", "monitor", "second.admin"]);
});

test("the last administrator stays one, even when two administrators switch each other off at once", async () => {
  resetDatabaseEmpty();
  const a = await as((await completeSetup()).token);
  const second: Person = await (await a.post("/api/users", { data: newPerson("second.admin", "OfficeAdmin") })).json();
  const b = await firstSignIn("second.admin", "second admin passphrase");
  const first: Person = (await (await a.get("/api/users")).json()).find((u: Person) => u.username === "first.admin");

  const [ab, ba] = await Promise.all([
    a.put(`/api/users/${second.id}`, { data: { ...edit(second), is_active: false } }),
    b.put(`/api/users/${first.id}`, { data: { ...edit(first), is_active: false } }),
  ]);
  expect([ab, ba].filter((r) => r.ok()), `${ab.status()} ${ba.status()}`).toHaveLength(1);
  const [survivor, loser] = ab.ok() ? [a, b] : [b, a];
  // Switching someone off ends their sessions.
  expect((await loser.get("/api/users")).status()).toBe(401);
  const users: Person[] = await (await survivor.get("/api/users")).json();
  const admins = users.filter((u) => u.is_active && ADMINISTRATION.every((p) => u.permissions.includes(p)));
  expect(admins).toHaveLength(1);
  // Nor can the last one give their own administration away.
  await refused(survivor.put("/api/access", { data: { changes: [{ user_id: admins[0].id, access: { granted: [], revoked: ["ManageSettings"] } }] } }), "removing the last administrator's settings access", 400);
});

test("a package from another installation brings history, never sign-in", async () => {
  // The sample estate with its demo accounts plays the other installation.
  resetDatabase();
  const other = await as((await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin")).token);
  const theirs: Person[] = await (await other.get("/api/users")).json();
  const pkg = await other.post("/api/settings/backup", { headers: hexPass(PASS) });
  expect(pkg.ok(), await pkg.text()).toBeTruthy();
  const file = await pkg.text();

  resetDatabaseEmpty();
  const here = await as((await completeSetup("restorer", "Restoring Admin")).token);
  // A local "ana" exists already: the package's Ana keeps her records under another username.
  expect((await here.post("/api/users", { data: newPerson("ana", "SiteMonitor") })).ok()).toBeTruthy();
  const restored = await here.post("/api/settings/restore", { data: Buffer.from(file), headers: { "content-type": "application/octet-stream", ...hexPass(PASS), ...CONFIRM.restore } });
  expect(restored.ok(), await restored.text()).toBeTruthy();
  const report = await restored.json();
  expect([report.accounts_added, report.accounts_renamed]).toEqual([4, 1]);

  const users: (Person & { access: unknown })[] = await (await here.get("/api/users")).json();
  const imported = users.filter((u) => theirs.some((t) => t.id === u.id));
  expect(imported.map((u) => u.name).sort()).toEqual(theirs.map((t) => t.name).sort());
  for (const u of imported) {
    expect(u.is_active, u.name).toBe(false);
    expect(u.access, u.name).toEqual({ granted: [], revoked: [] });
  }
  expect(imported.find((u) => u.name === "Ana Santos")!.username).toBe("ana-2");
  const ctx = await anon();
  for (const username of ["marco", "victoria", "jun", "ana-2"]) {
    await refused(ctx.post("/api/auth/login", { data: { username, password: DEMO_PASSWORD } }), `${username} signs in`, 401);
  }
  // The estate came back, setup stays done, and this installation's administrator is unchanged.
  expect((await (await here.get("/api/work-items")).json()).length).toBeGreaterThan(0);
  expect((await (await ctx.get("/api/auth/options")).json()).setup_needed).toBe(false);
  expect((await signIn("restorer", SETUP_PASSWORD)).role).toBe("OfficeAdmin");
  await ctx.dispose();
});

test("private photos don't outlive the session: never HTTP-cached, offline copies cleared at sign-out", async ({ browser }) => {
  resetDatabase();
  const marco = await as((await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin")).token);
  const items = await (await marco.get("/api/work-items")).json();
  const image = `data:image/png;base64,${pngBuffer(320, 180).toString("base64")}`;
  const up = await marco.post("/api/photos", { data: { work_item_id: items[0].id, caption: "Private progress", image_data_url: image } });
  expect(up.ok(), await up.text()).toBeTruthy();
  const url: string = (await up.json()).image_url;
  expect(url).toMatch(/^\/uploads\//);
  expect((await marco.get(url)).headers()["cache-control"]).toBe("private, no-cache");

  const page = await browser.newPage();
  await signInPage(page, "OfficeAdmin");
  await page.goto("/");
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload();
  await expect.poll(() => page.evaluate(() => !!navigator.serviceWorker.controller)).toBe(true);
  const inCache = (u: string) =>
    page.evaluate(async (u) => {
      for (const name of await caches.keys()) if (await (await caches.open(name)).match(u)) return true;
      return false;
    }, u);
  expect(await page.evaluate(async (u) => (await fetch(u)).status, url)).toBe(200);
  await expect.poll(() => inCache(url), { message: "kept for offline use while signed in" }).toBe(true);
  // Offline and still signed in: the photo still shows.
  await page.context().setOffline(true);
  expect(await page.evaluate(async (u) => (await fetch(u)).status, url)).toBe(200);
  await page.context().setOffline(false);

  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await expect(page.getByTestId("login-form")).toBeVisible();
  expect(await inCache(url), "the offline copy is gone").toBe(false);
  expect(await page.evaluate(async (u) => (await fetch(u)).status, url), "and the server wants a session").toBe(401);
  await page.close();
});
