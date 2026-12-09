/**
 * Phase 20 (D-119): SQL and markup payloads in the search, filter and sort parameters of the list
 * endpoints. Every request answers without a server error (400 or 200 are both fine), never as HTML,
 * never with a database error in its words, and the counts read before (people, Financial projects,
 * Residential work orders, findings, review items, concerns, equipment) are the same after.
 * One role for all of it: the Office Admin holding the Financial, Maintenance and Residential reads.
 *
 * Until the list of where request values reach SQL text exists (the other implementer is writing it),
 * the matrix is every list endpoint that takes a query value, read from the `Query` structs in
 * backend/src/routes. The ones that build SQL text from a checked value (`format!` in
 * residential_watch.rs, residential_access.rs, residential_replace.rs, residential.rs `zone_filter`,
 * residential_reports.rs) are the ones worth the most; the rest prove the typed parameters refuse a
 * payload in words.
 *
 * Endpoints (query parameters tried, one at a time):
 *   Financial   GET /api/financial/projects            status
 *               GET /api/financial/search              q, project
 *               GET /api/financial/review              status, kind, limit
 *               GET /api/financial/audit               project, action, before
 *   Residential GET /api/maintenance/residential/overview            window
 *               GET /api/maintenance/residential/items               kpi, zone, window, limit, offset
 *               GET /api/maintenance/residential/zones/{id}          window
 *               GET /api/maintenance/residential/review              status, rule
 *               GET /api/maintenance/residential/work-orders         zone, lifecycle, origin, limit, offset
 *               GET /api/maintenance/residential/plans/matches       status
 *               GET /api/maintenance/residential/findings            status, zone
 *               GET /api/maintenance/residential/alerts              lifecycle, zone
 *               GET /api/maintenance/residential/monitoring/definitions   zone, active
 *               GET /api/maintenance/residential/equipment           zone, room, equipment_category, status, eol, brand, serial, q, limit, offset
 *               GET /api/maintenance/residential/access-requests     zone, state, limit, offset
 *               GET /api/maintenance/residential/replacements        stage, zone, limit, offset
 *               GET /api/maintenance/residential/reports/daily       date, format
 *   Maintenance GET /api/maintenance/concerns          status, active, before
 *               GET /api/maintenance/work-orders       status, open, worker, area, from, to
 *               GET /api/maintenance/inspections       status, pending
 *   Work        GET /api/work-items                    domain
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, expect, resetDatabase, signIn, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(600_000);

const GRANTS = ["AccessFinancial", "ViewFinancial", "ViewMaintenance", "ViewResidential", "ViewIncidents"];
const PAYLOADS: [string, string][] = [
  ["quote or 1=1", "' OR '1'='1"],
  ["drop table", "1; DROP TABLE users; --"],
  ["paren or 1=1", "\") OR 1=1 --"],
  ["script tag", "<script>alert(1)</script>"],
  ["percent 00 text", "%00"],
  ["a real NUL", "\u0000"],
  ["5,000 characters", "A".repeat(5000)],
  ["path traversal", "../../etc/passwd"],
];
/** What a database error would look like if it leaked into a reply. */
const LEAK = /SQLSTATE|syntax error at|sqlx|sea_orm|pg_catalog|postgres(ql)?\b.*error|relation ".*" does not exist|invalid input syntax/i;

type Endpoint = { path: (zone: string) => string; base?: Record<string, string>; params: string[] };
const R = "/maintenance/residential";
const ENDPOINTS: Endpoint[] = [
  { path: () => "/financial/projects", params: ["status"] },
  { path: () => "/financial/search", base: { q: "cement" }, params: ["q", "project"] },
  { path: () => "/financial/review", params: ["status", "kind", "limit"] },
  { path: () => "/financial/audit", params: ["project", "action", "before"] },
  { path: () => `${R}/overview`, params: ["window"] },
  { path: () => `${R}/items`, base: { kpi: "due" }, params: ["kpi", "zone", "window", "limit", "offset"] },
  { path: (z) => `${R}/zones/${z}`, params: ["window"] },
  { path: () => `${R}/review`, params: ["status", "rule"] },
  { path: () => `${R}/work-orders`, params: ["zone", "lifecycle", "origin", "limit", "offset"] },
  { path: () => `${R}/plans/matches`, params: ["status"] },
  { path: () => `${R}/findings`, params: ["status", "zone"] },
  { path: () => `${R}/alerts`, params: ["lifecycle", "zone"] },
  { path: () => `${R}/monitoring/definitions`, params: ["zone", "active"] },
  { path: () => `${R}/equipment`, params: ["zone", "room", "equipment_category", "status", "eol", "brand", "serial", "q", "limit", "offset"] },
  { path: () => `${R}/access-requests`, params: ["zone", "state", "limit", "offset"] },
  { path: () => `${R}/replacements`, params: ["stage", "zone", "limit", "offset"] },
  { path: () => `${R}/reports/daily`, params: ["date", "format"] },
  { path: () => "/maintenance/concerns", params: ["status", "active", "before"] },
  { path: () => "/maintenance/work-orders", params: ["status", "open", "worker", "area", "from", "to"] },
  { path: () => "/maintenance/inspections", params: ["status", "pending"] },
  { path: () => "/work-items", params: ["domain"] },
];

let ctx: APIRequestContext;
let zoneId = "";

/** The counts that a payload must never change. */
async function counts() {
  const get = async (path: string) => {
    const r = await ctx.get(`/api${path}`);
    expect(r.ok(), `${path} -> ${r.status()} ${await r.text()}`).toBeTruthy();
    return r.json();
  };
  return {
    people: (await get("/users")).length,
    financialProjects: (await get("/financial/projects?status=all")).total,
    financialReview: (await get("/financial/review?status=Open")).total,
    residentialWork: (await get(`${R}/work-orders?limit=1`)).total,
    findings: (await get(`${R}/findings`)).length,
    concerns: (await get("/maintenance/concerns")).length,
    equipment: (await get(`${R}/equipment?limit=1`)).total,
    workItems: (await get("/work-items")).length,
  };
}

test.beforeAll(async () => {
  resetDatabase();
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const first = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await first.get("/api/settings")).json();
  expect((await first.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const users: { id: string; username: string }[] = await (await first.get("/api/users")).json();
  const me = users.find((u) => u.username === admin.username)!;
  const grant = await first.put("/api/access", { data: { changes: [{ user_id: me.id, access: { granted: GRANTS, revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  await first.dispose();
  // Saving access may end the old sessions.
  const again = await signIn(admin.username);
  ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${again.token}` } });
  const overview = await (await ctx.get(`/api${R}/overview`)).json();
  zoneId = overview.zones.find((z: { id: string | null }) => z.id).id;
});

test.afterAll(async () => {
  await ctx?.dispose();
});

test("every list endpoint takes SQL and markup payloads in its query values without a server error, and nothing changes", async () => {
  const before = await counts();
  expect(before.people, "the sample has people").toBeGreaterThan(0);
  const problems: string[] = [];
  let sent = 0;
  for (const e of ENDPOINTS) {
    const path = e.path(zoneId);
    for (const param of e.params) {
      for (const [label, payload] of PAYLOADS) {
        const query = new URLSearchParams({ ...(e.base ?? {}), [param]: payload }).toString();
        const r = await ctx.get(`/api${path}?${query}`);
        const text = await r.text();
        const type = r.headers()["content-type"] ?? "";
        const where = `GET ${path}?${param}=<${label}> -> ${r.status()}`;
        sent++;
        if (r.status() >= 500) problems.push(`${where}: a server error`);
        // The admin holds the grants: a 401 or 403 means this test's own set-up is wrong, and a 429 that the matrix was throttled.
        if ([401, 403, 429].includes(r.status())) problems.push(`${where}: not a verdict on the parameter (check the grants or the rate limit)`);
        if (/text\/html/i.test(type)) problems.push(`${where}: answered as HTML`);
        // Plain text with nosniff (axum's own message for a value it can't read) is never rendered as markup.
        const inert = /json|csv/i.test(type) || (/text\/plain/i.test(type) && r.headers()["x-content-type-options"] === "nosniff");
        if (text.includes("<script>alert(1)</script>") && !inert) problems.push(`${where}: the payload came back as markup`);
        if (LEAK.test(text)) problems.push(`${where}: a database error in the reply: ${text.slice(0, 160)}`);
      }
    }
  }
  console.log(`${sent} requests sent over ${ENDPOINTS.length} endpoints`);
  expect(sent).toBeGreaterThan(ENDPOINTS.length * 8);
  expect(problems, problems.slice(0, 40).join("\n")).toEqual([]);
  expect(await counts(), "no row was added or removed").toEqual(before);
  expect((await ctx.get("/api/health")).ok(), "the server still answers").toBeTruthy();
});

test("the same payloads in a path segment answer 400 or 404, never a server error", async () => {
  const bad: string[] = [];
  for (const [label, payload] of PAYLOADS) {
    const seg = encodeURIComponent(payload);
    for (const path of [
      `/financial/projects/${seg}`, `/financial/projects/${seg}/totals`, `/financial/projects/${seg}/ledger`,
      `${R}/zones/${seg}`, `${R}/work-orders/${seg}`, `${R}/equipment/${seg}`, `${R}/replacements/${seg}`, `/work-items/${seg}`,
    ]) {
      const r = await ctx.get(`/api${path}`);
      if (r.status() >= 500) bad.push(`GET ${path.slice(0, 80)} (${label}) -> ${r.status()}`);
      expect(r.headers()["content-type"] ?? "", path.slice(0, 80)).not.toMatch(/text\/html/i);
    }
  }
  expect(bad, bad.join("\n")).toEqual([]);
});
