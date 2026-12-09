/**
 * Sign-in, sessions, live connections and HTTP security (WP1): writes from
 * another site's page, sessions and live updates ending when an account
 * changes, who may manage Maytungkulin accounts, and the security headers.
 * Accounts are made through the admin API on the sample estate; nothing here
 * uses real people's data.
 */
import { randomBytes } from "node:crypto";
import { request as httpRequest } from "node:http";
import { APIRequestContext, Browser, BrowserContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const FIRST = "first-password-2026";
const OWN = "sessions own passphrase 2026";
const EVIL = "http://evil.example";
const FROM_ELSEWHERE = "Changes can only be made from this site's own pages.";

type Worker = { id: string; archived: boolean };
type Account = User & { worker_id: string | null; is_active: boolean; must_change_password: boolean };

let office: APIRequestContext;
let free: Worker[] = [];
let clerk: Account;
let temporary = "";

/** One account, signed in with its own password (new accounts must change the first one). */
async function account(username: string, role: string, extra: Record<string, unknown> = {}): Promise<Account> {
  const made = await office.post("/api/users", {
    data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, ...extra },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const c = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${first.token}` } });
  const changed = await c.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  await c.dispose();
  return (await signIn(username, OWN)) as Account;
}

/** Calls the API as `u`; returns the raw response. */
async function as(u: User, method: "GET" | "POST" | "PUT", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(`/api${path}`, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

/** The account form as the People page sends it, with `changes` applied. */
const form = (u: Account, changes: Record<string, unknown> = {}) => ({
  name: u.name, role: u.role, phone: "", username: u.username, assigned_area_ids: u.assigned_area_ids, is_active: true, worker_id: u.worker_id, ...changes,
});
const edit = (u: Account, changes: Record<string, unknown>) => office.put(`/api/users/${u.id}`, { data: form(u, changes) });

type Tab = { page: Page; context: BrowserContext; live: { open: boolean; closed: boolean } };

/** A browser tab signed in as `username`, once its live connection is open. */
async function openTab(browser: Browser, username: string, ready: string): Promise<Tab> {
  const context = await browser.newContext({ baseURL: BASE_URL });
  const page = await context.newPage();
  const live = { open: false, closed: false };
  page.on("websocket", (ws) => {
    if (!ws.url().endsWith("/ws")) return;
    let hello = false;
    ws.on("framereceived", (f) => {
      if (String(f.payload).includes('"Hello"')) hello = live.open = true;
    });
    // Only the connection that opened counts (a refused reconnect closes too).
    ws.on("close", () => {
      if (hello) live.closed = true;
    });
  });
  const login = await page.request.post("/api/auth/login", { data: { username, password: OWN } });
  expect(login.ok(), `sign-in as ${username}: ${login.status()}`).toBeTruthy();
  await page.goto("/");
  await expect(page.locator(ready)).toBeVisible({ timeout: 30_000 });
  await expect.poll(() => live.open, { timeout: 15_000, message: "the live connection opens" }).toBe(true);
  return { page, context, live };
}

/** The tab's live connection closed and the tab is back on the sign-in page. */
async function signedOut(tab: Tab) {
  await expect.poll(() => tab.live.closed, { timeout: 15_000, message: "the live connection closes" }).toBe(true);
  await expect(tab.page.getByTestId("login-form")).toBeVisible({ timeout: 15_000 });
}

/** Asks for a live connection the way a browser does; resolves with the status (101: opened). */
function upgrade(token: string, extra: Record<string, string> = {}): Promise<number> {
  const url = new URL(BASE_URL);
  return new Promise((resolve, reject) => {
    const req = httpRequest({
      // The server listens on IPv4; "localhost" may resolve to ::1 first.
      host: url.hostname === "localhost" ? "127.0.0.1" : url.hostname,
      port: Number(url.port),
      path: "/ws",
      headers: {
        host: url.host,
        connection: "Upgrade",
        upgrade: "websocket",
        "sec-websocket-version": "13",
        "sec-websocket-key": randomBytes(16).toString("base64"),
        authorization: `Bearer ${token}`,
        ...extra,
      },
    });
    req.on("upgrade", (res, socket) => {
      socket.destroy();
      resolve(res.statusCode ?? 0);
    });
    req.on("response", (res) => {
      res.resume();
      resolve(res.statusCode ?? 0);
    });
    req.on("error", reject);
    req.end();
  });
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  // The sample estate with its sample workforce (as specs 37 and 39 do).
  const sample = await office.post("/api/settings/sample-data", { data: { confirm: "sample-data" } });
  expect(sample.ok(), await sample.text()).toBeTruthy();
  free = (await (await office.get("/api/workers")).json()).filter((w: Worker) => !w.archived);
  expect(free.length, "the sample workforce").toBeGreaterThanOrEqual(6);
  // "Add people & reset passwords" and nothing else.
  clerk = await account("sessions.clerk", "OfficeStaff");
  const grant = await office.put("/api/access", { data: { changes: [{ user_id: clerk.id, access: { granted: ["ManagePeople"], revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
});

test.afterAll(async () => office?.dispose());

test("a write from another site's page is refused and changes nothing", async () => {
  const before = (await (await office.get("/api/auth/me")).json()).appearance;
  const projects = (await (await office.get("/api/work-items")).json()).length;
  expect(projects, "the sample estate has projects").toBeGreaterThan(0);
  const look = { design: before?.design === "GoldenGate" ? "Classic" : "GoldenGate", color: "Light", window: "FullScreen" };
  for (const headers of [{ origin: EVIL }, { origin: "null" }, { "sec-fetch-site": "cross-site" }]) {
    const save = await office.put("/api/auth/appearance", { data: look, headers });
    expect(save.status(), `appearance ${JSON.stringify(headers)}`).toBe(403);
    expect(await save.text()).toContain(FROM_ELSEWHERE);
    const clear = await office.post("/api/settings/clear-data", { data: { confirm: "clear-data" }, headers });
    expect(clear.status(), `clear-data ${JSON.stringify(headers)}`).toBe(403);
    expect(await clear.text()).toContain(FROM_ELSEWHERE);
  }
  expect((await (await office.get("/api/auth/me")).json()).appearance, "the look is unchanged").toEqual(before);
  expect((await (await office.get("/api/work-items")).json()).length, "nothing was cleared").toBe(projects);
  expect((await office.get("/api/work-items", { headers: { origin: EVIL } })).status(), "reading is never refused").toBe(200);

  // This site's own page, and tools that send no Origin at all, are not refused for where they come from.
  const own = await office.put("/api/auth/appearance", { data: look, headers: { origin: new URL(BASE_URL).origin, "sec-fetch-site": "same-origin" } });
  expect(own.status(), await own.text()).toBe(204);
  const tool = await office.put("/api/auth/appearance", { data: before ?? {} });
  expect(tool.status(), await tool.text()).toBe(204);
  expect((await (await office.get("/api/auth/me")).json()).appearance).toEqual(before);
});

test("deactivating someone closes their live connection and sends their open page to sign-in", async ({ browser }) => {
  const monitor = await account("sessions.off", "SiteMonitor");
  const tab = await openTab(browser, "sessions.off", "main");
  const off = await edit(monitor, { is_active: false });
  expect(off.ok(), await off.text()).toBeTruthy();
  await signedOut(tab);
  expect((await as(monitor, "GET", "/notifications")).status).toBe(401);
  await tab.context.close();
});

test("a role change signs the person out and starts them from the new role's defaults", async ({ browser }) => {
  const staff = await account("sessions.role", "OfficeStaff");
  const grant = await office.put("/api/access", {
    data: { changes: [{ user_id: staff.id, access: { granted: ["AccessConstruction", "ViewWorkforceReports"], revoked: [] } }] },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  const tab = await openTab(browser, "sessions.role", "main");
  const changed = await edit(staff, { role: "SiteMonitor" });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  await signedOut(tab);
  expect((await as(staff, "GET", "/notifications")).status, "the old session ended").toBe(401);
  const again = await as(await signIn("sessions.role", OWN), "GET", "/auth/me");
  const me = again.json();
  expect(me.role).toBe("SiteMonitor");
  expect(me.access, "grants made for the old role are gone").toEqual({ granted: [], revoked: [] });
  expect(me.permissions).not.toContain("ViewWorkforceReports");
  const { audit } = await (await office.get("/api/access")).json();
  expect(audit.map((a: { summary: string }) => a.summary)).toContain(
    "Role changed from Office Staff to Site Monitor (access reset to the role's defaults); signed out",
  );
  await tab.context.close();
});

test("relinking a Maytungkulin sends their open portal back to sign-in", async ({ browser }) => {
  const worker = await account("sessions.relink", "Maytungkulin", { worker_id: free[0].id });
  const tab = await openTab(browser, "sessions.relink", '[data-testid="portal"]');
  const relinked = await edit(worker, { worker_id: free[1].id });
  expect(relinked.ok(), await relinked.text()).toBeTruthy();
  await signedOut(tab);
  await expect(tab.page.getByTestId("portal")).toHaveCount(0);
  const again = await signIn("sessions.relink", OWN);
  expect((await as(again, "GET", "/portal")).json().worker.id, "the new link shows the new record").toBe(free[1].id);
  await tab.context.close();
});

test("Add people alone can't create, relink, edit or reset a Maytungkulin account", async () => {
  const target = await account("sessions.target", "Maytungkulin", { worker_id: free[2].id });
  const refused = async (what: string, r: Promise<{ status: number; text: string }>) => {
    const res = await r;
    expect(res.status, `${what}: ${res.text}`).toBe(403);
    expect(res.text, what).toContain("Maytungkulin");
  };
  const newWorkerAccount = (username: string) => ({
    name: `Test ${username}`, role: "Maytungkulin", phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, worker_id: free[3].id,
  });
  await refused("creating one", as(clerk, "POST", "/users", newWorkerAccount("sessions.nope")));
  await refused("relinking one", as(clerk, "PUT", `/users/${target.id}`, form(target, { worker_id: free[3].id })));
  await refused("editing one", as(clerk, "PUT", `/users/${target.id}`, form(target, { name: "Test renamed" })));
  await refused("resetting one's password", as(clerk, "POST", `/users/${target.id}/reset-password`));
  const portal = await as(target, "GET", "/portal");
  expect(portal.status, "the worker is still signed in").toBe(200);
  expect(portal.json().worker.id, "and still linked to their own record").toBe(free[2].id);

  // Ordinary accounts are still the clerk's to add.
  const helper = await as(clerk, "POST", "/users", { ...newWorkerAccount("sessions.helper"), role: "OfficeStaff", worker_id: null });
  expect(helper.status, helper.text).toBe(200);
  // With the workforce permission as well, a Maytungkulin account is too.
  const grant = await office.put("/api/access", {
    data: { changes: [{ user_id: clerk.id, access: { granted: ["ManagePeople", "ManageWorkforce"], revoked: [] } }] },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  const allowed = await as(clerk, "POST", "/users", newWorkerAccount("sessions.allowed"));
  expect(allowed.status, allowed.text).toBe(200);
  const back = await office.put("/api/access", { data: { changes: [{ user_id: clerk.id, access: { granted: ["ManagePeople"], revoked: [] } }] } });
  expect(back.ok(), await back.text()).toBeTruthy();
});

test("an admin password reset signs a Maytungkulin out", async ({ browser }) => {
  const worker = await account("sessions.reset", "Maytungkulin", { worker_id: free[4].id });
  const tab = await openTab(browser, "sessions.reset", '[data-testid="portal"]');
  const reset = await office.post(`/api/users/${worker.id}/reset-password`);
  expect(reset.ok(), await reset.text()).toBeTruthy();
  temporary = (await reset.json()).temporary_password;
  await signedOut(tab);
  expect((await as(worker, "GET", "/portal")).status).toBe(401);
  await tab.context.close();
});

test("live updates are refused while a new password is pending, and to another site's page", async () => {
  expect(temporary, "set by the reset above").not.toBe("");
  const pending = (await signIn("sessions.reset", temporary)) as Account;
  expect(pending.must_change_password).toBe(true);
  expect(await upgrade(pending.token), "a pending password change").toBe(403);
  const fine = await signIn("sessions.clerk", OWN);
  expect(await upgrade(fine.token), "an account in good standing").toBe(101);
  expect(await upgrade(fine.token, { origin: EVIL }), "another site's page").toBe(403);
});

test("an Office Staff account can't deactivate itself or change its own role", async () => {
  for (const changes of [{ is_active: false }, { role: "SiteMonitor" }, { role: "OfficeAdmin" }]) {
    const r = await as(clerk, "PUT", `/users/${clerk.id}`, form(clerk, changes));
    expect(r.status, `${JSON.stringify(changes)}: ${r.text}`).toBe(400);
    expect(r.text).toContain("You can't deactivate yourself or change your own role");
  }
  const me = (await as(clerk, "GET", "/auth/me")).json();
  expect(me.role).toBe("OfficeStaff");
  expect(me.is_active).toBe(true);
});

test("API replies carry the security headers; HTTPS through a trusted proxy adds HSTS and Secure cookies", async () => {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL });
  try {
    const replies = [await ctx.get("/api/auth/options"), await office.get("/api/users")];
    for (const r of replies) {
      const h = r.headers();
      expect(h["x-content-type-options"], r.url()).toBe("nosniff");
      expect(h["x-frame-options"], r.url()).toBe("SAMEORIGIN");
      expect(h["referrer-policy"], r.url()).toBe("same-origin");
      expect(h["content-security-policy"], r.url()).toContain("default-src 'self'");
      // The exact policy (D-114): this string and `CSP` in backend/src/net.rs must change together.
      expect(h["content-security-policy"], r.url()).toBe("default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; worker-src 'self' blob:; manifest-src 'self'; frame-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'");
      expect(h["content-security-policy"], r.url()).toContain("connect-src 'self'");
      expect(h["content-security-policy"], "no live connections to other hosts").not.toMatch(/\bwss?:/);
      expect(h["cache-control"], r.url()).toBe("no-store");
      expect(h["strict-transport-security"], "plain HTTP").toBeUndefined();
    }

    const plain = await ctx.post("/api/auth/login", { data: { username: "sessions.clerk", password: OWN } });
    expect(plain.ok(), await plain.text()).toBeTruthy();
    expect(plain.headers()["set-cookie"]).toContain("sm_session=");
    expect(plain.headers()["set-cookie"]).not.toContain("Secure");
    expect(plain.headers()["strict-transport-security"]).toBeUndefined();

    // This machine counts as a trusted proxy, so its X-Forwarded-Proto is believed.
    const https = await ctx.post("/api/auth/login", { data: { username: "sessions.clerk", password: OWN }, headers: { "x-forwarded-proto": "https" } });
    expect(https.ok(), await https.text()).toBeTruthy();
    expect(https.headers()["set-cookie"]).toMatch(/sm_session=[^;]+;.*; Secure/);
    expect(https.headers()["strict-transport-security"]).toContain("max-age=");
  } finally {
    await ctx.dispose();
  }
});

test("a Maytungkulin whose worker record was removed can still be edited and deactivated", async () => {
  const gone = free[5];
  const worker = await account("sessions.gone", "Maytungkulin", { worker_id: gone.id });
  const removed = await office.post("/api/workers/delete", { data: { ids: [gone.id] } });
  expect(removed.ok(), await removed.text()).toBeTruthy();
  // The stored link now points at nothing; saving it unchanged still works.
  const renamed = await edit(worker, { name: "Test sessions.gone (left)" });
  expect(renamed.status(), await renamed.text()).toBe(200);
  const off = await edit(worker, { name: "Test sessions.gone (left)", is_active: false });
  expect(off.status(), await off.text()).toBe(200);
  expect((await as(worker, "GET", "/portal")).status, "deactivation signs the worker out").toBe(401);
  // A new link must still point at a worker that exists.
  const bad = await edit(worker, { is_active: false, worker_id: "00000000-0000-4000-8000-000000000000" });
  expect(bad.status(), await bad.text()).toBe(400);
});

test("the same clear-data request without another site's Origin goes through", async () => {
  let cleared = false;
  try {
    const clear = await office.post("/api/settings/clear-data", { data: { confirm: "clear-data" } });
    expect(clear.status(), await clear.text()).toBe(204);
    cleared = true;
    expect((await (await office.get("/api/work-items")).json()).length, "the estate is empty").toBe(0);
  } finally {
    // Put the sample estate back for whatever runs next.
    if (cleared) {
      const sample = await office.post("/api/settings/sample-data", { data: { confirm: "sample-data" } });
      expect(sample.ok(), await sample.text()).toBeTruthy();
    }
  }
  expect((await (await office.get("/api/work-items")).json()).length, "the sample estate is back").toBeGreaterThan(0);
});
