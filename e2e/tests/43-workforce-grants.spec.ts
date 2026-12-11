/**
 * Integration plan, Phases 05 and 06 (work package WP3A): each workforce grant on
 * its own opens its pages; the family roster gives names only to people who
 * neither print nor manage the workforce; zone-scoped Office Staff stay in their
 * zones; the server checks a job order batch before it prints; and a worker's
 * portal hears about changes to their record at once. Accounts are made through
 * the admin API on the sample estate; nothing here uses real people's data.
 */
import { APIRequestContext, Browser, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, User, expect, pngBuffer, resetDatabase, setClinic, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "grants own passphrase 2026";
const CHANGED = "The job orders changed since this batch was made. Reload and print again.";
/** Requests whose refusal would mean a grant doesn't reach its own page. */
const WORKFORCE_API = /^\/api\/(workers|workforce|job-orders|profile-requests)(\/|$)/;

/** Each grant on its own, and the pages and tabs it opens. */
const PAGES: Record<string, [string, string[]][]> = {
  ManageClinic: [["/clinic", ["Health episodes", "Clearance", "Clinic visits", "Vaccines", "Medications", "Contact tracing", "Audit trail"]]],
  ViewWorkforceReports: [["/workforce/dashboard", []], ["/workforce", ["Departments"]], ["/operations", ["Org Chart", "History Log", "Dependability"]]],
  ManageVisitations: [["/workforce", ["Visitations"]]],
  ManageDuty: [["/operations", ["Overnight Duty", "Duty History"]]],
  ManageOvertime: [["/operations", ["OT Calculator", "OT Entries"]]],
  PrintWorkforce: [["/workforce", ["ID Cards", "Attendance Gen", "Update Forms"]], ["/operations", ["Print"]]],
};
const GRANTS = Object.keys(PAGES);
/** Tabs showing a Service 5 page in a frame, which marks itself ready once its data is in. */
const FRAMES: Record<string, string> = { Departments: "departments", "Overnight Duty": "duty", "OT Calculator": "ot-calc", "OT Entries": "ot-entries" };

type Worker = {
  id: string; name: string; a_number: string; archived: boolean; has_photo: boolean; visit_group: string;
  trade: string; project_group: string; status: "Present" | "Absent" | "OnPass"; remarks: string; area: string; project: string; task: string;
  tomorrow_status: string; tomorrow_reason: string; tomorrow_area: string; tomorrow_project: string; tomorrow: string;
};
type Batch = { ids: string[]; date: string; mode: string; sig: string; fingerprint: string };

let office: APIRequestContext;
let zones: string[] = [];
let everyone: Worker[] = [];
const who: Record<string, User> = {};

const day = (offset: number) => {
  const d = new Date(Date.now() + offset * 86_400_000);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};

/** An account (Office Staff in Ana's zones unless `extra` says otherwise) with these grants, signed in with its own password. */
async function account(username: string, granted: string[], extra: Record<string, unknown> = {}): Promise<User> {
  const made = await office.post("/api/users", {
    data: { name: `Test ${username}`, role: "OfficeStaff", phone: "", username, assigned_area_ids: zones, is_active: true, initial_password: FIRST, ...extra },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const c = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${first.token}` } });
  const changed = await c.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  await c.dispose();
  if (granted.length) {
    const grant = await office.put("/api/access", { data: { changes: [{ user_id: first.id, access: { granted, revoked: [] } }] } });
    expect(grant.ok(), await grant.text()).toBeTruthy();
  }
  return signIn(username, OWN);
}

/** Calls the API as `u`; returns the raw response. */
async function as(u: User, method: "GET" | "POST" | "PUT", path: string, data?: unknown, headers: Record<string, string> = {}) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}`, ...headers } });
  const r = await ctx.fetch(`/api${path}`, { method, data });
  const out = { status: r.status(), text: await r.text(), type: r.headers()["content-type"] ?? "" };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

/** A browser signed in as `u` (the session cookie). */
async function browse(browser: Browser, u: User) {
  const ctx = await browser.newContext({ baseURL: BASE_URL });
  const page = await ctx.newPage();
  const login = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(login.ok(), await login.text()).toBeTruthy();
  return page;
}

/** Opens each page and tab as `u`: the refused workforce requests and script errors, and any other refusals. */
async function visit(browser: Browser, u: User, pages: [string, string[]][]) {
  const problems: string[] = [];
  const elsewhere: string[] = [];
  const open = new Set<unknown>();
  const page = await browse(browser, u);
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("request", (r) => void (r.url().includes("/api/") && open.add(r)));
  page.on("requestfinished", (r) => void open.delete(r));
  page.on("requestfailed", (r) => void open.delete(r));
  page.on("response", (r) => {
    const path = new URL(r.url()).pathname;
    if (r.status() >= 400 && path.startsWith("/api/")) (WORKFORCE_API.test(path) ? problems : elsewhere).push(`${r.status()} ${r.request().method()} ${path}`);
  });
  for (const [path, tabs] of pages) {
    await page.goto(path);
    await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
    await expect(page.locator("main")).toBeVisible();
    for (const t of tabs) {
      await page.getByTestId(`tab-${t}`).click();
      await expect(page.getByTestId(`tab-${t}`)).toHaveAttribute("aria-selected", "true");
      if (FRAMES[t]) await expect(page.frameLocator(`[data-testid=s5-page-${FRAMES[t]}]`).locator('body[data-ready="1"]'), `${t} loaded`).toBeAttached({ timeout: 30_000 });
      await page.waitForTimeout(500);
      await expect.poll(() => open.size, { timeout: 20_000 }).toBe(0);
    }
  }
  await page.context().close();
  return { problems, elsewhere };
}

/** shared::job_orders::fingerprint: FNV-1a (64-bit), 0x1f after each part. */
function fingerprint(parts: string[]): string {
  const [prime, mask] = [BigInt("0x100000001b3"), BigInt("0xffffffffffffffff")];
  let h = BigInt("0xcbf29ce484222325");
  for (const p of parts) for (const b of [...Buffer.from(p, "utf8"), 0x1f]) h = ((h ^ BigInt(b)) * prime) & mask;
  return h.toString(16).padStart(16, "0");
}
const LABEL = { Present: "Present", Absent: "Absent", OnPass: "On pass" } as const;
/** shared::job_orders::batch_fingerprint, as the print view's `batch_for` takes it: the chosen people, or everyone not archived. */
function batchFingerprint(workers: Worker[], ids: string[]): string {
  const scope = workers.filter((w) => (ids.length ? ids.includes(w.id) : !w.archived)).sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  return fingerprint(scope.flatMap((w) => [w.id, w.name, w.trade, w.project_group, LABEL[w.status], w.remarks, w.area, w.project, w.task,
    w.tomorrow_status, w.tomorrow_reason, w.tomorrow_area, w.tomorrow_project, w.tomorrow]));
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  // The sample estate with its sample workforce (as spec 37 does), and the clinic on.
  const sample = await office.post("/api/settings/sample-data", { data: CONFIRM.sampleData });
  expect(sample.ok(), await sample.text()).toBeTruthy();
  await setClinic(true);
  everyone = (await (await office.get("/api/workers")).json()).filter((w: Worker) => !w.archived);
  zones = (await (await office.get("/api/users")).json()).find((u: { username: string }) => u.username === "ana").assigned_area_ids;
  expect(everyone.length > 3 && zones.length > 0, "sample workers, and zones Ana looks after").toBeTruthy();
  for (const g of GRANTS) who[g] = await account(`g43.${g.toLowerCase()}`, [g]);
  who.zonePrinter = await account("g43.zone.printer", ["PrintWorkforce", "BackupWorkforce"]);
});

test.afterAll(async () => {
  await setClinic(false);
  await office?.dispose();
});

test("each workforce grant on its own opens its pages without a refused request", async ({ browser }) => {
  const other: string[] = [];
  for (const g of GRANTS) {
    const { problems, elsewhere } = await visit(browser, who[g], PAGES[g]);
    expect(problems, `${g}: ${problems.join(", ")}`).toEqual([]);
    if (elsewhere.length) other.push(`${g}: ${[...new Set(elsewhere)].join(", ")}`);
  }
  // For the report: refusals outside the workforce these accounts meet (no workspace granted).
  console.log(`Single-grant accounts, other refused requests: ${other.join(" | ") || "none"}`);
});

test("the clinic alone: names on the clinic page and the shared lists, but no attendance or moves", async ({ browser }) => {
  const clinic = who.ManageClinic;
  const mine: Worker[] = (await as(clinic, "GET", "/workers")).json();
  const w = mine.find((x) => !x.archived && x.a_number)!;
  expect(w, "Ana's zones hold sample workers").toBeTruthy();
  const he = await office.put("/api/workforce/records/health_events/he-spec43", { data: { workerId: w.a_number, dayZero: day(0), diagnosis: "Spec 43 check", status: "active" } });
  expect(he.ok(), await he.text()).toBeTruthy();
  expect((await as(clinic, "GET", "/workforce/records/signatories")).status, "the shared lists").toBe(200);
  const roster = (await as(clinic, "GET", "/workforce/family-roster")).json();
  expect(roster.map((p: { id: string }) => p.id), "names for the clearance list").toContain(w.id);
  expect((await as(clinic, "PUT", `/workers/${w.id}/status`, { status: "Absent", reason: "" })).status, "no attendance marking").toBe(403);
  expect((await as(clinic, "PUT", `/workers/${w.id}/reassign`, { project_group: "Spec 43", area: "", department: "", reason: "" })).status, "no moves").toBe(403);

  const page = await browse(browser, clinic);
  await page.goto("/clinic");
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.locator("main")).toContainText("Spec 43 check");
  await expect(page.locator("main"), "the episode shows the person's name").toContainText(w.name);
  await page.context().close();
});

test("visitations alone change a person's visitation group and role, and nothing else", async () => {
  const v = who.ManageVisitations;
  const mine: Worker[] = (await as(v, "GET", "/workers")).json();
  const w = mine.find((x) => !x.archived)!;
  const outside = everyone.find((x) => !mine.some((m) => m.id === x.id))!;
  expect(w && outside, "people inside and outside its zones").toBeTruthy();
  const added = await as(v, "PUT", `/workers/${w.id}/profile`, { visitationGroup: "Spec 43 Group", visitationRole: "Member" });
  expect(added.status, added.text).toBe(200);
  expect(added.json().visit_group).toBe("Spec 43 Group");
  const phone = await as(v, "PUT", `/workers/${w.id}/profile`, { phone: "0917 043 0043" });
  expect(phone.status, `a phone number needs Manage workforce: ${phone.text}`).toBe(403);
  expect((await as(v, "PUT", `/workers/${w.id}/profile`, { visitationGroup: "Spec 43 Group", phone: "0917 043 0043" })).status, "not even alongside the group").toBe(403);
  expect((await as(v, "PUT", `/workers/${outside.id}/profile`, { visitationGroup: "Spec 43 Group", visitationRole: "Member" })).status, "outside its zones").toBe(403);
  expect((await as(who.ManageDuty, "PUT", `/workers/${w.id}/profile`, { visitationGroup: "Spec 43 Group" })).status, "another grant can't").toBe(403);
  const kept = await (await office.get(`/api/workers/${w.id}/profile`)).json();
  expect(kept.visitationGroup).toBe("Spec 43 Group");
  expect(kept.phone ?? "").not.toBe("0917 043 0043");
});

test("Office Staff in some zones print and read only those zones; whole-estate files stay with the office", async () => {
  const z = who.zonePrinter;
  const mine: Worker[] = ((await as(z, "GET", "/workers")).json() as Worker[]).filter((w) => !w.archived);
  const outside = everyone.find((w) => !mine.some((m) => m.id === w.id))!;
  expect(mine.length && outside, "people inside and outside its zones").toBeTruthy();
  const all = await (await office.get("/api/workforce/family-roster")).json();
  const ids = (list: { id: string }[]) => list.map((p) => p.id).sort();
  expect(ids((await as(z, "GET", "/workforce/family-roster")).json()), "the roster: its zones' people").toEqual(ids(mine));
  expect(mine.length).toBeLessThan(all.length);
  const summary = (await as(z, "GET", "/workforce/summary")).json();
  expect(summary.trades.reduce((n: number, t: [string, number]) => n + t[1], 0), "the dashboard counts its zones").toBe(mine.length);

  // A photo inside its zones is served and linked from the roster; one outside isn't, picture or not.
  const inside = mine[0];
  const saved = await office.put(`/api/workers/${inside.id}/profile`, { data: { photoUrl: `data:image/png;base64,${pngBuffer(8, 6).toString("base64")}` } });
  expect(saved.ok(), await saved.text()).toBeTruthy();
  expect((await (await office.get("/api/workers")).json()).find((w: Worker) => w.id === inside.id).has_photo).toBe(true);
  const photo = await as(z, "GET", `/workers/${inside.id}/photo`);
  expect(photo.status).toBe(200);
  expect(photo.type).toContain("image/png");
  expect((await as(z, "GET", "/workforce/family-roster")).json().find((p: { id: string }) => p.id === inside.id).photoUrl).toBe(`/api/workers/${inside.id}/photo`);
  expect((await as(z, "GET", `/workers/${outside.id}/photo`)).status, "a photo outside its zones").toBe(403);

  // Backups and snapshots hold every worker.
  const pass = { "x-backup-passphrase": Buffer.from("spec 43 passphrase").toString("hex") };
  expect((await as(z, "GET", "/workforce/export", undefined, pass)).status, "export").toBe(403);
  expect((await as(z, "GET", "/workforce/snapshots")).status, "snapshots").toBe(403);
  expect((await as(z, "POST", "/workforce/snapshots", {})).status, "a new snapshot").toBe(403);
  expect((await office.get("/api/workforce/export", { headers: pass })).status(), "the office still can").toBe(200);

  // Names and numbers only for those who neither print nor manage; a Site Monitor's are its zones'.
  const names = (await as(who.ViewWorkforceReports, "GET", "/workforce/family-roster")).json();
  expect(names.length).toBeGreaterThan(0);
  for (const p of names) expect(Object.keys(p).sort()).toEqual(["aNumber", "group", "id", "name", "trade"]);
  const ana = await userFor(undefined as unknown as APIRequestContext, "SiteMonitor", "Ana");
  const anaRoster = (await as(ana, "GET", "/workforce/family-roster")).json();
  expect(ids(anaRoster)).toEqual(ids(((await as(ana, "GET", "/workers")).json() as Worker[]).filter((w) => !w.archived)));
  expect(Object.keys(anaRoster[0]).sort()).toEqual(["aNumber", "group", "id", "name", "trade"]);
});

test("the server prints a job order batch only as made, and without approving only once approved", async () => {
  expect(fingerprint(["Ana", "Hall", "Lay blocks"]), "the same hash as shared::job_orders").toBe("26a5199e537dcb93");
  const date = day(1);
  const workers = async (u?: User): Promise<Worker[]> => (u ? (await as(u, "GET", "/workers")).json() : (await office.get("/api/workers")).json());
  const batch = (ws: Worker[], ids: string[] = []): Batch => ({ ids, date, mode: "all", sig: "", fingerprint: batchFingerprint(ws, ids) });
  const print = (b: Batch) => office.post("/api/job-orders/print", { data: b });

  // An approver prints what the job orders say now; a changed task makes it another batch.
  const before = batch(await workers());
  const ok = await print(before);
  expect(ok.status(), await ok.text()).toBe(200);
  expect(await ok.json()).toEqual({ ok: true });
  const moved = await office.put(`/api/workers/${everyone[0].id}/assignment`, { data: { specific_task: "Spec 43: a changed task" } });
  expect(moved.ok(), await moved.text()).toBeTruthy();
  const stale = await print(before);
  expect(stale.status()).toBe(409);
  expect(await stale.text()).toContain(CHANGED);
  expect((await print(batch(await workers()))).status(), "the batch as it is now").toBe(200);
  expect((await print(batch(await workers(), [everyone[0].id]))).status(), "chosen people").toBe(200);
  expect((await print({ ...batch(await workers()), mode: "everything" })).status()).toBe(400);
  expect((await as(who.ManageClinic, "POST", "/job-orders/print", batch(await workers()))).status, "no print permission").toBe(403);

  // Without "Approve job orders": refused until this exact batch is approved.
  const z = who.zonePrinter;
  const theirs = batch(await workers(z));
  expect((await as(z, "POST", "/job-orders/print", theirs)).status, "not asked").toBe(403);
  const asked = await as(z, "POST", "/job-orders/requests", theirs);
  expect(asked.status, asked.text).toBe(200);
  expect((await as(z, "POST", "/job-orders/print", theirs)).status, "still waiting").toBe(403);
  const approved = await office.post(`/api/job-orders/requests/${asked.json().id}/approve`);
  expect(approved.ok(), await approved.text()).toBeTruthy();
  const printed = await as(z, "POST", "/job-orders/print", theirs);
  expect(printed.status, printed.text).toBe(200);
  expect((await as(z, "POST", "/job-orders/print", { ...theirs, date: day(2) })).status, "another day is another batch").toBe(403);
});

test("a worker's portal hears at once when their own record changes, or everyone's", async ({ browser }) => {
  const [mine, other] = [everyone[1], everyone[2]];
  const m = await account("g43.portal", [], { role: "Maytungkulin", assigned_area_ids: [], worker_id: mine.id });
  const frames: string[] = [];
  const page = await browse(browser, m);
  page.on("websocket", (ws) => ws.on("framereceived", (f) => void frames.push(String(f.payload))));
  await page.goto("/");
  await expect(page.getByTestId("portal")).toBeVisible({ timeout: 30_000 });
  await expect.poll(() => frames.some((f) => f.includes('"Hello"')), { timeout: 20_000 }).toBe(true);
  const heard = () => frames.filter((f) => f.includes('"DataChanged"') && f.includes('"Workforce"')).length;

  const theirs = await office.put(`/api/workers/${other.id}/status`, { data: { status: other.status === "Absent" ? "Present" : "Absent", reason: "" } });
  expect(theirs.ok(), await theirs.text()).toBeTruthy();
  await page.waitForTimeout(1_500);
  expect(heard(), "someone else's record").toBe(0);
  const own = await office.put(`/api/workers/${mine.id}/assignment`, { data: { specific_task: "Spec 43: portal check" } });
  expect(own.ok(), await own.text()).toBeTruthy();
  await expect.poll(heard, { timeout: 10_000 }).toBeGreaterThanOrEqual(1);
  const n = heard();
  const started = await office.post("/api/workforce/start-day", { data: {} });
  expect(started.ok(), await started.text()).toBeTruthy();
  await expect.poll(heard, { timeout: 10_000, message: "Start New Day changes everyone's" }).toBeGreaterThan(n);
  await page.context().close();
});

test("GET /api/workers timings (logged for the report)", async () => {
  const first = Date.now();
  expect((await office.get("/api/workers")).ok()).toBeTruthy();
  const once = Date.now() - first;
  const times: number[] = [];
  for (let i = 0; i < 20; i++) {
    const t = Date.now();
    const r = await office.get("/api/workers");
    expect(r.ok()).toBeTruthy();
    await r.body();
    times.push(Date.now() - t);
  }
  times.sort((a, b) => a - b);
  const p = (q: number) => times[Math.min(times.length - 1, Math.ceil(q * times.length) - 1)];
  console.log(`GET /api/workers (${everyone.length} people): first ${once} ms, then p50 ${p(0.5)} ms, p95 ${p(0.95)} ms over 20 calls`);
});
