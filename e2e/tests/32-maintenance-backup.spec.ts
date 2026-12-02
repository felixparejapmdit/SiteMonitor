/**
 * Phase 7: backup and restore drill for the maintenance records. Every
 * maintenance table travels in the encrypted package, Clear data removes it
 * with the estate, and restoring brings it back exactly (synthetic data only).
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { createCipheriv, createDecipheriv, createHash, pbkdf2Sync, randomBytes } from "node:crypto";
import { BASE_URL, expect, resetDatabase, setClinic, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const PASS = "maintenance drill passphrase";
const hexPass = (p: string) => ({ "x-backup-passphrase": Buffer.from(p, "utf8").toString("hex") });
const NIL = "00000000-0000-0000-0000-000000000000";
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600_000).toISOString();
const ymd = (days: number) => {
  const d = new Date(Date.now() + days * 86_400_000);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const ALL = ["ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents"];

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

test.beforeAll(async () => {
  resetDatabase();
  await setClinic(true); // packages need settings, workforce and clinic access
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  expect((await ctx.post("/api/settings/sample-data")).ok()).toBeTruthy();
  const users: { id: string; username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const marco = users.find((u) => u.username === "marco")!.id;
  expect((await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: ALL, revoked: [] } }] } })).ok()).toBeTruthy();
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
  await setClinic(false);
});

async function counts(request: APIRequestContext, asset: string) {
  const j = async (p: string) => (await request.get(`/api/maintenance${p}`)).json();
  const card = await j(`/assets/${asset}`);
  return {
    concerns: (await j("/concerns")).length,
    work: (await j("/work-orders")).length,
    readings: card.readings?.length ?? 0,
    limits: card.limits?.length ?? 0,
    plans: (await j("/pm/plans")).length,
    tasks: (await j(`/pm/occurrences?from=${ymd(-30)}&to=${ymd(30)}`)).length,
    incidents: (await j("/incidents")).length,
    turnovers: (await j("/turnovers")).length,
    alerts: (await j("/alerts?all=true")).length,
    // Manual weekly reports only: the scheduler may take its own reports during the run.
    snapshots: (await j("/snapshots")).filter((s: { kind: string }) => s.kind === "Weekly").length,
  };
}

test("maintenance records travel in the encrypted package, leave with Clear data and come back on restore", async ({ request }) => {
  const area = (await (await request.get("/api/users")).json()).find((u: { username: string }) => u.username === "ana").assigned_area_ids[0];
  const asset = (await (await request.get("/api/assets")).json()).assets.find((a: { is_retired: boolean }) => !a.is_retired).id;
  const workers = await (await request.get("/api/workers")).json();
  const ok = async (p: Promise<{ ok(): boolean; text(): Promise<string>; json(): Promise<any> }>) => {
    const r = await p;
    expect(r.ok(), await r.text()).toBeTruthy();
    return r.json();
  };

  const concern = await ok(request.post("/api/maintenance/concerns", { data: { area_id: area, title: "Drill: cracked tile", priority: "P3", reporter_name: "Drill" } }));
  const wo = await ok(request.post("/api/maintenance/work-orders", { data: { issue_ids: [concern.id], title: "Drill: replace tile", lead_worker_id: workers[0].id } }));
  await ok(request.post(`/api/maintenance/work-orders/${wo.row.id}/logs`, { data: { worker_id: workers[1].id, task: "Removed tile", started_at: hoursAgo(3), ended_at: hoursAgo(2) } }));
  await ok(request.put(`/api/maintenance/assets/${asset}/profile`, { data: { asset_id: asset, kind: "Genset", version: 0 } }));
  await ok(request.post(`/api/maintenance/assets/${asset}/limits`, { data: { approved_by_name: "Drill operator", limits: [{ parameter: "Fuel level", unit: "%", min: 30 }] } }));
  await ok(request.post(`/api/maintenance/assets/${asset}/readings`, { data: { taken_at: hoursAgo(1), operator_name: "Drill", values: { "Fuel level": 20 } } }));
  await ok(request.post("/api/maintenance/pm/plans", { data: { id: NIL, title: "Drill: genset test run", area_id: area, asset_id: asset, every_days: 7, window_days: 1, starts_on: ymd(0) } }));
  await ok(request.post("/api/maintenance/pm/generate", { data: { from: ymd(0), to: ymd(14) } }));
  await ok(request.post("/api/maintenance/incidents", { data: { occurred_at: hoursAgo(14), area_id: area, description: "Drill: tripped breaker", priority: "P2", reporter_name: "Drill guard" } }));
  await ok(request.post("/api/maintenance/turnovers", { data: { outgoing_name: "Night", incoming_name: "Day" } }));
  await ok(request.post("/api/maintenance/alerts/sweep"));
  await ok(request.post("/api/maintenance/snapshots", { data: { kind: "Weekly" } }));
  const before = await counts(request, asset);
  expect(Object.values(before).every((n) => n > 0), JSON.stringify(before)).toBeTruthy();

  const res = await request.post("/api/settings/backup", { headers: hexPass(PASS) });
  expect(res.ok(), await res.text()).toBeTruthy();
  const file = await res.text();
  for (const secret of ["Drill: cracked tile", "Drill: tripped breaker", "Drill operator"]) expect(file, "nothing readable in the package").not.toContain(secret);

  expect((await request.post("/api/settings/clear-data")).ok()).toBeTruthy();
  expect((await (await request.get("/api/maintenance/concerns")).json()).length).toBe(0);
  expect((await (await request.get("/api/maintenance/incidents")).json()).length).toBe(0);
  expect((await (await request.get("/api/maintenance/snapshots")).json()).filter((s: { kind: string }) => s.kind === "Weekly").length).toBe(0);

  const upload = (pass: string) => request.post("/api/settings/restore", { data: Buffer.from(file), headers: { "content-type": "application/octet-stream", ...hexPass(pass) } });
  expect((await upload("wrong")).status()).toBe(400);
  expect((await (await request.get("/api/maintenance/concerns")).json()).length, "a failed restore changes nothing").toBe(0);
  const restored = await upload(PASS);
  expect(restored.ok(), await restored.text()).toBeTruthy();
  expect(await counts(request, asset)).toEqual(before);
  const back = await (await request.get(`/api/maintenance/work-orders/${wo.row.id}`)).json();
  expect(back.logs.map((l: { task: string }) => l.task)).toEqual(["Removed tile"]);
});

// The package format (PBKDF2-HMAC-SHA256, AES-256-GCM with the tag after the ciphertext), so the
// test can turn a fresh package into one made by the previous build.
type Envelope = { salt: string; iv: string; iterations: number; data: string };
const openPackage = (env: Envelope, pass: string) => {
  const key = pbkdf2Sync(pass, Buffer.from(env.salt, "base64"), env.iterations, 32, "sha256");
  const data = Buffer.from(env.data, "base64");
  const d = createDecipheriv("aes-256-gcm", key, Buffer.from(env.iv, "base64"));
  d.setAuthTag(data.subarray(data.length - 16));
  return JSON.parse(Buffer.concat([d.update(data.subarray(0, data.length - 16)), d.final()]).toString("utf8"));
};
const sealPackage = (pkg: unknown, pass: string) => {
  const plain = Buffer.from(JSON.stringify(pkg), "utf8");
  const [salt, iv, iterations] = [randomBytes(16), randomBytes(12), 1_000];
  const c = createCipheriv("aes-256-gcm", pbkdf2Sync(pass, salt, iterations, 32, "sha256"), iv);
  const data = Buffer.concat([c.update(plain), c.final(), c.getAuthTag()]);
  return {
    _isAgwcEncrypted: true, format: "agwcz", version: 1, algo: "AES-GCM", kdf: "PBKDF2-HMAC-SHA256", iterations,
    salt: salt.toString("base64"), iv: iv.toString("base64"), sha256: createHash("sha256").update(plain).digest("hex"), data: data.toString("base64"),
  };
};
// Columns added by 000018: a package from the previous build has none of them.
const ADDED_IN_000018: Record<string, string[]> = {
  maint_concern_details: ["related_f01_serial", "reviewer_name", "disposition", "disposition_reason"],
  maint_inspections: ["encoders"],
  maint_work_orders: ["completion_results"],
  maint_pm_occurrences: ["tasks", "exceptions", "verified_by_name"],
  maint_alerts: ["snoozed_by"],
  maint_report_snapshots: ["revision", "revision_reason", "period_end", "confidentiality", "approved_by", "approved_at"],
};

test("a package taken before the upgrade (000017) restores into this build", async ({ request }) => {
  const asset = (await (await request.get("/api/assets")).json()).assets.find((a: { is_retired: boolean }) => !a.is_retired).id;
  const before = await counts(request, asset);
  const res = await request.post("/api/settings/backup", { headers: hexPass(PASS) });
  expect(res.ok(), await res.text()).toBeTruthy();
  const pkg = openPackage(await res.json(), PASS);
  pkg.schema = "m20261208_000017_alerts_snapshots";
  delete pkg.tables.maint_consolidations;
  for (const [table, columns] of Object.entries(ADDED_IN_000018)) {
    for (const r of pkg.tables[table] ?? []) for (const c of columns) delete r[c];
  }
  for (const t of ["maint_concern_details", "maint_work_orders", "maint_pm_occurrences", "maint_report_snapshots"]) {
    expect(pkg.tables[t]?.length ?? 0, `${t} has rows, so its new required columns are exercised`).toBeGreaterThan(0);
  }

  const restored = await request.post("/api/settings/restore", {
    data: Buffer.from(JSON.stringify(sealPackage(pkg, PASS))),
    headers: { "content-type": "application/octet-stream", ...hexPass(PASS) },
  });
  expect(restored.ok(), await restored.text()).toBeTruthy();
  expect(await counts(request, asset)).toEqual(before);
  const weekly = (await (await request.get("/api/maintenance/snapshots")).json()).filter((s: { kind: string }) => s.kind === "Weekly");
  expect(weekly.every((s: { revision: number; confidentiality: string }) => s.revision === 1 && s.confidentiality === "Internal: maintenance office only"), "the new columns took their defaults").toBe(true);
});
