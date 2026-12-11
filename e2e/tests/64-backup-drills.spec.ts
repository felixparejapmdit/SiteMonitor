/**
 * Phase 18D: the backup drills on the guarded, disposable sample database (synthetic records only).
 * HOST-504-08: the Residential and Financial records and their two links travel in the encrypted package, leave with
 * Clear data and come back on restore. HOST-136-05: a queued change is sent only from the session of the person who saved
 * it. D-104: `/api/ready` stays 200 while the daily package is overdue and the backup status says so.
 * Helpers follow 62-financial-links.spec.ts and 63-backup-offline.spec.ts (copied: those files export none).
 */
import { type Browser, type Page, APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, User, expect, resetDatabase, signIn, signInPage, test, userFor, workItemByTitle } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
const PASS = "backup drill passphrase";
const RES = "/api/maintenance/residential";
const FIN = ["AccessFinancial", "ViewFinancial", "EditFinancial"];
const RESIDENTIAL = ["ViewMaintenance", "ViewResidential", "WorkResidential"];
const hexPass = (p: string) => ({ "x-backup-passphrase": Buffer.from(p, "utf8").toString("hex") });

let office: APIRequestContext;
let original: Record<string, unknown>;

async function call(u: User, method: "GET" | "POST" | "PUT" | "DELETE", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  original = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...original, workspaces_enabled: true } })).ok()).toBeTruthy();
});

test.afterAll(async () => {
  // The settings the drills changed go back as they were.
  if (original) await office.put("/api/settings", { data: original });
  await office?.dispose();
});

/** A Financial and Residential manager: no default role holds these rights, so Access grants them (spec 62). */
async function manager(username: string): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role: "OfficeAdmin", phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  const granted = await office.put("/api/access", { data: { changes: [{ user_id: first.id, access: { granted: [...FIN, ...RESIDENTIAL], revoked: [] } }] } });
  expect(granted.ok(), await granted.text()).toBeTruthy();
  return signIn(username, OWN);
}

test("Residential and Financial records and their links travel in the encrypted package, leave with Clear data and come back on restore", async ({ request }) => {
  const mgr = await manager("drill64.manager");
  const ana = await userFor(office, "SiteMonitor", "Ana");
  const personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  const zone = (await call(mgr, "GET", `${RES}/overview`)).json().zones.find((z: { id: string | null }) => z.id).id;

  // Set up: a Financial project with a purchase, a Construction work item linked to it, a replacement request linked to the purchase.
  const project = await call(mgr, "POST", "/api/financial/projects", { name: `Drill project ${Date.now()}`, client: "Client", scope: "", start_date: null });
  expect(project.status, project.text).toBe(200);
  const pid = project.json().id as string;
  const today = new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);
  const bought = await call(mgr, "POST", `/api/financial/projects/${pid}/purchases`, {
    item_name: "Cement", supplier: "Holcim", actual: "10,000", discount: "", stage: "quote", delivery_date: today, down: "", down_date: null, full: "", full_date: null,
    full_includes_charges: false, boq_items: [], charges: [], batches: [], duplicate_ok: true,
  });
  expect(bought.status, bought.text).toBe(200);
  const purchaseId = bought.json().id as string;

  const made = await office.post("/api/work-items", {
    data: { domain: "Construction", area_id: ana.assigned_area_ids[0], stream: "ReactiveRepair", title: `Drill work ${Date.now()}`, description: "Synthetic", status: "Planning", target_deadline: new Date(Date.now() + 30 * 86_400_000).toISOString(), personnel, phases: [] },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const work = (await made.json()) as { id: string; title: string };
  const wl = await call(mgr, "PUT", `/api/work-items/${work.id}/financial-link`, { project_id: pid });
  expect(wl.status, wl.text).toBe(204);

  const eq = await call(mgr, "POST", `${RES}/equipment`, { zone_id: zone, label: `Drill unit ${Date.now()}`, status: "Working", category: "Synthetic" });
  expect(eq.status, eq.text).toBe(200);
  const req = await call(mgr, "POST", `${RES}/replacements`, { device_id: eq.json().id, scope: "Whole", part_name: null, reason: "Synthetic wear" });
  expect(req.status, req.text).toBe(200);
  const requestId = req.json().id as string;
  const pl = await call(mgr, "PUT", `${RES}/replacements/${requestId}/purchase-link`, { purchase_id: purchaseId });
  expect(pl.status, pl.text).toBe(204);

  // Record what must survive.
  const snapshot = async (u: User) => ({
    projects: (await call(u, "GET", "/api/financial/projects")).json().total as number,
    replacements: (await call(u, "GET", `${RES}/replacements`)).json().total as number,
    projectLinks: (await call(u, "GET", `/api/financial/projects/${pid}/links`)).json().work.map((w: { id: string }) => w.id),
    purchaseLinks: (await call(u, "GET", `/api/financial/purchases/${purchaseId}/links`)).json().replacements.map((r: { id: string }) => r.id),
    financial: (await call(u, "GET", `/api/work-items/${work.id}`)).json().financial?.project_id ?? null,
  });
  const before = await snapshot(mgr);
  expect(before.projects).toBeGreaterThan(0);
  expect(before.replacements).toBeGreaterThan(0);
  expect(before.projectLinks).toEqual([work.id]);
  expect(before.purchaseLinks).toEqual([requestId]);
  expect(before.financial).toBe(pid);

  // Drill: export, Clear data, restore.
  const res = await request.post("/api/settings/backup", { headers: hexPass(PASS) });
  expect(res.ok(), await res.text()).toBeTruthy();
  const file = await res.text();
  for (const secret of ["Cement", "Holcim", "Synthetic wear"]) expect(file, "nothing readable in the package").not.toContain(secret);

  expect((await request.post("/api/settings/clear-data", { data: CONFIRM.clearData })).ok()).toBeTruthy();
  const cleared = await call(mgr, "GET", `/api/financial/projects/${pid}/links`);
  expect(cleared.status === 404 || cleared.json().work.length === 0, `${cleared.status} ${cleared.text}`).toBeTruthy();
  expect((await call(mgr, "GET", "/api/financial/projects")).json().total).toBe(0);

  const restored = await request.post("/api/settings/restore", { data: Buffer.from(file), headers: { "content-type": "application/octet-stream", ...hexPass(PASS), ...CONFIRM.restore } });
  expect(restored.ok(), await restored.text()).toBeTruthy();
  const back = await signIn(mgr.username, OWN);
  expect(await snapshot(back)).toEqual(before);
});

/** Whatever the page writes to the server for a work item; counts the tries. */
function watchWrites(page: Page) {
  const sent: string[] = [];
  page.on("request", (r) => {
    const path = new URL(r.url()).pathname;
    if (r.method() !== "GET" && /^\/api\/(work-items|phases)\//.test(path)) sent.push(`${r.method()} ${path}`);
  });
  return sent;
}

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

test("queued changes are sent only from the session of the person who saved them", async ({ browser, request }: { browser: Browser; request: APIRequestContext }) => {
  const pool = await workItemByTitle(request, "Swimming Pool Cleanup");
  const completions = async () => (await (await request.get(`/api/work-items/${pool.id}`)).json()).timeline.filter((t: { title: string }) => t.title.startsWith("Swimming Pool Cleanup — Completed")).length;
  const before = await completions();

  // Jun saves a change offline.
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  await signInPage(page, "SiteMonitor", "Jun");
  await page.goto(`/projects/${pool.id}`);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.getByTestId("mark-completed")).toBeVisible();
  await context.setOffline(true);
  await expect(page.getByTestId("offline-badge")).toContainText("You're offline");
  await page.getByTestId("mark-completed").click();
  await page.getByTestId("confirm-mark-completed").click();
  await expect(page.getByTestId("offline-badge")).toContainText("1 update saved on this device");
  expect(await queueLength(page)).toBe(1);

  // End Jun's session from elsewhere (not Sign out, which clears the queue): the admin deactivates and reactivates the account.
  const people = await (await request.get("/api/users")).json();
  const jun = people.find((u: { name: string; role: string }) => u.role === "SiteMonitor" && u.name.startsWith("Jun"));
  const form = (is_active: boolean) => ({ name: jun.name, role: jun.role, phone: jun.phone ?? "", username: jun.username, assigned_area_ids: jun.assigned_area_ids, is_active, worker_id: jun.worker_id ?? null });
  const off = await request.put(`/api/users/${jun.id}`, { data: form(false) });
  expect(off.ok(), await off.text()).toBeTruthy();
  const on = await request.put(`/api/users/${jun.id}`, { data: form(true) });
  expect(on.ok(), await on.text()).toBeTruthy();

  // The same browser context comes back online and lands on sign-in; the queue is untouched.
  await context.setOffline(false);
  // Back online, the app meets the 401 itself and reloads to sign-in, which can abort this reload: either way it lands there.
  await page.reload().catch((e: Error) => { if (!e.message.includes("ERR_ABORTED")) throw e; });
  await expect(page.getByTestId("login-form")).toBeVisible({ timeout: 30_000 });
  expect(await queueLength(page), "the queue survives the end of the session").toBe(1);

  // Ana signs in with the network on: nothing of Jun's is sent.
  const sent = watchWrites(page);
  await signInPage(page, "SiteMonitor", "Ana");
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await page.waitForTimeout(6000);
  expect(sent, "nothing is sent from Ana's session").toEqual([]);
  expect(await queueLength(page)).toBe(1);
  expect(await completions()).toBe(before);
  // Ana's Sign out asks first, because it would delete Jun's change too; she stays and it is kept.
  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await expect(page.getByTestId("signout-ask")).toContainText("1 change saved on this device haven't been sent.");
  await page.getByTestId("signout-stay").click();
  expect(await queueLength(page)).toBe(1);

  // Jun signs in again: the entry is sent.
  await signInPage(page, "SiteMonitor", "Jun");
  await page.goto("/");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect.poll(() => queueLength(page), { timeout: 30_000 }).toBe(0);
  await expect.poll(completions, { timeout: 15_000 }).toBeGreaterThan(before);
  await context.close();
});

test("`/api/ready` stays 200 while the daily package is overdue; the backup status says so", async ({ request }) => {
  const s = await (await request.get("/api/settings")).json();
  try {
    const set = await request.put("/api/settings", { data: { ...s, daily_backup: true } });
    expect(set.ok(), await set.text()).toBeTruthy();
    expect((await request.get("/api/ready")).status()).toBe(200);

    const res = await request.get("/api/settings/backup-status");
    expect(res.status()).toBe(200);
    const text = await res.text();
    const status = JSON.parse(text);
    expect(status).toMatchObject({ daily_on: true, scheduler_alive: true });
    expect(status.latest.find((f: { label: string }) => f.label === "daily"), "the sample data has no daily package").toBeUndefined();
    for (const bit of [":\\", "/data/", "backups"]) expect(text, `no path text (${bit})`).not.toContain(bit);

    const jun = await userFor(request, "SiteMonitor", "Jun");
    const refused = await request.get("/api/settings/backup-status", { headers: { authorization: `Bearer ${jun.token}` } });
    expect(refused.status()).toBe(403);
  } finally {
    await request.put("/api/settings", { data: s });
  }
});
