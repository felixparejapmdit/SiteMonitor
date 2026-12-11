/**
 * Phase 17B: approved links between a Construction project and a Financial project, and between a Residential
 * replacement request and a Financial purchase, on the guarded, disposable sample database with synthetic records only.
 * The server decides every link and refusal (17A); the pages show them. A link is shown only to people who hold Financial
 * View and only for work they can open, and it never appears on the Construction handover report.
 *
 * Rights: no default role holds both rights sets (`EditFinancial` is never a default, and Office Admin holds
 * `ManageProjects` only), so every person who links is given AccessFinancial, ViewFinancial and EditFinancial, plus
 * WorkResidential for requests, through Access. Access grants REPLACE a person's grants, so each call lists them all.
 * Helpers follow 59-financial-ledger.spec.ts (copied: that file exports none).
 */
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
const RES = "/api/maintenance/residential";
type Design = "Classic" | "GoldenGate";
type Project = { id: string; name: string; version: number; source_id: string | null; status: string | null };
const DOT = "·";
const FIN = ["AccessFinancial", "ViewFinancial", "EditFinancial"];
const RESIDENTIAL = ["ViewMaintenance", "ViewResidential", "WorkResidential"];

let office: APIRequestContext;
let admin: User;
let manager: User, approver: User, plain: User, blind: User, scoped: User, rworker: User, rplain: User;
let area: string, personnel: unknown, zone: string;

async function call(u: User, method: "GET" | "POST" | "PUT" | "DELETE", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

async function grant(u: User, granted: string[], revoked: string[] = []) {
  const r = await office.put("/api/access", { data: { changes: [{ user_id: u.id, access: { granted, revoked } }] } });
  expect(r.ok(), await r.text()).toBeTruthy();
}

async function account(username: string, role: string, assigned_area_ids: string[] = []): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids, is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

/** The design belongs to each person: set it for every account that opens a page. */
async function setLook(design: Design) {
  for (const u of [manager, approver, plain, blind, rworker, rplain]) {
    if (!u) continue;
    const r = await call(u, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(r.status, r.text).toBe(204);
  }
}

/** Failures the test provokes (refusals, 403s) are not problems. */
function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const path = new URL(r.url()).pathname;
    if (path.startsWith("/api/") && r.status() >= 400 && ![400, 403, 409].includes(r.status())) problems.push(`${r.status()} ${r.request().method()} ${path}`);
  });
  return problems;
}

async function ready(page: Page) {
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  const main = page.locator("main").first();
  await expect(main).toBeVisible();
  await expect(main.locator("svg.animate-spin, [aria-busy=true]")).toHaveCount(0);
  await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
}

async function openPage(page: Page, u: User, path: string) {
  const r = await page.request.post("/api/auth/login", { data: { username: u.username, password: OWN } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await page.goto(path);
  await ready(page);
}

async function newContext(browser: import("@playwright/test").Browser) {
  const context = await browser.newContext({ baseURL: BASE_URL, viewport: { width: 1440, height: 900 } });
  return { context, page: await context.newPage() };
}

const manilaToday = () => new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10);

async function makeProject(u: User, name: string) {
  const r = await call(u, "POST", "/api/financial/projects", { name, client: "Client", scope: "", start_date: null });
  expect(r.status, r.text).toBe(200);
  return r.json() as Project;
}

const purchase = (o: Record<string, unknown> = {}) => ({
  item_name: "Cement", supplier: "Holcim", actual: "10,000", discount: "", stage: "quote", delivery_date: manilaToday(), down: "", down_date: null, full: "", full_date: null,
  full_includes_charges: false, boq_items: [], charges: [], batches: [], duplicate_ok: true, ...o,
});

async function buy(u: User, project: string, o: Record<string, unknown> = {}) {
  const r = await call(u, "POST", `/api/financial/projects/${project}/purchases`, purchase(o));
  expect(r.status, r.text).toBe(200);
  return r.json() as { id: string; version: number; item_name: string };
}

/** A Construction project, made by the office (the link is the manager's step). */
/** A Construction work item. `withPhase` makes a capital project with one phase, so finishing it compiles the handover report. */
async function makeWork(title: string, withPhase = false) {
  const r = await office.post("/api/work-items", {
    data: { domain: "Construction", area_id: area, stream: withPhase ? "CapitalProject" : "ReactiveRepair", title, description: "Synthetic", status: "Planning", target_deadline: new Date(Date.now() + 30 * 86_400_000).toISOString(), personnel, phases: withPhase ? [{ id: null, phase_name: "Build", weight_percentage: 100 }] : [] },
  });
  expect(r.ok(), await r.text()).toBeTruthy();
  return (await r.json()) as { id: string; title: string };
}

const linkWork = async (work: string, project: string | null) => {
  const r = await call(manager, "PUT", `/api/work-items/${work}/financial-link`, { project_id: project });
  expect(r.status, r.text).toBe(204);
};
const financialOf = async (u: User, work: string) => (await call(u, "GET", `/api/work-items/${work}`)).json().financial ?? null;

/** A replacement request on fresh equipment in the first zone, made by the Residential worker. */
async function makeRequest(label: string) {
  const eq = await call(rworker, "POST", `${RES}/equipment`, { zone_id: zone, label, status: "Working", category: "Synthetic" });
  expect(eq.status, eq.text).toBe(200);
  const r = await call(rworker, "POST", `${RES}/replacements`, { device_id: eq.json().id, scope: "Whole", part_name: null, reason: "Synthetic wear" });
  expect(r.status, r.text).toBe(200);
  return r.json() as { id: string; version: number };
}

const linkPurchase = async (request: string, purchaseId: string | null) => {
  const r = await call(rworker, "PUT", `${RES}/replacements/${request}/purchase-link`, { purchase_id: purchaseId });
  expect(r.status, r.text).toBe(204);
};
const requestOf = async (u: User, id: string) => (await call(u, "GET", `${RES}/replacements/${id}`)).json().request;
const cardOf = (page: Page, id: string) => page.locator(`[data-testid="fin-pur-card"][data-id="${id}"]`);

async function closeProject(p: Project) {
  const now = (await call(approver, "GET", `/api/financial/projects/${p.id}`)).json();
  const r = await call(approver, "POST", `/api/financial/projects/${p.id}/closeout`, { version: now.version, status: "Completed", returned: "", return_date: null, reference: "REF-62", auditor: "A. Auditor", notes: "Synthetic" });
  expect(r.status, r.text).toBe(200);
}

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const ana = await userFor(office, "SiteMonitor", "Ana");
  area = ana.assigned_area_ids[0];
  personnel = (await (await office.get("/api/work-items")).json())[0].personnel;
  manager = await account("fin62.manager", "OfficeAdmin");
  approver = await account("fin62.approver", "OfficeAdmin");
  plain = await account("fin62.plain", "OfficeAdmin");
  blind = await account("fin62.blind", "OfficeAdmin");
  scoped = await account("fin62.scoped", "OfficeStaff");
  rworker = await account("fin62.rworker", "OfficeAdmin");
  rplain = await account("fin62.rplain", "OfficeAdmin");
  await grant(manager, [...FIN, ...RESIDENTIAL]);
  await grant(approver, [...FIN, "ApproveFinancial"]);
  await grant(blind, ["AccessFinancial", "ViewFinancial"], ["AccessConstruction"]);
  await grant(scoped, ["AccessFinancial", "ViewFinancial"]);
  await grant(rworker, [...FIN, ...RESIDENTIAL]);
  await grant(rplain, RESIDENTIAL);
  [manager, approver, plain, blind, scoped, rworker, rplain] = await Promise.all([manager, approver, plain, blind, scoped, rworker, rplain].map((u) => signIn(u.username, OWN)));
  zone = (await call(rworker, "GET", `${RES}/overview`)).json().zones.find((z: { id: string | null }) => z.id).id;
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

test("a Construction manager links a Financial project in the editor; the dashboard lists it under Linked work and its title opens the project; None unlinks it", async ({ browser }) => {
  await setLook("Classic");
  const work = await makeWork(`Link work ${Date.now()}`);
  const fin = await makeProject(manager, `Link fin ${Date.now()}`);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, manager, `/projects/${work.id}`);
  await page.getByTestId("edit-project").click();
  await expect(page.getByTestId("proj-fin-link")).toBeVisible();
  await expect(page.getByTestId("proj-fin-link").locator("option").first()).toHaveText("None");
  await page.getByTestId("proj-fin-link").selectOption({ label: fin.name });
  await page.getByTestId("save-project").click();
  await expect(page.getByTestId("save-project")).toHaveCount(0);
  expect((await financialOf(manager, work.id)).project_id).toBe(fin.id);
  await openPage(page, manager, `/financial/projects/${fin.id}`);
  await expect(page.getByTestId("fin-linked-work")).toContainText("Linked work");
  await expect(page.getByTestId("fin-linked-work")).toContainText(work.title);
  await page.getByTestId("fin-linked-work-item").getByRole("link", { name: work.title }).click();
  await expect(page).toHaveURL(new RegExp(`/projects/${work.id}$`));
  await ready(page);
  await page.getByTestId("edit-project").click();
  await expect(page.getByTestId("proj-fin-link")).toHaveValue(fin.id);
  await page.getByTestId("proj-fin-link").selectOption({ label: "None" });
  await page.getByTestId("save-project").click();
  await expect(page.getByTestId("save-project")).toHaveCount(0);
  expect(await financialOf(manager, work.id)).toBeNull();
  await openPage(page, manager, `/financial/projects/${fin.id}`);
  await expect(page.getByTestId("fin-dashboard")).toBeVisible();
  await expect(page.getByTestId("fin-linked-work")).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("without the Financial rights the editor has no link field; a reader without Financial View gets no link; a Construction-blind or zone-scoped viewer sees an empty list and no card", async ({ browser }) => {
  await setLook("Classic");
  const work = await makeWork(`Hidden link ${Date.now()}`);
  const fin = await makeProject(manager, `Hidden fin ${Date.now()}`);
  await linkWork(work.id, fin.id);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, plain, `/projects/${work.id}`);
  await page.getByTestId("edit-project").click();
  await expect(page.getByTestId("proj-title")).toBeVisible();
  await expect(page.getByTestId("proj-fin-link")).toHaveCount(0);
  expect(await financialOf(plain, work.id)).toBeNull();
  expect((await financialOf(manager, work.id)).name).toBe(fin.name);
  expect((await call(manager, "GET", `/api/financial/projects/${fin.id}/links`)).json().work.map((w: { id: string }) => w.id)).toEqual([work.id]);
  for (const u of [blind, scoped]) {
    const r = await call(u, "GET", `/api/financial/projects/${fin.id}/links`);
    expect(r.status, r.text).toBe(200);
    expect(r.json().work).toEqual([]);
  }
  await openPage(page, blind, `/financial/projects/${fin.id}`);
  await expect(page.getByTestId("fin-dashboard")).toBeVisible();
  await expect(page.getByTestId("fin-linked-work")).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("a completed Financial project is not offered, a direct link to it is refused in words, and an already linked project stays selected so saving doesn't unlink it", async ({ browser }) => {
  await setLook("Classic");
  const work = await makeWork(`Completed link ${Date.now()}`);
  const done = await makeProject(manager, `Done fin ${Date.now()}`);
  const kept = await makeProject(manager, `Kept fin ${Date.now()}`);
  await closeProject(done);
  const refused = await call(manager, "PUT", `/api/work-items/${work.id}/financial-link`, { project_id: done.id });
  expect(refused.status, refused.text).toBe(409);
  expect(refused.text).toContain("This Financial project is completed; reopen it to link work.");
  expect(await financialOf(manager, work.id)).toBeNull();
  await linkWork(work.id, kept.id);
  await closeProject(kept);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, manager, `/projects/${work.id}`);
  await page.getByTestId("edit-project").click();
  const select = page.getByTestId("proj-fin-link");
  await expect(select).toHaveValue(kept.id);
  await expect(select.locator("option", { hasText: done.name })).toHaveCount(0);
  await expect(select.locator("option", { hasText: kept.name })).toHaveCount(1);
  await page.getByTestId("save-project").click();
  await expect(page.getByTestId("save-project")).toHaveCount(0);
  expect((await financialOf(manager, work.id)).project_id).toBe(kept.id);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("a Residential worker links a replacement request to a purchase; the reference and the purchase form show it; without Financial View nothing shows; unlinking works; a cancelled request has no link button", async ({ browser }) => {
  await setLook("Classic");
  const fin = await makeProject(manager, `Res fin ${Date.now()}`);
  const item = `Split AC ${Date.now()}`;
  const bought = await buy(manager, fin.id, { item_name: item });
  const label = `Linked unit ${Date.now()}`;
  const req = await makeRequest(label);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, rworker, `${RES.replace("/api", "")}/replacements/${req.id}`);
  await page.getByTestId("res-rep-link").click();
  await page.getByTestId("res-rep-link-project").selectOption({ label: fin.name });
  await expect(page.getByTestId("res-rep-link-purchase").locator("option")).toHaveCount(2);
  await page.getByTestId("res-rep-link-purchase").selectOption({ label: `${item} ${DOT} Quote` });
  await expect(page.getByTestId("res-rep-unlink")).toHaveCount(0);
  await page.getByTestId("res-rep-link-save").click();
  await expect(page.getByTestId("res-rep-link-save")).toHaveCount(0);
  await expect(page.getByText(`Purchase reference ${item} ${DOT} ${fin.name}`)).toBeVisible();
  expect((await requestOf(rworker, req.id)).purchase_id).toBe(bought.id);
  // The purchase form lists the request.
  await openPage(page, manager, `/financial/projects/${fin.id}`);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Board").click();
  await cardOf(page, bought.id).getByTestId("fin-pur-open").click();
  await expect(page.getByTestId("fin-pur-replacements")).toContainText(label);
  // Someone without Financial View sees no reference and no id.
  const hidden = await requestOf(rplain, req.id);
  expect(hidden.purchase_id ?? null).toBeNull();
  expect(hidden.purchase_ref ?? null).toBeNull();
  await openPage(page, rplain, `${RES.replace("/api", "")}/replacements/${req.id}`);
  await expect(page.getByTestId("res-rep-title")).toBeVisible();
  await expect(page.getByText("Purchase reference")).toHaveCount(0);
  await expect(page.getByTestId("res-rep-link")).toHaveCount(0);
  // Unlink from the detail view.
  await openPage(page, rworker, `${RES.replace("/api", "")}/replacements/${req.id}`);
  await page.getByTestId("res-rep-link").click();
  await page.getByTestId("res-rep-unlink").click();
  await expect(page.getByTestId("res-rep-unlink")).toHaveCount(0);
  await expect(page.getByText("Purchase reference")).toHaveCount(0);
  expect((await requestOf(rworker, req.id)).purchase_id ?? null).toBeNull();
  // A cancelled request can't be linked.
  const cancelled = await makeRequest(`Cancelled unit ${Date.now()}`);
  const stop = await call(rworker, "POST", `${RES}/replacements/${cancelled.id}/cancel`, { reason: "Synthetic", version: cancelled.version });
  expect(stop.status, stop.text).toBe(200);
  await openPage(page, rworker, `${RES.replace("/api", "")}/replacements/${cancelled.id}`);
  await expect(page.getByTestId("res-rep-cancelled")).toBeVisible();
  await expect(page.getByTestId("res-rep-link")).toHaveCount(0);
  const refused = await call(rworker, "PUT", `${RES}/replacements/${cancelled.id}/purchase-link`, { purchase_id: bought.id });
  expect(refused.status, refused.text).toBe(409);
  expect(refused.text).toContain("A cancelled request can't be linked.");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("an approver can't delete a linked Financial project or bulk-delete a set holding a linked purchase; the words say why, nothing is deleted, and after unlinking the deletes work", async () => {
  const withWork = await makeProject(manager, `Delete fin ${Date.now()}`);
  const work = await makeWork(`Delete work ${Date.now()}`);
  await linkWork(work.id, withWork.id);
  const del = () => call(approver, "POST", `/api/financial/projects/${withWork.id}/delete`, { reason: "Synthetic", version: withWork.version });
  const refused = await del();
  expect(refused.status, refused.text).toBe(409);
  expect(refused.text).toContain("This project is linked to work in another workspace. Unlink it there first.");
  expect((await call(approver, "GET", `/api/financial/projects/${withWork.id}`)).status).toBe(200);
  await linkWork(work.id, null);
  const gone = await del();
  expect(gone.status, gone.text).toBeLessThan(300);

  const fin = await makeProject(manager, `Delete purchases ${Date.now()}`);
  const item = `Linked item ${Date.now()}`;
  const [a, b] = [await buy(manager, fin.id, { item_name: item }), await buy(manager, fin.id, { item_name: `Free item ${Date.now()}` })];
  const req = await makeRequest(`Delete unit ${Date.now()}`);
  await linkPurchase(req.id, a.id);
  const bulk = () => call(approver, "POST", `/api/financial/projects/${fin.id}/purchases/delete`, { items: [a, b].map((p) => ({ id: p.id, version: p.version })), reason: "Synthetic" });
  const blocked = await bulk();
  expect(blocked.status, blocked.text).toBe(409);
  expect(blocked.text).toContain(`${item} is linked to a replacement request. Unlink it there first.`);
  expect((await call(approver, "GET", `/api/financial/projects/${fin.id}/purchases`)).json().purchases).toHaveLength(2);
  await linkPurchase(req.id, null);
  const done = await bulk();
  expect(done.status, done.text).toBe(200);
  expect((await call(approver, "GET", `/api/financial/projects/${fin.id}/purchases`)).json().purchases).toHaveLength(0);
});

test("the Construction handover report and the project page never name the linked Financial project", async ({ browser }) => {
  await setLook("Classic");
  const fin = await makeProject(manager, `Secret ledger name ${Date.now()}`);
  const work = await makeWork(`Handover work ${Date.now()}`, true);
  await linkWork(work.id, fin.id);
  // Finishing the only phase compiles the handover report (progress::complete_phase), with the link already in place.
  const phase = (await (await office.get(`/api/work-items/${work.id}`)).json()).phases[0].id;
  const finished = await office.post(`/api/phases/${phase}/complete`, { data: {} });
  expect(finished.ok(), await finished.text()).toBeTruthy();
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  for (const path of [`/handover/${work.id}`, `/projects/${work.id}`]) {
    await openPage(page, manager, path);
    // The page really rendered (the report, or the project's title), so "no name" means something.
    await expect(page.getByTestId(path.startsWith("/handover") ? "handover-report" : "project-title")).toBeVisible();
    await expect(page.locator("body")).not.toContainText(fin.name);
  }
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("Golden Gate: the editor field, the link modal and the two Financial lists render with the design on", async ({ browser }) => {
  await setLook("GoldenGate");
  const fin = await makeProject(manager, `GG fin ${Date.now()}`);
  const bought = await buy(manager, fin.id, { item_name: `GG item ${Date.now()}` });
  const work = await makeWork(`GG work ${Date.now()}`);
  const label = `GG unit ${Date.now()}`;
  const req = await makeRequest(label);
  await linkWork(work.id, fin.id);
  await linkPurchase(req.id, bought.id);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  const golden = () => expect(page.locator("html")).toHaveAttribute("data-design", "golden-gate");
  await openPage(page, manager, `/projects/${work.id}`);
  await golden();
  await page.getByTestId("edit-project").click();
  await expect(page.getByTestId("proj-fin-link")).toBeVisible();
  await expect(page.getByTestId("proj-fin-link")).toHaveClass(/field/);
  await openPage(page, rworker, `/maintenance/residential/replacements/${req.id}`);
  await page.getByTestId("res-rep-link").click();
  await expect(page.getByTestId("res-rep-link-project")).toBeVisible();
  await expect(page.getByTestId("res-rep-link-save")).toBeVisible();
  await golden();
  await openPage(page, manager, `/financial/projects/${fin.id}`);
  await expect(page.getByTestId("fin-linked-work")).toContainText(work.title);
  await expect(page.getByTestId("fin-linked-work")).toHaveClass(/card/);
  await page.getByTestId("tab-Purchases").click();
  await page.getByTestId("fin-pur-view-Board").click();
  await cardOf(page, bought.id).getByTestId("fin-pur-open").click();
  await expect(page.getByTestId("fin-pur-replacements")).toContainText(label);
  await golden();
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
  await setLook("Classic");
});
