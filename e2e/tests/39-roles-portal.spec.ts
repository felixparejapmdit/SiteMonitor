/**
 * Integration plan, Phases 05 and 06: the Office Staff and Maytungkulin roles
 * (D-01), the account-to-worker link (D-02) and the Maytungkulin's own portal.
 * Accounts are made through the admin API on the sample estate; nothing here
 * uses real people's data.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, User, expect, pngBuffer, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const FIRST = "first-password-2026";
const OWN = "portal own passphrase 2026";
const NEW_PHONE = "0917 555 0101";

type Worker = { id: string; name: string; job_order: boolean; archived: boolean; status: string };
type Portal = {
  worker: { id: string; details: [string, string][] } | null;
  issues_job_orders: boolean;
  job_order_requests: { id: string; status: string; batch: { ids: string[]; date: string } }[];
  profile_requests: { id: string; status: string; decision_note: string }[];
};

let office: APIRequestContext;
let workers: Worker[] = [];
let wa: Worker, wb: Worker, wc: Worker;
let mA: User, mB: User, mU: User, staff: User;

/** One account, signed in with its own password (new accounts must change the first one). */
async function account(username: string, role: string, extra: Record<string, unknown> = {}): Promise<User> {
  const made = await office.post("/api/users", {
    data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, ...extra },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const c = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${first.token}` } });
  const changed = await c.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  await c.dispose();
  return signIn(username, OWN);
}

/** Calls the API as `u`; returns the raw response. */
async function as(u: User, method: "GET" | "POST" | "PUT", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(`/api${path}`, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

const phoneOf = (p: Portal) => p.worker!.details.find(([k]) => k === "phone")![1];
const saveUser = (u: User, changes: Record<string, unknown>) =>
  office.put(`/api/users/${u.id}`, { data: { name: u.name, role: u.role, phone: "", username: u.username, assigned_area_ids: [], is_active: true, ...changes } });

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  // The sample estate with its sample workforce (as spec 37 does).
  const sample = await office.post("/api/settings/sample-data", { data: CONFIRM.sampleData });
  expect(sample.ok(), await sample.text()).toBeTruthy();
  workers =(await (await office.get("/api/workers")).json()).filter((w: Worker) => !w.archived);
  wa = workers.find((w) => w.job_order)!;
  [wb, wc] = workers.filter((w) => w.id !== wa.id);
  expect(wa && wb && wc, "the sample estate has workers, one with job orders").toBeTruthy();
  const ana = (await (await office.get("/api/users")).json()).find((u: { username: string }) => u.username === "ana");
  mA = await account("portal.a", "Maytungkulin", { worker_id: wa.id });
  mB = await account("portal.b", "Maytungkulin", { worker_id: wb.id });
  mU = await account("portal.unlinked", "Maytungkulin");
  staff = await account("office.staff", "OfficeStaff", { assigned_area_ids: ana.assigned_area_ids });
});

test.afterAll(async () => office?.dispose());

test("Office Staff starts with nothing, gets only what is granted, and stays in its zones", async () => {
  expect((await as(staff, "GET", "/auth/me")).json().permissions).toEqual([]);
  expect((await as(staff, "GET", "/workers")).status, "no workforce without a grant").toBe(403);
  expect((await as(staff, "GET", "/access")).status).toBe(403);
  // No workspace granted: no projects, issues or schedule, whatever the zones.
  for (const path of ["/work-items", "/decisions", "/agenda"]) {
    const r = await as(staff, "GET", path);
    const list = r.status === 200 ? (Array.isArray(r.json()) ? r.json() : r.json().items) : [];
    expect(r.status === 403 || (r.status === 200 && list.length === 0), `${path} → ${r.status} ${r.text.slice(0, 80)}`).toBeTruthy();
  }
  // Deny by default with no workspace (D-16): the map, equipment, job orders and workforce are refused...
  for (const path of ["/estate/map", "/assets", "/job-orders", "/workforce/summary"]) {
    expect((await as(staff, "GET", path)).status, `GET ${path}`).toBe(403);
  }
  // ...the feeds and notices are empty...
  for (const path of ["/photos/updates", "/callouts/open", "/activity", "/notifications"]) {
    const r = await as(staff, "GET", path);
    expect([r.status, r.json()], `GET ${path}`).toEqual([200, []]);
  }
  const agenda = (await as(staff, "GET", "/agenda")).json();
  expect([agenda.items.length, agenda.reservations.length], "no schedule and no machinery bookings").toEqual([0, 0]);
  // ...the directory holds only themselves, and the estate settings stay readable (D-12).
  const listed: { id: string; worker_id: string | null }[] = (await as(staff, "GET", "/users")).json();
  expect(listed.map((u) => u.id), "only their own record").toEqual([staff.id]);
  expect(listed.filter((u) => u.worker_id).length, "worker links hidden").toBe(0);
  expect((await (await office.get("/api/users")).json()).filter((u: { worker_id: string | null }) => u.worker_id).length, "but shown to the office").toBe(2);
  expect((await as(staff, "GET", "/settings")).status).toBe(200);
  // Uploaded map pictures need a workspace too (a new render, then the previous one back).
  const before = (await (await office.get("/api/estate/map")).json()).base_map.id;
  const render = await office.post("/api/estate/base-maps", {
    data: { version_name: "Test render", image_data_url: `data:image/png;base64,${pngBuffer(64, 48).toString("base64")}` },
  });
  expect(render.ok(), await render.text()).toBeTruthy();
  const { orthographic_image_url: file, tiles } = await render.json();
  expect(file).toMatch(/^\/uploads\/maps\//);
  const raw = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${staff.token}` } });
  // The active base map's picture, its overview and a zoom tile: refused to them, open to the office.
  for (const url of [file, `${tiles.base_url}/preview.jpg`, `${tiles.base_url}/0/0_0.jpg`]) {
    expect((await raw.get(url)).status(), url).toBe(403);
    expect((await office.get(url)).status(), url).toBe(200);
  }
  await raw.dispose();
  expect((await office.post(`/api/estate/base-maps/${before}/activate`)).ok()).toBeTruthy();
  const grant = await office.put("/api/access", { data: { changes: [{ user_id: staff.id, access: { granted: ["ManageCrew"], revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  const seen = await as(staff, "GET", "/workers");
  expect(seen.status).toBe(200);
  expect(seen.json().length, "only the workers in Ana's zones").toBeLessThan(workers.length);
  const form = { name: "Nobody Added", a_number: "99039", phone: "", trade: "Mason", department: "Job-site Construction",
    area: "", project_group: "", group_role: "Member", status: "Present", archived: false };
  expect((await as(staff, "POST", "/workers", form)).status, "a grant to read isn't a grant to add").toBe(403);
});

test("worker accounts stay out of the directory, except for the people who manage accounts", async () => {
  const worker = (list: { role: string }[]) => list.filter((u) => u.role === "Maytungkulin").length;
  expect(worker(await (await office.get("/api/users")).json()), "the office sees all three").toBe(3);
  for (const role of ["VipClient", "SiteMonitor"] as const) {
    const listed = (await as(await userFor(undefined as unknown as APIRequestContext, role), "GET", "/users")).json();
    expect(listed.length, role).toBeGreaterThan(1);
    expect(worker(listed), role).toBe(0);
  }
});

test("a Maytungkulin can't be granted anything and reaches only the portal", async () => {
  const grant = await office.put("/api/access", {
    data: { changes: [{ user_id: mA.id, access: { granted: ["ManageWorkforce", "ManagePeople", "ManageAccess", "ManageSettings"], revoked: [] } }] },
  });
  expect(grant.status(), await grant.text()).toBeLessThan(500);
  expect((await as(mA, "GET", "/auth/me")).json().permissions, "permissions are cleared for this role").toEqual([]);
  for (const path of ["/users", "/workers", `/workers/${wb.id}/profile`, "/work-items", "/settings", "/estate/map", "/access", "/job-orders", "/profile-requests", "/decisions", "/assets"]) {
    expect((await as(mA, "GET", path)).status, `GET ${path}`).toBe(403);
  }
  expect((await as(mA, "POST", "/job-orders/requests", { ids: [wb.id], date: "2026-12-07", mode: "all", sig: "", fingerprint: "" })).status).toBe(403);
  const mine = await as(mA, "GET", "/portal");
  expect(mine.status).toBe(200);
  expect(mine.json().worker.id).toBe(wa.id);
  expect(mine.text, "no other worker's id in the portal").not.toContain(wb.id);
  expect((await office.get("/api/portal")).status(), "the portal is only for Maytungkulin accounts").toBe(404);
  // Site photos and maps: refused before the file is even looked up.
  const raw = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${mA.token}` } });
  expect((await raw.get("/uploads/any-photo.jpg")).status()).toBe(403);
  await raw.dispose();
});

test("an unlinked account sees an empty portal and can't ask for anything", async () => {
  const p: Portal = (await as(mU, "GET", "/portal")).json();
  expect(p.worker).toBeNull();
  expect(p.job_order_requests).toEqual([]);
  expect((await as(mU, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: "", new: "1" }], reason: "" })).status).toBe(400);
  expect((await as(mU, "POST", "/portal/job-orders/requests", { date: "2026-12-07" })).status).toBe(400);
  const taken = await office.post("/api/users", {
    data: { name: "Test second link", role: "Maytungkulin", phone: "", username: "portal.second", assigned_area_ids: [], is_active: true, initial_password: FIRST, worker_id: wa.id },
  });
  expect(taken.status(), "one account per worker").toBe(400);
});

test("a request can't name another worker, a kept detail or an out-of-date value", async () => {
  const cur = phoneOf((await as(mA, "GET", "/portal")).json());
  const bad = [400, 422];
  expect(bad).toContain((await as(mA, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: cur, new: NEW_PHONE }], reason: "", worker_id: wb.id })).status);
  expect(bad).toContain((await as(mA, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: cur, new: NEW_PHONE, worker_id: wb.id }], reason: "" })).status);
  expect(bad).toContain((await as(mA, "POST", "/portal/job-orders/requests", { date: "2026-12-07", ids: [wb.id] })).status);
  for (const field of ["name", "aNumber", "hourlyRate", "projectGroup", "status"]) {
    expect((await as(mA, "POST", "/portal/profile-requests", { changes: [{ field, old: "", new: "x" }], reason: "" })).status, field).toBe(400);
  }
  expect((await as(mA, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: `${cur}-stale`, new: NEW_PHONE }], reason: "" })).status, "stale").toBe(409);
});

test("the office approves a profile change; only that worker hears, and the log holds no values", async () => {
  const before: Portal = (await as(mA, "GET", "/portal")).json();
  const cur = phoneOf(before);
  const addr = before.worker!.details.find(([k]) => k === "address")![1];
  const asked = await as(mA, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: cur, new: NEW_PHONE }], reason: "New SIM" });
  expect(asked.status, asked.text).toBe(200);
  const req = asked.json();
  expect(req.status).toBe("Pending");
  const second = await as(mA, "POST", "/portal/profile-requests", { changes: [{ field: "address", old: addr, new: `${addr} (moved)` }], reason: "" });
  expect(second.status, "one waiting request").toBe(409);
  expect(second.text).toContain("already have a change waiting");
  expect((await as(mA, "POST", `/profile-requests/${req.id}/approve`, { note: "" })).status, "no approving your own").toBe(403);
  const list = await (await office.get("/api/profile-requests")).json();
  expect(list.find((r: { id: string }) => r.id === req.id).changes[0].new).toBe(NEW_PHONE);
  const ok = await office.post(`/api/profile-requests/${req.id}/approve`, { data: { note: "Updated." } });
  expect(ok.ok(), await ok.text()).toBeTruthy();
  expect((await office.post(`/api/profile-requests/${req.id}/approve`, { data: { note: "" } })).status(), "decided once").toBe(409);

  const after: Portal = (await as(mA, "GET", "/portal")).json();
  expect(phoneOf(after)).toBe(NEW_PHONE);
  expect(after.profile_requests[0].status).toBe("Approved");
  expect(JSON.stringify(await (await office.get(`/api/workers/${wa.id}/profile`)).json())).toContain(NEW_PHONE);

  const title = "Your profile change was approved";
  const mine = (await as(mA, "GET", "/notifications")).json();
  const notice = mine.find((n: { title: string }) => n.title === title);
  expect(notice, "the worker hears").toBeTruthy();
  expect((await as(mB, "GET", "/notifications")).text, "another worker doesn't").not.toContain(title);
  expect(await (await office.get("/api/notifications")).text(), "nor the office").not.toContain(title);
  expect((await as(mB, "POST", `/notifications/${notice.id}/dismiss`, {})).status, "nobody else can dismiss it").toBeGreaterThanOrEqual(400);

  const { audit } = await (await office.get("/api/access")).json();
  expect(JSON.stringify(audit), "the access log names fields, not values").not.toContain(NEW_PHONE);
});

test("a change the office made meanwhile stops the approval", async () => {
  const cur = phoneOf((await as(mB, "GET", "/portal")).json());
  const asked = await as(mB, "POST", "/portal/profile-requests", { changes: [{ field: "phone", old: cur, new: "0918 000 0000" }], reason: "" });
  expect(asked.status, asked.text).toBe(200);
  const edited = await office.put(`/api/workers/${wb.id}/profile`, { data: { phone: "0919 111 1111" } });
  expect(edited.ok(), await edited.text()).toBeTruthy();
  expect((await office.post(`/api/profile-requests/${asked.json().id}/approve`, { data: { note: "" } })).status(), "stale").toBe(409);
  const no = await office.post(`/api/profile-requests/${asked.json().id}/reject`, { data: { note: "We updated it already." } });
  expect(no.ok(), await no.text()).toBeTruthy();
  expect(phoneOf((await as(mB, "GET", "/portal")).json()), "the office's value stays").toBe("0919 111 1111");
  expect((await as(mB, "GET", "/notifications")).text).toContain("Your profile change was not approved");
});

test("a job order request is built from the worker's own record and answered with a notice", async () => {
  const d = new Date(Date.now() + 86_400_000);
  const date = new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
  const asked = await as(mA, "POST", "/portal/job-orders/requests", { date });
  expect(asked.status, asked.text).toBe(200);
  const r = asked.json();
  expect(r.batch.ids).toEqual([wa.id]);
  expect(r.requested_by).toBe(mA.id);
  const ok = await office.post(`/api/job-orders/requests/${r.id}/approve`);
  expect(ok.ok(), await ok.text()).toBeTruthy();
  expect((await as(mA, "GET", "/notifications")).text).toContain("Your job order was approved");
  expect(((await as(mA, "GET", "/portal")).json() as Portal).job_order_requests[0].status).toBe("Approved");
});

test("a new link or deactivation signs the worker out at once", async () => {
  expect((await as(mB, "GET", "/portal")).status).toBe(200);
  const relinked = await saveUser(mB, { worker_id: wc.id });
  expect(relinked.ok(), await relinked.text()).toBeTruthy();
  expect((await as(mB, "GET", "/portal")).status, "old session ends with the link change").toBe(401);
  const again = await signIn("portal.b", OWN);
  expect((await as(again, "GET", "/portal")).json().worker.id, "the new link shows the new record").toBe(wc.id);

  const off = await saveUser(mU, { is_active: false });
  expect(off.ok(), await off.text()).toBeTruthy();
  expect((await as(mU, "GET", "/portal")).status).toBe(401);
});

test("the portal in the browser: own pages only, both designs, nothing refused, and sign-out clears it", async ({ browser }) => {
  for (const design of ["Classic", "GoldenGate"] as const) {
    const me = await signIn("portal.a", OWN);
    expect((await as(me, "PUT", "/auth/appearance", { design, color: "Light", window: "FullScreen" })).status).toBe(204);
    const ctx = await browser.newContext({ baseURL: BASE_URL });
    const page = await ctx.newPage();
    const problems: string[] = [];
    page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
    page.on("response", (r) => r.url().includes("/api/") && r.status() >= 400 && problems.push(`${r.status()} ${new URL(r.url()).pathname}`));
    const login = await page.request.post("/api/auth/login", { data: { username: "portal.a", password: OWN } });
    expect(login.ok()).toBeTruthy();
    await page.goto("/");
    await expect(page.getByTestId("portal")).toBeVisible({ timeout: 30_000 });
    expect(await page.evaluate(() => document.documentElement.dataset.design ?? "")).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    await expect(page.getByTestId("sidebar")).toHaveCount(0);
    await expect(page.getByTestId("portal-today")).toBeVisible();
    await page.getByTestId("tab-My Profile").click();
    await expect(page.getByTestId("portal-field-phone")).toHaveValue(NEW_PHONE);
    await page.getByTestId("tab-Notices").click();
    await expect(page.getByTestId("portal-notices")).toContainText("Your job order was approved");
    await page.getByTestId("tab-Appearance").click();
    await page.getByTestId("tab-My Job Orders").click();
    expect(problems, problems.join("\n")).toEqual([]);
    if (design === "GoldenGate") {
      await page.getByTestId("tab-My Profile").click();
      await page.getByTestId("portal-field-address").fill("12 Sample Street");
      await page.getByTestId("portal-profile-send").click();
      await expect(page.getByTestId("portal-waiting")).toBeVisible();
      await page.getByTestId("sign-out").click();
      await expect(page.getByTestId("portal")).toHaveCount(0);
      expect(await (await page.request.get("/api/auth/me")).json(), "signed out").toBeNull();
      const cached = await page.evaluate(async () => {
        const out: string[] = [];
        for (const name of await caches.keys()) for (const r of await (await caches.open(name)).keys()) out.push(new URL(r.url).pathname);
        return out.filter((p) => p.startsWith("/uploads/") || p.startsWith("/api/"));
      });
      expect(cached, "no private files left on the device").toEqual([]);
    }
    await ctx.close();
  }
});
