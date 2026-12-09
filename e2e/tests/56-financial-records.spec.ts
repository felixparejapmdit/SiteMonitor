/**
 * Phase 13B: the Financial pages (projects, totals, review queue, import), on the guarded, disposable sample
 * database with synthetic records only. Financial records start closed for every role; the owner and a
 * Maytungkulin can never record or approve. The server decides who may do what; the pages show its answer.
 * Every figure is compared as integer centavos (`data-cents`) beside its text.
 */
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, openAs, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(240_000);

const FIRST = "first-password-2026";
const OWN = "financial passphrase 2026";
const NOBODY = `${"0".repeat(8)}-0000-0000-0000-${"0".repeat(12)}`;
const FIXTURES = join(__dirname, "..", "..", "backend", "tests", "fixtures");
const V33 = readFileSync(join(FIXTURES, "bmp_v33_synthetic.json"));
const V31 = readFileSync(join(FIXTURES, "bmp_v31_synthetic.json"));
const sha256 = (b: Buffer) => createHash("sha256").update(b).digest("hex");
type Design = "Classic" | "GoldenGate";

let office: APIRequestContext;
let admin: User, vip: User, monitor: User;
let bare: User, viewer: User, editor: User, approver: User, worker: User;

async function call(u: User, method: "GET" | "POST" | "PUT", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(path, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

/** The V3.3 backup is the request body itself (a Buffer goes out as raw bytes). */
const send = (u: User, path: string, file: Buffer) => call(u, "POST", path, file);

async function grant(u: User, granted: string[]) {
  const r = await office.put("/api/access", { data: { changes: [{ user_id: u.id, access: { granted, revoked: [] } }] } });
  expect(r.ok(), await r.text()).toBeTruthy();
}

async function account(username: string, role: string): Promise<User> {
  const made = await office.post("/api/users", { data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST } });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await signIn(username, FIRST);
  const changed = await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN });
  expect(changed.status, changed.text).toBe(200);
  return signIn(username, OWN);
}

/** The design belongs to each person: set it for every account that opens a page. */
async function setLook(design: Design) {
  for (const u of [viewer, editor, approver]) {
    if (!u) continue;
    const r = await call(u, "PUT", "/api/auth/appearance", { design, color: "Light", window: "FullScreen" });
    expect(r.status, r.text).toBe(204);
  }
}

function watch(page: Page, allowed: RegExp[] = []) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const line = `${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`;
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400 && !allowed.some((x) => x.test(line))) problems.push(line);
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

/** The copied project's name carries markup (BMP C-4: stored HTML injection): the pages must show it as text. */
const named = (tag: string) => `Villa Serena Fit-Out (Demo) ${tag} <img src=x onerror=window.__xss=1>`;

/** A copy of the synthetic V3.3 backup with fresh ids (and a new project name), so it adds records. */
function freshV33(tag: string): Buffer {
  const text = V33.toString("utf8");
  const ids = new Set<string>();
  const walk = (x: unknown) => {
    if (Array.isArray(x)) x.forEach(walk);
    else if (x && typeof x === "object") {
      for (const [k, v] of Object.entries(x)) {
        if ((k === "id" || k === "originalId") && typeof v === "string") ids.add(v);
        walk(v);
      }
    }
  };
  walk(JSON.parse(text));
  let out = text;
  for (const id of ids) out = out.split(JSON.stringify(id)).join(JSON.stringify(`${id}_${tag}`));
  out = out.replace("Villa Serena Fit-Out (Demo)", named(tag));
  expect(out, "the copy has fresh ids").not.toEqual(text);
  return Buffer.from(out, "utf8");
}

const added = (report: { counts: Record<string, { typed_inserted: number }> }) => Object.values(report.counts).reduce((n, c) => n + c.typed_inserted, 0);

const projects = async (u: User) => (await call(u, "GET", "/api/financial/projects")).json().items as { id: string; name: string; source_id: string; open_review_items: number }[];
const demo = async (u: User) => (await projects(u)).find((p) => p.source_id === "proj_demo_1")!;
const reviewOf = async (u: User, query: string) => (await call(u, "GET", `/api/financial/review?${query}`)).json() as { items: { id: string; kind: string }[]; total: number };

const READS = ["/projects", `/projects/${NOBODY}/totals`, "/review"];

test.beforeAll(async () => {
  resetDatabase();
  admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  vip = await userFor(undefined as unknown as APIRequestContext, "VipClient");
  monitor = await userFor(undefined as unknown as APIRequestContext, "SiteMonitor", "Ana");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  bare = await account("fin56.bare", "OfficeStaff");
  viewer = await account("fin56.viewer", "OfficeAdmin");
  editor = await account("fin56.editor", "OfficeAdmin");
  approver = await account("fin56.approver", "OfficeAdmin");
  worker = await account("fin56.worker", "Maytungkulin");
});

test.afterAll(async () => {
  await setLook("Classic");
  await office?.dispose();
});

test("default denial: every Financial route answers 403 to every role", async () => {
  for (const [who, u] of [["office admin", admin], ["owner", vip], ["site monitor", monitor], ["office staff", bare], ["maytungkulin", worker]] as const) {
    for (const path of READS) expect((await call(u, "GET", `/api/financial${path}`)).status, `${who} GET ${path}`).toBe(403);
    expect((await call(u, "POST", `/api/financial/review/${NOBODY}/resolve`, { reason: "x" })).status, `${who} resolve`).toBe(403);
    expect((await send(u, "/api/financial/import", V33)).status, `${who} dry run`).toBe(403);
    expect((await send(u, `/api/financial/import?commit=true&approved_sha256=${sha256(V33)}`, V33)).status, `${who} commit`).toBe(403);
  }
});

test("a workspace holder without 'See Financial records' sees the closed page and no Review or Import link", async ({ browser }) => {
  await grant(bare, ["AccessFinancial"]);
  bare = await signIn(bare.username, OWN);
  for (const path of READS) expect((await call(bare, "GET", `/api/financial${path}`)).status, `GET ${path}`).toBe(403);
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openPage(page, bare, "/financial");
  await expect(page.getByTestId("financial-empty")).toBeVisible();
  await expect(page.getByText("Financial records aren't open to you")).toBeVisible();
  for (const id of ["fin-nav", "fin-nav-overview", "fin-nav-review", "fin-nav-import", "fin-projects"]) await expect(page.getByTestId(id)).toHaveCount(0);
  await openPage(page, bare, "/financial/review");
  await expect(page.getByTestId("fin-denied")).toBeVisible();
  await expect(page.getByTestId("financial-empty")).toHaveCount(0);
  await openPage(page, bare, "/financial/import");
  await expect(page.getByTestId("fin-import-denied")).toBeVisible();
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("grants: the viewer, the editor and the approver", async () => {
  await grant(viewer, ["AccessFinancial", "ViewFinancial"]);
  await grant(editor, ["AccessFinancial", "ViewFinancial", "EditFinancial"]);
  await grant(approver, ["AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial"]);
  [viewer, editor, approver] = [await signIn(viewer.username, OWN), await signIn(editor.username, OWN), await signIn(approver.username, OWN)];
  const list = await projects(viewer);
  expect(list.map((p) => p.source_id).sort()).toEqual(["proj_demo_1", "proj_edge_1"]);
});

for (const design of ["Classic", "GoldenGate"] as const) {
  test(`totals: the demo project's six figures, pending by purchase and overpaid, and its checks (${design})`, async ({ browser }) => {
    await setLook(design);
    const { context, page } = await newContext(browser);
    const problems = watch(page);
    await openPage(page, viewer, "/financial");
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    const d = await demo(viewer);
    // The list: both projects, the imported marker, the counts and the open review items.
    await expect(page.getByTestId("fin-project")).toHaveCount(2);
    const row = page.locator(`[data-testid=fin-project][data-project="${d.id}"]`);
    await expect(row.getByTestId("fin-imported")).toHaveText("Imported");
    await expect(row.getByTestId("fin-project-counts")).toHaveText("4 BOQ items · 3 purchases · 1 incomes");
    await expect(row.getByTestId("fin-project-open-reviews")).toHaveAttribute("data-count", String(d.open_review_items));
    // The viewer sees Overview and Review, not Import.
    await expect(page.getByTestId("fin-nav-review")).toBeVisible();
    await expect(page.getByTestId("fin-nav-import")).toHaveCount(0);
    await row.getByTestId("fin-project-name").click();
    await expect(page).toHaveURL(new RegExp(`/financial/projects/${d.id}$`));
    await ready(page);
    await expect(page.getByTestId("fin-project-title")).toHaveText("Villa Serena Fit-Out (Demo)");
    const figures: [string, string, number][] = [
      ["budget", "₱267,200.00", 26_720_000],
      ["committed", "₱247,000.00", 24_700_000],
      ["paid", "₱96,000.00", 9_600_000],
      ["pending", "₱151,000.00", 15_100_000],
      ["income", "₱300,000.00", 30_000_000],
      ["cash", "₱204,000.00", 20_400_000],
      ["pending-by-purchase", "₱152,000.00", 15_200_000],
      ["overpaid", "₱1,000.00", 100_000],
      ["committed-balance", "₱53,000.00", 5_300_000],
    ];
    for (const [key, text, cents] of figures) {
      const fig = page.getByTestId(`fin-total-${key}`);
      await expect(fig, key).toHaveText(text);
      await expect(fig, key).toHaveAttribute("data-cents", String(cents));
    }
    await expect(page.getByTestId("fin-total-variance")).toHaveAttribute("data-cents", "2020000");
    await expect(page.getByTestId("fin-used")).toHaveText("92.4% of the budget committed");
    await expect(page.getByTestId("fin-used")).toHaveAttribute("data-permille", "924");
    await expect(page.getByTestId("fin-pending-note")).toHaveText(
      "Pending is committed minus paid over the whole project, as in BMP V3.3. Pending by purchase adds up what each purchase still owes, so one overpaid purchase can't hide another's balance.",
    );
    // The overpaid purchase shows as a warning in words, not as "All checks pass".
    await expect(page.getByTestId("fin-sanity-item")).not.toHaveCount(0);
    await expect(page.getByTestId("fin-sanity")).not.toContainText("All checks pass");
    await expect(page.getByTestId("fin-ambiguous")).toHaveCount(0);
    // Nothing on the page is editable for a viewer: the only buttons are the tabs and "See the BOQ", which navigate (Phase 14B).
    await expect(page.getByTestId("fin-project-page").locator("input, textarea, select")).toHaveCount(0);
    // "Print this tab" (16C) and the hint bar's Dismiss (16D) change nothing either.
    await expect(page.getByTestId("fin-project-page").locator('button:not([role="tab"]):not([data-testid="fin-see-boq"]):not([data-testid="fin-print"]):not([data-testid="fin-hints-dismiss"])')).toHaveCount(0);
    // The edge project has a purchase that doesn't say whether its full payment included the charges.
    const edge = (await projects(viewer)).find((p) => p.source_id === "proj_edge_1")!;
    await openPage(page, viewer, `/financial/projects/${edge.id}`);
    await expect(page.getByTestId("fin-ambiguous")).toHaveAttribute("data-count", "1");
    await page.getByTestId("fin-ambiguous-link").click();
    await expect(page).toHaveURL(/\/financial\/review\?kind=AmbiguousFullPayment$/);
    await ready(page);
    await expect(page.getByTestId("fin-filter-kind")).toHaveValue("AmbiguousFullPayment");
    const ambiguous = await reviewOf(viewer, "kind=AmbiguousFullPayment");
    await expect(page.getByTestId("fin-review-count")).toHaveAttribute("data-total", String(ambiguous.total));
    await expect(page.getByTestId("fin-review-row")).toHaveCount(ambiguous.items.length);
    // The page stays mounted when only `?kind=` changes: its own Review link clears the filter.
    await page.getByTestId("fin-nav-review").click();
    await expect(page.getByTestId("fin-filter-kind")).toHaveValue("");
    await expect(page.getByTestId("fin-review-count")).toHaveAttribute("data-total", String((await reviewOf(viewer, "status=Open")).total));
    // A missing project reads plainly.
    await openPage(page, viewer, `/financial/projects/${NOBODY}`);
    await expect(page.getByTestId("fin-missing")).toContainText("This project doesn't exist or isn't open to you.");
    expect(problems.filter((p) => !p.startsWith("404 GET /api/financial/projects/")), problems.join("\n")).toEqual([]);
    await context.close();
  });
}

test("review: the viewer sees the queue without Resolve; the approver resolves the Overpaid item with a reason, once", async ({ browser }) => {
  await setLook("Classic");
  const overpaid = await reviewOf(viewer, "kind=Overpaid");
  expect(overpaid.total, "the sample has two overpaid purchases").toBeGreaterThanOrEqual(2);
  const [first, second] = overpaid.items;
  const { context, page } = await newContext(browser);
  const problems = watch(page, [/^409 /]);
  // The viewer: the list agrees with the API, every kind reads in words, and there is no Resolve.
  await openPage(page, viewer, "/financial/review");
  const open = await reviewOf(viewer, "status=Open");
  await expect(page.getByTestId("fin-review-count")).toHaveAttribute("data-total", String(open.total));
  await expect(page.getByTestId("fin-review-count")).toContainText(`Showing ${open.items.length} of ${open.total}`);
  await expect(page.getByTestId("fin-resolve")).toHaveCount(0);
  await expect(page.getByTestId("fin-review-kind").filter({ hasText: /^[A-Z][a-z]+[A-Z]/ }), "no kind code leaks onto the page").toHaveCount(0);
  await page.getByTestId("fin-filter-kind").selectOption("Overpaid");
  await expect(page.getByTestId("fin-review-count")).toHaveAttribute("data-total", String(overpaid.total));
  await expect(page.getByTestId("fin-review-kind").first()).toHaveText("Paid more than the purchase costs");
  expect((await call(viewer, "POST", `/api/financial/review/${first.id}/resolve`, { reason: "Checked" })).status, "the viewer can't resolve").toBe(403);
  expect((await call(editor, "POST", `/api/financial/review/${first.id}/resolve`, { reason: "Checked" })).status, "the editor can't resolve").toBe(403);
  // The approver: Save waits for a reason, and the API refuses a blank one.
  expect((await call(approver, "POST", `/api/financial/review/${first.id}/resolve`, { reason: "   " })).status, "a blank reason is a 400").toBe(400);
  await openPage(page, approver, "/financial/review?kind=Overpaid");
  const item = page.locator(`[data-testid=fin-review-row][data-id="${first.id}"]`);
  await item.getByTestId("fin-resolve").click();
  await expect(page.getByTestId("fin-resolve-save")).toBeDisabled();
  await page.getByTestId("fin-resolve-reason").fill("   ");
  await expect(page.getByTestId("fin-resolve-save")).toBeDisabled();
  await page.getByTestId("fin-resolve-reason").fill("Checked with the supplier");
  await expect(page.getByTestId("fin-resolve-save")).toBeEnabled();
  await page.getByTestId("fin-resolve-save").click();
  // It leaves the Open filter and shows under Resolved with its reason.
  await expect(item).toHaveCount(0);
  await expect(page.getByTestId("fin-review-count")).toHaveAttribute("data-total", String(overpaid.total - 1));
  await page.getByTestId("fin-filter-status").selectOption("Resolved");
  const done = page.locator(`[data-testid=fin-review-row][data-id="${first.id}"]`);
  await expect(done).toHaveAttribute("data-status", "Resolved");
  await expect(done.getByTestId("fin-review-reason")).toContainText("Checked with the supplier");
  expect((await call(approver, "POST", `/api/financial/review/${first.id}/resolve`, { reason: "Again" })).status, "a second decision is a conflict").toBe(409);
  // A stale page: somebody else settles the other item first, and the page shows the server's words.
  await page.routeWebSocket(/\/ws(\?|$)/, () => {});
  await openPage(page, approver, "/financial/review?kind=Overpaid");
  await page.locator(`[data-testid=fin-review-row][data-id="${second.id}"]`).getByTestId("fin-resolve").click();
  expect((await call(approver, "POST", `/api/financial/review/${second.id}/resolve`, { reason: "Settled elsewhere" })).status).toBe(200);
  await page.getByTestId("fin-resolve-reason").fill("Settled here");
  await page.getByTestId("fin-resolve-save").click();
  await expect(page.getByTestId("fin-resolve-error")).toHaveText("Somebody already settled this item. Reload the list.");
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

test("import: the editor checks a file that is already imported, a V3.1 file is refused, and without approval there is no Import button", async ({ browser }) => {
  await setLook("Classic");
  // The API: a refused file answers 400 with the server's message; an unapproved commit answers 403.
  const refused = await send(editor, "/api/financial/import?name=old.json", V31);
  expect(refused.status, refused.text).toBe(400);
  expect(refused.json().message).toContain("only 3.3");
  expect((await send(editor, `/api/financial/import?commit=true&approved_sha256=${sha256(V33)}`, V33)).status, "the editor can't commit").toBe(403);
  const dry = await send(editor, "/api/financial/import?name=again.json", V33);
  expect(dry.status, dry.text).toBe(200);
  expect(added(dry.json()), "nothing new: the sample already holds this file").toBe(0);
  const { context, page } = await newContext(browser);
  const problems = watch(page, [/^400 POST \/api\/financial\/import/]);
  // The viewer has no Import link and the page says so.
  await openPage(page, viewer, "/financial/import");
  await expect(page.getByTestId("fin-import-denied")).toBeVisible();
  await expect(page.getByTestId("fin-nav-import")).toHaveCount(0);
  // The editor checks the V3.3 file: the hash, nothing new, no new review items, and no Import button.
  await openPage(page, editor, "/financial/import");
  await expect(page.getByTestId("fin-nav-import")).toBeVisible();
  await expect(page.getByTestId("fin-check")).toBeDisabled();
  await page.getByTestId("fin-file").setInputFiles({ name: "bmp_v33.json", mimeType: "application/json", buffer: V33 });
  await page.getByTestId("fin-check").click();
  await expect(page.getByTestId("fin-imp-sha")).toHaveText(sha256(V33));
  await expect(page.getByTestId("fin-imp-added")).toHaveAttribute("data-added", "0");
  await expect(page.getByTestId("fin-imp-added")).toContainText("Nothing new");
  await expect(page.getByTestId("fin-imp-reviews")).toHaveAttribute("data-new", "0");
  await expect(page.getByTestId("fin-imp-report")).toHaveAttribute("data-committed", "false");
  await expect(page.getByTestId("fin-import-commit")).toHaveCount(0);
  await expect(page.locator("main")).not.toContainText(/restore|replace/i);
  // The V3.1 file is refused with the server's own message.
  await page.getByTestId("fin-file").setInputFiles({ name: "bmp_v31.json", mimeType: "application/json", buffer: V31 });
  await page.getByTestId("fin-check").click();
  await expect(page.getByTestId("fin-import-error")).toContainText("only 3.3");
  await expect(page.getByTestId("fin-imp-report")).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});

for (const design of ["Classic", "GoldenGate"] as const) {
  test(`import: the approver commits a new synthetic V3.3 file, then the same file again adds nothing (${design})`, async ({ browser }) => {
    await setLook(design);
    const tag = `n${Date.now().toString(36)}${design === "Classic" ? "c" : "g"}`;
    const file = freshV33(tag);
    const before = (await projects(approver)).length;
    const { context, page } = await newContext(browser);
    const problems = watch(page);
    await openPage(page, approver, "/financial/import");
    expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(design === "GoldenGate" ? "golden-gate" : "classic");
    await page.getByTestId("fin-file").setInputFiles({ name: `bmp_v33_${tag}.json`, mimeType: "application/json", buffer: file });
    await page.getByTestId("fin-check").click();
    await expect(page.getByTestId("fin-imp-sha")).toHaveText(sha256(file));
    const n = Number(await page.getByTestId("fin-imp-added").getAttribute("data-added"));
    expect(n, "a file with fresh ids adds records").toBeGreaterThan(0);
    // Checking wrote nothing.
    expect((await projects(approver)).length).toBe(before);
    // The commit asks first, in words.
    await page.getByTestId("fin-import-commit").click();
    await expect(page.getByTestId("fin-import-ask")).toHaveText(`This adds ${n} records. Nothing existing is changed or deleted.`);
    await page.getByTestId("fin-import-confirm").click();
    await expect(page.getByTestId("fin-imp-report")).toHaveAttribute("data-committed", "true");
    await expect(page.getByTestId("fin-import-commit")).toHaveCount(0);
    // The page links to the new project, which opens with its totals.
    const link = page.getByTestId("fin-imp-links").getByRole("link", { name: named(tag) });
    await expect(link).toBeVisible();
    await link.click();
    await ready(page);
    await expect(page.getByTestId("fin-project-title")).toHaveText(named(tag));
    await expect(page.getByTestId("fin-total-budget")).toHaveAttribute("data-cents", "26720000");
    // The new project is in the list, its markup shown as text and never run.
    await openPage(page, approver, "/financial");
    await expect(page.getByTestId("fin-project")).toHaveCount(before + 2);
    await expect(page.getByTestId("fin-project-name").filter({ hasText: named(tag) })).toHaveCount(1);
    await expect(page.locator("main img[src=x]")).toHaveCount(0);
    expect(await page.evaluate(() => (window as unknown as { __xss?: number }).__xss), "the name's markup never ran").toBeUndefined();
    // The same file again adds nothing, and the list doesn't grow.
    const again = await send(approver, `/api/financial/import?commit=true&approved_sha256=${sha256(file)}&name=again.json`, file);
    expect(again.status, again.text).toBe(200);
    expect(added(again.json()), "nothing new the second time").toBe(0);
    expect(again.json().raw_records.inserted).toBe(0);
    expect((await projects(approver)).length).toBe(before + 2);
    expect(problems, problems.join("\n")).toEqual([]);
    await context.close();
  });
}

test("the owner reads the totals but can't record or approve; a Maytungkulin is refused all of it", async () => {
  const everything = ["AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial"];
  await grant(vip, everything);
  const owner = await signIn(vip.username, "SiteMonitor-demo");
  await grant(worker, everything);
  const w = await signIn(worker.username, OWN);
  // The owner: reads (200), but the Edit and Approve ticks do nothing.
  const d = await demo(approver);
  const totals = await call(owner, "GET", `/api/financial/projects/${d.id}/totals`);
  expect(totals.status, totals.text).toBe(200);
  expect(totals.json().paid.cents).toBe(9_600_000);
  expect((await call(owner, "GET", "/api/financial/projects")).status).toBe(200);
  expect((await call(owner, "GET", "/api/financial/review")).status).toBe(200);
  const item = (await reviewOf(approver, "status=Open")).items[0];
  expect((await send(owner, "/api/financial/import", V33)).status, "the owner can't record: dry run").toBe(403);
  expect((await send(owner, `/api/financial/import?commit=true&approved_sha256=${sha256(V33)}`, V33)).status, "the owner can't approve: commit").toBe(403);
  expect((await call(owner, "POST", `/api/financial/review/${item.id}/resolve`, { reason: "Checked" })).status, "the owner can't approve: resolve").toBe(403);
  // A Maytungkulin: nothing.
  for (const path of READS) expect((await call(w, "GET", `/api/financial${path}`)).status, `GET ${path}`).toBe(403);
  expect((await send(w, "/api/financial/import", V33)).status).toBe(403);
  expect((await call(w, "POST", `/api/financial/review/${item.id}/resolve`, { reason: "Checked" })).status).toBe(403);
});

test("the owner's own page opens the Financial overview without Import", async ({ browser }) => {
  await setLook("Classic");
  const { context, page } = await newContext(browser);
  const problems = watch(page);
  await openAs(page, "VipClient", "/financial");
  await ready(page);
  await expect(page.getByTestId("fin-project")).not.toHaveCount(0);
  await expect(page.getByTestId("fin-nav-review")).toBeVisible();
  await expect(page.getByTestId("fin-nav-import")).toHaveCount(0);
  expect(problems, problems.join("\n")).toEqual([]);
  await context.close();
});
