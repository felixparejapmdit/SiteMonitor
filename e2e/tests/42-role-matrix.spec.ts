/**
 * Role matrix (03:15, 12:4): every role calls the API directly with record ids
 * from another zone or workspace, and each answer is asserted, stored files
 * (/uploads) and the live-updates socket (/ws) included. Accounts are made
 * through the admin API on the sample estate; nothing here uses real people's data.
 */
import { randomBytes } from "node:crypto";
import { request as httpRequest } from "node:http";
import { APIRequestContext, APIResponse, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, pngBuffer, resetDatabase, setClinic, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(240_000);

const FIRST = "first-password-2026";
const OWN = "matrix own passphrase 2026";
const PNG = `data:image/png;base64,${pngBuffer(64, 36).toString("base64")}`;

type Who = "vip" | "admin" | "monitor" | "staff" | "bare" | "worker";
/** Column order of the expected statuses in MATRIX. */
const WHO: Who[] = ["vip", "admin", "monitor", "staff", "bare", "worker"];
/** The office goes last, so a change it may make can't alter what the others were asked. */
const RUN: Who[] = ["worker", "bare", "staff", "monitor", "vip", "admin"];

let office: APIRequestContext;
const people = {} as Record<Who, User>;
/** Record ids and file URLs from the sample estate and the set-up below. */
const r = {} as Record<string, string>;
let suiteForm: unknown;

/** Calls an /api or /uploads path as `u` (no session when null). */
async function call(u: User | null, method: string, path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: u ? { authorization: `Bearer ${u.token}` } : {} });
  const res = await ctx.fetch(path, { method, data });
  const out = { status: res.status(), text: await res.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

async function ok(res: Promise<APIResponse>) {
  const x = await res;
  expect(x.ok(), await x.text()).toBeTruthy();
  return x.json();
}

const grant = (user_id: string, granted: string[]) => ok(office.put("/api/access", { data: { changes: [{ user_id, access: { granted, revoked: [] } }] } }));

/** One account through the admin API, signed in with its own password (new accounts must change the first one). */
async function account(username: string, role: string, extra: Record<string, unknown> = {}, granted: string[] = []): Promise<User> {
  const made = await ok(office.post("/api/users", {
    data: { name: `Test ${username}`, role, phone: "", username, assigned_area_ids: [], is_active: true, initial_password: FIRST, ...extra },
  }));
  if (granted.length) await grant(made.id, granted);
  const first = await signIn(username, FIRST);
  expect((await call(first, "POST", "/api/auth/password", { current_password: FIRST, new_password: OWN })).status).toBeLessThan(300);
  return signIn(username, OWN);
}

/** Opens /ws the way a browser does and returns the status (101 = connected); the socket is closed at once. */
function upgrade(token?: string): Promise<number> {
  const url = new URL("/ws", BASE_URL);
  return new Promise((resolve, reject) => {
    const req = httpRequest({
      host: url.hostname === "localhost" ? "127.0.0.1" : url.hostname,
      port: url.port,
      path: url.pathname,
      headers: {
        connection: "Upgrade",
        upgrade: "websocket",
        "sec-websocket-version": "13",
        "sec-websocket-key": randomBytes(16).toString("base64"),
        ...(token ? { authorization: `Bearer ${token}` } : {}),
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

const soon = (days: number) => new Date(Date.now() + days * 86_400_000);
const tomorrow = () => {
  const d = soon(1);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const report = (work_item_id: string, photo_data_url: string | null = null) => ({
  work_item_id, category: "DesignDecision", urgency: "Standard", title: "Matrix report", issue_description: "Test only.", mitigation_action_taken: "", photo_data_url,
});
const slot = (area_id: string, asset_ids: string[] = [], work_item_id: string | null = null) => {
  const start = soon(4);
  return {
    area_id, work_item_id, title: "Matrix slot", description: "", event_type: "RoutineMaintenance", intrusion_level: "Silent",
    start_time: start.toISOString(), end_time: new Date(start.getTime() + 3_600_000).toISOString(), asset_ids,
  };
};
const machine = (current_area_id: string, name = "Matrix lift") => ({ name, mobility: "MobileMachinery", current_area_id, is_retired: false });

type Row = [what: string, method: "GET" | "POST" | "PUT" | "PATCH", path: () => string, expected: number[], body?: () => unknown];

/** One call per row; the statuses follow WHO: VIP, Office Admin, Site Monitor (one zone),
 *  Office Staff (one zone; Construction + crew), Office Staff without grants, Maytungkulin. */
// Residential work, monitoring and alerts (Phase 11): every route is denied to every role until granted.
// The bodies are well formed so the refusal comes from the access check, not from parsing.
const NIL = "00000000-0000-0000-0000-000000000000";
const RES = "/api/maintenance/residential";
const NONE = [403, 403, 403, 403, 403, 403];
const RESIDENTIAL_WORK: Row[] = [
  ["creating a Residential work order", "POST", () => `${RES}/work-orders`, NONE, () => ({ zone_id: NIL })],
  ["editing a Residential work order", "PATCH", () => `${RES}/work-orders/${NIL}`, NONE, () => ({ version: 1 })],
  ["moving a Residential work order on", "POST", () => `${RES}/work-orders/${NIL}/transition`, NONE, () => ({ to: "Planned", version: 1 })],
  ["ticking a Residential task", "POST", () => `${RES}/work-orders/${NIL}/tasks/${NIL}/done`, NONE],
  ["converting a Residential plan", "POST", () => `${RES}/plans/${NIL}/convert`, NONE],
  ["reconciling Residential plans", "POST", () => `${RES}/plans/reconcile`, NONE],
  ["the plan matches", "GET", () => `${RES}/plans/matches`, NONE],
  ["deciding a plan match", "POST", () => `${RES}/plans/matches/${NIL}/decide`, NONE, () => ({ confirm: true, reason: "Matrix" })],
  ["the Residential check catalogue", "GET", () => `${RES}/checks/catalog`, NONE],
  ["editing a Residential check", "PUT", () => `${RES}/checks/catalog/leaks`, NONE, () => ({ label: "Leaks", description: "", event_trigger: null, proposed: true, active: true })],
  ["the monitoring checks", "GET", () => `${RES}/monitoring/definitions`, NONE],
  ["defining a monitoring check", "POST", () => `${RES}/monitoring/definitions`, NONE, () => ({ zone_id: NIL, check_key: "leaks" })],
  ["editing a monitoring check", "PATCH", () => `${RES}/monitoring/definitions/${NIL}`, NONE, () => ({ version: 1 })],
  ["logging an observation", "POST", () => `${RES}/monitoring/definitions/${NIL}/observations`, NONE, () => ({ observed_at: "2026-01-01T00:00:00Z", result_kind: "Observation" })],
  ["the observations", "GET", () => `${RES}/monitoring/observations`, NONE],
  ["the findings", "GET", () => `${RES}/findings`, NONE],
  ["reporting a finding", "POST", () => `${RES}/findings`, NONE, () => ({ zone_id: NIL, severity: "High", description: "Matrix" })],
  ["resolving a finding", "POST", () => `${RES}/findings/${NIL}/resolve`, NONE, () => ({ version: 1, note: "Matrix" })],
  ["verifying a finding", "POST", () => `${RES}/findings/${NIL}/verify`, NONE, () => ({ version: 1 })],
  ["the Residential alerts", "GET", () => `${RES}/alerts`, NONE],
  ["sweeping for Residential alerts", "POST", () => `${RES}/alerts/sweep`, NONE],
  ...["ack", "assign", "resolve", "verify"].map((a): Row => [`${a} a Residential alert`, "POST", () => `${RES}/alerts/${NIL}/${a}`, NONE, () => ({ version: 1, note: "Matrix" })]),
  ["a Residential report", "GET", () => `${RES}/reports/daily`, NONE],
];

// Financial (Phase 13A, D-76): the three new permissions start off for every role, Office Admin included,
// and each route also needs the Financial workspace (AccessFinancial) with the Workspaces switch on.
const FIN = "/api/financial";
const PURCHASE = {
  item_name: "Matrix", supplier: "Matrix", actual: "1", discount: "", stage: "quote", delivery_date: "2026-01-01", down: "", down_date: null, full: "", full_date: null,
  full_includes_charges: false, boq_items: [], charges: [], batches: [],
};
const FINANCIAL: Row[] = [
  ["the Financial project list", "GET", () => `${FIN}/projects`, NONE],
  ["a Financial project's totals", "GET", () => `${FIN}/projects/${NIL}/totals`, NONE],
  ["the Financial review queue", "GET", () => `${FIN}/review`, NONE],
  ["settling a Financial review item", "POST", () => `${FIN}/review/${NIL}/resolve`, NONE, () => ({ reason: "Matrix" })],
  ["a Financial import dry run", "POST", () => `${FIN}/import`, NONE, () => ({ version: "3.3" })],
  ["committing a Financial import", "POST", () => `${FIN}/import?commit=true`, NONE, () => ({ version: "3.3" })],
  // Phase 14A: projects and BOQ items (D-76 to D-79). Every role is refused by default.
  ["a Financial project", "GET", () => `${FIN}/projects/${NIL}`, NONE],
  ["creating a Financial project", "POST", () => `${FIN}/projects`, NONE, () => ({ name: "Matrix" })],
  ["editing a Financial project", "PUT", () => `${FIN}/projects/${NIL}`, NONE, () => ({ version: 1, name: "Matrix" })],
  ["deleting a Financial project", "POST", () => `${FIN}/projects/${NIL}/delete`, NONE, () => ({ reason: "Matrix", version: 1 })],
  ["a Financial project's BOQ", "GET", () => `${FIN}/projects/${NIL}/boq`, NONE],
  ["adding a BOQ item", "POST", () => `${FIN}/projects/${NIL}/boq`, NONE, () => ({ item_name: "Matrix", quantity: "1", unit_price: "1" })],
  ["editing a BOQ item", "PUT", () => `${FIN}/boq/${NIL}`, NONE, () => ({ version: 1, item_name: "Matrix", quantity: "1", unit_price: "1" })],
  ["moving a BOQ item", "POST", () => `${FIN}/boq/${NIL}/move`, NONE, () => ({ to: 0, version: 1 })],
  ["copying a BOQ item", "POST", () => `${FIN}/boq/${NIL}/duplicate`, NONE],
  ["deleting a BOQ item", "POST", () => `${FIN}/boq/${NIL}/delete`, NONE, () => ({ reason: "Matrix", version: 1 })],
  ["the BOQ name suggestions", "GET", () => `${FIN}/boq-names`, NONE],
  // Phase 15A: purchases, their stages and bulk changes (D-80 to D-83). Every role is refused by default.
  ["a Financial project's purchases", "GET", () => `${FIN}/projects/${NIL}/purchases`, NONE],
  ["adding a purchase", "POST", () => `${FIN}/projects/${NIL}/purchases`, NONE, () => ({ ...PURCHASE })],
  ["moving purchases forward together", "POST", () => `${FIN}/projects/${NIL}/purchases/stage`, NONE, () => ({ items: [{ id: NIL, version: 1 }], stage: "deposit" })],
  ["deleting purchases", "POST", () => `${FIN}/projects/${NIL}/purchases/delete`, NONE, () => ({ items: [{ id: NIL, version: 1 }], reason: "Matrix" })],
  ["a purchase", "GET", () => `${FIN}/purchases/${NIL}`, NONE],
  ["editing a purchase", "PUT", () => `${FIN}/purchases/${NIL}`, NONE, () => ({ version: 1, ...PURCHASE })],
  ["moving a purchase to a stage", "POST", () => `${FIN}/purchases/${NIL}/stage`, NONE, () => ({ version: 1, stage: "deposit" })],
  ["copying a purchase", "POST", () => `${FIN}/purchases/${NIL}/duplicate`, NONE],
  // Phase 16A: incomes, receipt files, closeout, the ledger, the audit trail and undo (D-84 to D-89). Every role is refused by default.
  ["a Financial project's incomes", "GET", () => `${FIN}/projects/${NIL}/incomes`, NONE],
  ["adding an income", "POST", () => `${FIN}/projects/${NIL}/incomes`, NONE, () => ({ date: "2026-01-01", amount: "1" })],
  ["an income", "GET", () => `${FIN}/incomes/${NIL}`, NONE],
  ["editing an income", "PUT", () => `${FIN}/incomes/${NIL}`, NONE, () => ({ version: 1, date: "2026-01-01", amount: "1" })],
  ["deleting an income", "POST", () => `${FIN}/incomes/${NIL}/delete`, NONE, () => ({ reason: "Matrix", version: 1 })],
  ["attaching a receipt to a purchase", "POST", () => `${FIN}/purchases/${NIL}/attachments`, NONE, () => ({ data_url: PNG })],
  ["attaching a receipt to an income", "POST", () => `${FIN}/incomes/${NIL}/attachments`, NONE, () => ({ data_url: PNG })],
  ["a receipt file", "GET", () => `${FIN}/attachments/${NIL}`, NONE],
  ["removing a receipt file", "POST", () => `${FIN}/attachments/${NIL}/delete`, NONE, () => ({ reason: "Matrix", version: 1 })],
  ["closing out a Financial project", "POST", () => `${FIN}/projects/${NIL}/closeout`, NONE, () => ({ version: 1, status: "Audited" })],
  ["reopening a Financial project", "POST", () => `${FIN}/projects/${NIL}/reopen`, NONE, () => ({ version: 1, reason: "Matrix" })],
  ["a Financial project's ledger", "GET", () => `${FIN}/projects/${NIL}/ledger`, NONE],
  ["the Financial audit trail", "GET", () => `${FIN}/audit`, NONE],
  ["undoing a Financial delete", "POST", () => `${FIN}/audit/restore`, NONE, () => ({ records: [NIL] })],
  // Phase 17: approved links to the operational workspaces (D-93 to D-96). A link needs the rights of both sides, so every role is refused by default.
  ["a Financial project's linked work", "GET", () => `${FIN}/projects/${NIL}/links`, NONE],
  ["a purchase's linked replacements", "GET", () => `${FIN}/purchases/${NIL}/links`, NONE],
  ["linking a project to a Financial project", "PUT", () => `/api/work-items/${NIL}/financial-link`, NONE, () => ({ project_id: null })],
  ["linking a replacement to a Financial purchase", "PUT", () => `${RES}/replacements/${NIL}/purchase-link`, NONE, () => ({ purchase_id: null })],
  // Phase 16D: the Financial quick search needs "See Financial records" like every read.
  ["the Financial quick search", "GET", () => `${FIN}/search?q=matrix`, NONE],
];

const MATRIX: Row[] = [
  // Projects: reads follow the workspace (D-07), changes need the right and the zone.
  ["a project in another zone", "GET", () => `/api/work-items/${r.suite}`, [200, 200, 200, 200, 404, 403]],
  ["a project in another workspace", "GET", () => `/api/work-items/${r.pool}`, [200, 200, 200, 404, 404, 403]],
  ["editing a project in another zone", "PUT", () => `/api/work-items/${r.suite}`, [403, 200, 403, 403, 403, 403], () => suiteForm],
  // Field reports
  ["filing a report on another zone's project", "POST", () => "/api/decisions", [403, 200, 403, 403, 403, 403], () => report(r.suite)],
  ["editing another zone's report", "PUT", () => `/api/decisions/${r.report}`, [403, 200, 403, 403, 404, 403], () => ({ ...report(r.suite), remove_photo: false })],
  // Photos and call-outs
  ["uploading a photo to another zone's project", "POST", () => "/api/photos", [403, 200, 403, 403, 403, 403], () => ({ work_item_id: r.suite, caption: "Matrix", image_data_url: PNG })],
  ["a call-out on another zone's photo", "POST", () => `/api/photos/${r.outPhoto}/callouts`, [200, 403, 403, 403, 403, 403], () => ({ x_percent: 40, y_percent: 40, comment: "Matrix note" })],
  ["reviewing a call-out in another zone", "PUT", () => `/api/callouts/${r.callout}/review`, [403, 200, 403, 403, 403, 403]],
  // Stored files: each opens only for those who may see its record. Like the
  // lists that show them, reads follow the workspace in every zone (D-07).
  ["the photo file of another zone's project", "GET", () => r.outPhotoUrl, [200, 200, 200, 200, 403, 403]],
  ["the photo file of a project in the zone", "GET", () => r.inPhotoUrl, [200, 200, 200, 200, 403, 403]],
  ["a report's photo file (the monitor's draft)", "GET", () => r.reportPhotoUrl, [404, 200, 200, 404, 403, 403]],
  // Residential Maintenance: off for every role until granted (Phase 10).
  ["the Residential overview", "GET", () => "/api/maintenance/residential/overview", [403, 403, 403, 403, 403, 403]],
  ["the records behind a Residential count", "GET", () => "/api/maintenance/residential/items?kpi=blocked", [403, 403, 403, 403, 403, 403]],
  ["linking a Residential zone to the map", "PUT", () => `/api/maintenance/residential/zones/${r.zone}/area`, [403, 403, 403, 403, 403, 403], () => ({ spatial_area_id: null, reason: "Matrix" })],
  ...RESIDENTIAL_WORK,
  ...FINANCIAL,
  // Equipment
  ["adding equipment in another zone", "POST", () => "/api/assets", [403, 200, 403, 403, 403, 403], () => machine(r.out)],
  ["moving equipment to another zone", "PUT", () => `/api/assets/${r.mixer}`, [403, 200, 403, 403, 403, 403], () => machine(r.out, "Matrix mixer")],
  // Schedule
  ["scheduling work in another zone", "POST", () => "/api/agenda", [403, 200, 403, 403, 403, 403], () => slot(r.out)],
  ["booking machinery kept in another zone", "POST", () => "/api/agenda", [403, 200, 403, 403, 403, 403], () => slot(r.zone, [r.backhoe])],
  // Workforce: lists and changes stay in the zones of zone-limited staff.
  ["the backup status", "GET", () => "/api/settings/backup-status", [403, 200, 403, 403, 403, 403]],
  ["the workers list", "GET", () => "/api/workers", [403, 200, 200, 200, 403, 403]],
  ["another zone's worker: status", "PUT", () => `/api/workers/${r.outWorker}/status`, [403, 200, 403, 403, 403, 403], () => ({ status: "Present", reason: "" })],
  // WP3A adds require_visible to the photo; before it, zone-limited crew managers got 200 here.
  ["another zone's worker: photo", "GET", () => `/api/workers/${r.outWorker}/photo`, [403, 200, 403, 403, 403, 403]],
  ["another zone's worker: profile", "GET", () => `/api/workers/${r.outWorker}/profile`, [403, 200, 403, 403, 403, 403]],
  ["clinic records", "GET", () => "/api/workforce/records/health_events", [403, 200, 403, 403, 403, 403]],
  // Job orders
  ["the job order board", "GET", () => "/api/job-orders", [403, 200, 403, 403, 403, 403]],
  ["a job order for another zone's worker", "POST", () => "/api/job-orders/requests", [403, 200, 403, 403, 403, 403],
    () => ({ ids: [r.outWorker], date: tomorrow(), mode: "all", sig: "", fingerprint: "" })],
  // Deny by default: no workspace, no map or equipment.
  ["the estate map", "GET", () => "/api/estate/map", [200, 200, 200, 200, 403, 403]],
  ["the equipment list", "GET", () => "/api/assets", [200, 200, 200, 200, 403, 403]],
  ["the directory", "GET", () => "/api/users", [200, 200, 200, 200, 200, 403]],
];

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  await setClinic(true); // so the clinic grant below means something

  type Node = { area: { id: string; name: string }; children: Node[] };
  const areas: { id: string; name: string }[] = [];
  const walk = (nodes: Node[]) => {
    for (const n of nodes) {
      areas.push(n.area);
      walk(n.children);
    }
  };
  walk((await ok(office.get("/api/estate/map"))).areas);
  const area = (name: string) => areas.find((a) => a.name === name)!.id;
  r.zone = area("Grand Garden"); // the one zone of the zone-limited accounts
  r.out = area("Main Residence 1");
  const items: { id: string; title: string }[] = await ok(office.get("/api/work-items"));
  const item = (title: string) => items.find((w) => w.title === title)!.id;
  r.wall = item("Retaining Wall Leveling"); // Construction, in the zone
  r.suite = item("Master Suite Refit"); // Construction, another zone
  r.pool = item("Swimming Pool Cleanup"); // Maintenance, another zone
  const detail = await ok(office.get(`/api/work-items/${r.suite}`));
  const w = detail.item;
  suiteForm = {
    domain: w.domain, area_id: w.area_id, stream: w.stream, title: w.title, description: w.description, status: w.status,
    target_deadline: w.current_target_deadline, personnel: w.personnel,
    phases: detail.phases.map((p: { id: string; phase_name: string; weight_percentage: number }) => ({ id: p.id, phase_name: p.phase_name, weight_percentage: p.weight_percentage })),
  };
  const { assets } = await ok(office.get("/api/assets"));
  const asset = (name: string) => assets.find((a: { name: string }) => a.name === name);
  r.crane = asset("2-Ton Mini Crane").id; // kept in the zone
  r.backhoe = asset("Backhoe").id; // kept in another zone
  r.backhoeArea = asset("Backhoe").current_area_id;
  r.mixer = (await ok(office.post("/api/assets", { data: machine(r.zone, "Matrix mixer") }))).id;

  const photo = (work_item_id: string) => ok(office.post("/api/photos", { data: { work_item_id, caption: "Matrix photo", image_data_url: PNG } }));
  const outside = await photo(r.suite);
  [r.outPhoto, r.outPhotoUrl] = [outside.id, outside.image_url];
  r.inPhotoUrl = (await photo(r.wall)).image_url;
  r.report = (await ok(office.post("/api/decisions", { data: report(r.suite) }))).id;

  const worker = (name: string, a_number: string, work_area_id: string) => ok(office.post("/api/workers", {
    data: { name, a_number, phone: "", trade: "Mason", department: "Job-site Construction", area: "", work_area_id, project_group: "", group_role: "Member", status: "Present", archived: false },
  }));
  r.inWorker = (await worker("Matrix Inside", "99421", r.zone)).id;
  r.outWorker = (await worker("Matrix Outside", "99422", r.out)).id;
  await ok(office.put(`/api/workers/${r.outWorker}/profile`, { data: { photoUrl: PNG } }));

  people.vip = await account("matrix.vip", "VipClient");
  people.admin = await account("matrix.admin", "OfficeAdmin");
  people.monitor = await account("matrix.monitor", "SiteMonitor", { assigned_area_ids: [r.zone] });
  people.staff = await account("matrix.staff", "OfficeStaff", { assigned_area_ids: [r.zone] }, ["AccessConstruction", "ManageCrew"]);
  people.bare = await account("matrix.bare", "OfficeStaff", { assigned_area_ids: [r.zone] });
  people.worker = await account("matrix.worker", "Maytungkulin", { worker_id: r.inWorker });

  const callout = await call(people.vip, "POST", `/api/photos/${r.outPhoto}/callouts`, { x_percent: 20, y_percent: 20, comment: "Matrix" });
  expect(callout.status, callout.text).toBe(200);
  r.callout = callout.json().id;
  // The monitor's own draft with a photo: private to the office and its author until it is sent to the owner.
  const draft = await call(people.monitor, "POST", "/api/decisions", report(r.wall, PNG));
  expect(draft.status, draft.text).toBe(200);
  r.reportPhotoUrl = draft.json().photo_url;
});

test.afterAll(async () => {
  await setClinic(false);
  await office?.dispose();
});

test("each role gets exactly its answer for records in another zone or workspace", async () => {
  const failures: string[] = [];
  for (const [what, method, path, expected, body] of MATRIX) {
    for (const who of RUN) {
      const want = expected[WHO.indexOf(who)];
      const got = await call(people[who], method, path(), body?.());
      if (got.status !== want) failures.push(`${who}: ${what} (${method} ${path()}) → ${got.status}, expected ${want}: ${got.text.slice(0, 120)}`);
    }
  }
  expect(failures, failures.join("\n")).toEqual([]);
  // Nobody without a session gets anything.
  for (const path of ["/api/work-items", r.outPhotoUrl, r.inPhotoUrl]) expect((await call(null, "GET", path)).status, path).toBe(401);
});

test("lists hold only what each role may see", async () => {
  const ids = async (who: Who, path: string) => (await call(people[who], "GET", path)).json().map((x: { id: string }) => x.id);
  for (const who of ["monitor", "staff"] as const) {
    const seen = await ids(who, "/api/workers");
    expect(seen, who).toContain(r.inWorker);
    expect(seen, who).not.toContain(r.outWorker);
  }
  expect(await ids("monitor", "/api/decisions"), "someone else's report").not.toContain(r.report);
  expect(await ids("bare", "/api/users"), "no workspace: only themselves").toEqual([people.bare.id]);
  const workers = async (who: Who) => (await call(people[who], "GET", "/api/users")).json().filter((u: { role: string }) => u.role === "Maytungkulin").length;
  for (const who of ["vip", "monitor", "staff"] as const) expect(await workers(who), who).toBe(0);
  expect(await workers("admin"), "the people who manage accounts see them").toBeGreaterThan(0);
});

test("the live-updates socket: signed-in accounts connect; no session or a pending password change doesn't", async () => {
  // Only change signals travel on it; each account's own reads decide what it then gets.
  for (const who of WHO) expect(await upgrade(people[who].token), who).toBe(101);
  expect(await upgrade(), "no session").toBe(401);
  // WP1 turns this rule into the tested may_connect gate; the handler already refuses it.
  await ok(office.post("/api/users", {
    data: { name: "Test matrix.pending", role: "OfficeStaff", phone: "", username: "matrix.pending", assigned_area_ids: [], is_active: true, initial_password: FIRST },
  }));
  expect(await upgrade((await signIn("matrix.pending", FIRST)).token), "password change pending").toBe(403);
});

test("zone-limited staff write only in their zones and workspaces, whatever they are granted", async () => {
  const builder = await account("matrix.builder", "OfficeStaff", { assigned_area_ids: [r.zone] },
    ["AccessConstruction", "ManageCrew", "ManageProjects", "ManageEquipment", "ManageSchedule", "ManageMap", "ManageWorkforce"]);
  const as = (method: string, path: string, data?: unknown) => call(builder, method, `/api${path}`, data);
  const status = async (method: string, path: string, data?: unknown) => (await as(method, path, data)).status;
  const done = async (method: string, path: string, data?: unknown) => {
    const res = await as(method, path, data);
    expect(res.status, `${method} ${path}: ${res.text}`).toBe(200);
    return res.json();
  };

  // Projects
  const personnel = { group_leader_name: "", group_leader_phone: "", site_qc_officer_name: "", site_qc_officer_phone: "", admin_coordinator_name: "", admin_coordinator_phone: "" };
  const project = (area_id: string, stream = "CapitalProject") => ({
    domain: null, area_id, stream, title: `Matrix ${stream}`, description: "", status: "Planning", target_deadline: soon(30).toISOString(), personnel,
    phases: stream === "CapitalProject" ? [{ id: null, phase_name: "Build", weight_percentage: 100 }] : [],
  });
  expect(await status("POST", "/work-items", project(r.out)), "a project in another zone").toBe(403);
  expect(await status("POST", "/work-items", project(r.zone, "RoutineMaintenance")), "upkeep without the Maintenance workspace").toBe(403);
  const job = await done("POST", "/work-items", project(r.zone));
  const phases = (await done("GET", `/work-items/${job.id}`)).phases.map((p: { id: string; phase_name: string; weight_percentage: number }) => ({ id: p.id, phase_name: p.phase_name, weight_percentage: p.weight_percentage }));
  const edit = (area_id: string) => ({ ...project(area_id), title: "Matrix job, renamed", target_deadline: job.current_target_deadline, phases });
  expect(await status("PUT", `/work-items/${job.id}`, edit(r.out)), "moving its project to another zone").toBe(403);
  await done("PUT", `/work-items/${job.id}`, edit(r.zone));

  // Equipment
  expect(await status("POST", "/assets", machine(r.out)), "equipment in another zone").toBe(403);
  const lift = await done("POST", "/assets", machine(r.zone));
  expect(await status("PUT", `/assets/${lift.id}`, machine(r.out)), "moving it out of the zones").toBe(403);
  expect(await status("PUT", `/assets/${r.backhoe}`, machine(r.backhoeArea, "Backhoe")), "equipment kept elsewhere").toBe(403);

  // Schedule: a project's item takes the project's workspace; machinery must be kept in the zones.
  expect(await status("POST", "/agenda", slot(r.zone)), "upkeep without the Maintenance workspace").toBe(403);
  expect(await status("POST", "/agenda", slot(r.zone, [r.backhoe], r.wall)), "machinery kept in another zone").toBe(403);
  await done("POST", "/agenda", slot(r.zone, [r.crane], r.wall));

  // The map: sub-zones inside their zones only; the picture is estate-wide.
  const square = (parent_id: string | null) => ({
    parent_id, name: "Matrix corner", zone_class: "Recreational", polygon_points: [{ x: 40, y: 40 }, { x: 46, y: 40 }, { x: 46, y: 46 }, { x: 40, y: 46 }],
  });
  expect(await status("POST", "/estate/areas", square(r.out)), "a sub-zone of another zone").toBe(403);
  expect(await status("POST", "/estate/areas", square(null)), "a new top-level zone").toBe(403);
  await done("POST", "/estate/areas", square(r.zone));
  expect(await status("POST", "/estate/base-maps", { version_name: "Matrix render", image_data_url: PNG }), "the map picture").toBe(403);

  // Project groups: linked to (and taken from) projects in their zones only.
  expect(await status("PUT", "/workforce/groups", { group: "Matrix crew", work_item_id: r.suite }), "a group to another zone's project").toBe(403);
  await done("PUT", "/workforce/groups", { group: "Matrix crew", work_item_id: r.wall });
  await ok(office.put("/api/workforce/groups", { data: { group: "Matrix far crew", work_item_id: r.suite } }));
  expect(await status("PUT", "/workforce/groups", { group: "Matrix far crew", work_item_id: null }), "unlinking another zone's group").toBe(403);

  // The crew save answers with this person's workspace only (HOST-434-03).
  const crew: { id: string; domain: string | null }[] = await done("POST", "/manpower/reallocate", { allocations: [{ work_item_id: r.wall, headcount: 4 }], transfers: [], reason: null });
  expect(crew.map((w) => w.id)).toContain(r.wall);
  expect(crew.map((w) => w.domain), "no Maintenance project in the reply").not.toContain("Maintenance");
});

test("a VIP granted the clinic ledger still can't open it (HOST-317-01)", async () => {
  await grant(people.vip.id, ["ManageClinic"]);
  const vip = await signIn("matrix.vip", OWN); // saving access may end the old session (WP1)
  expect((await call(vip, "GET", "/api/auth/me")).json().permissions).not.toContain("ManageClinic");
  expect((await call(vip, "GET", "/api/workforce/records/health_events")).status).toBe(403);
});
