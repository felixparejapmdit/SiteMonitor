/**
 * Integration plan, Phase 02: integrity and security fixes found by the host
 * audit. Each test here failed before its fix.
 */
import { CONFIRM, api, expect, openPackage, pngBuffer, resetDatabase, sealPackage, setClinic, test, userFor, workItemByTitle } from "./helpers";

test.describe.configure({ mode: "serial" });

test.setTimeout(180_000);

const PASS = "phase 02 drill passphrase";
const hexPass = (p: string) => ({ "x-backup-passphrase": Buffer.from(p, "utf8").toString("hex") });

test.beforeAll(async () => {
  resetDatabase();
  await setClinic(true); // packages carry the clinic too
});

test.afterAll(async () => setClinic(false));

// Sample estate: Jun works in Grand Garden, the Multi-Purpose Hall and the Outdoor Pool;
// Master Suite Refit is in Main Residence 1 (Ana's zone).

test("a breakdown report can't delay or halt a project outside the reporter's zones", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const outside = await workItemByTitle(request, "Master Suite Refit");
  const pump = (await (await request.get("/api/assets")).json()).assets.find((a: { name: string }) => a.name === "Pool Pump");
  const res = await api(request, jun).post(`/assets/${pump.id}/report-issue`, {
    health: "BrokenDown", impact: "FullWorkStoppage", note: "Seal failed.", repair_eta: null, work_item_id: outside.id, days_delayed: 3,
  });
  expect(res.status()).toBe(403);
  const after = await workItemByTitle(request, "Master Suite Refit");
  expect(after.status).toBe(outside.status);
  expect(after.current_target_deadline).toBe(outside.current_target_deadline);
});

test("a field report can't be moved to a project outside the reporter's zones", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const mine = await workItemByTitle(request, "Retaining Wall Leveling");
  const outside = await workItemByTitle(request, "Master Suite Refit");
  const report = { category: "DesignDecision", urgency: "Standard", title: "Stone batch varies", issue_description: "Two colours.", mitigation_action_taken: "Paused.", photo_data_url: null };
  const draft = await (await api(request, jun).post("/decisions", { ...report, work_item_id: mine.id })).json();
  const moved = await api(request, jun).put(`/decisions/${draft.id}`, { ...report, work_item_id: outside.id, remove_photo: false });
  expect(moved.status()).toBe(403);
});

test("a field report needs the project's workspace, not just its zone", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const save = await request.put("/api/access", { data: { changes: [{ user_id: jun.id, access: { granted: [], revoked: ["AccessMaintenance"] } }] } });
  expect(save.ok(), await save.text()).toBeTruthy();
  try {
    const pool = await workItemByTitle(request, "Swimming Pool Cleanup"); // Maintenance, in Jun's zone
    const res = await api(request, jun).post("/decisions", {
      work_item_id: pool.id, category: "EquipmentBreakdown", urgency: "Standard", title: "Filter", issue_description: "Clogged.", mitigation_action_taken: "", photo_data_url: null,
    });
    expect(res.status()).toBe(404);
  } finally {
    await request.put("/api/access", { data: { changes: [{ user_id: jun.id, access: { granted: [], revoked: [] } }] } });
  }
});

test("a write replayed with the same key is saved once (offline queue after a timeout)", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const mine = await workItemByTitle(request, "Retaining Wall Leveling");
  const body = { work_item_id: mine.id, category: "MaterialDelay", urgency: "Standard", title: "Cement delivery late", issue_description: "Truck delayed.", mitigation_action_taken: "", photo_data_url: null };
  const headers = { authorization: `Bearer ${jun.token}`, "x-idempotency-key": "spec38-replay-1" };
  const first = await request.post("/api/decisions", { headers, data: body });
  const again = await request.post("/api/decisions", { headers, data: body });
  expect(first.ok(), await first.text()).toBeTruthy();
  expect(again.ok(), await again.text()).toBeTruthy();
  expect((await again.json()).id).toBe((await first.json()).id);
  const all = await (await request.get("/api/decisions")).json();
  expect(all.filter((d: { title: string }) => d.title === "Cement delivery late")).toHaveLength(1);
  // The key belongs to that change: reusing it for another is refused.
  const misuse = await request.put(`/api/decisions/${(await first.json()).id}`, { headers, data: { ...body, remove_photo: false } });
  expect(misuse.status()).toBe(400);
});

test("a schedule item can't be linked to a project outside the person's zones", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const outside = await workItemByTitle(request, "Master Suite Refit");
  const start = new Date(Date.now() + 3 * 86_400_000);
  const item = {
    area_id: jun.assigned_area_ids[0], work_item_id: null, title: "Hedge trimming", description: "", event_type: "RoutineMaintenance",
    intrusion_level: "Silent", start_time: start.toISOString(), end_time: new Date(start.getTime() + 3_600_000).toISOString(), asset_ids: [],
  };
  const created = await api(request, jun).post("/agenda", item);
  expect(created.ok(), await created.text()).toBeTruthy();
  const id = (await created.json()).id;
  const linked = await api(request, jun).put(`/agenda/${id}`, { ...item, work_item_id: outside.id });
  expect(linked.status()).toBe(403);
});

test("a damaged package changes nothing: records and uploaded files stay as they were", async ({ request }) => {
  // An uploaded file, so there is something to lose.
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const wall = await workItemByTitle(request, "Retaining Wall Leveling");
  const photo = `data:image/png;base64,${pngBuffer(40, 30).toString("base64")}`;
  const filed = await api(request, jun).post("/decisions", {
    work_item_id: wall.id, category: "DesignDecision", urgency: "Standard", title: "Photo to keep", issue_description: "Crack.", mitigation_action_taken: "", photo_data_url: photo,
  });
  expect(filed.ok(), await filed.text()).toBeTruthy();
  const backup = async () => openPackage(await (await request.post("/api/settings/backup", { headers: hexPass(PASS) })).json(), PASS);
  const pkg = await backup();
  const files = Object.keys(pkg.uploads).sort();
  expect(files.length).toBeGreaterThan(0);

  pkg.tables.work_items.find((w: { title: string }) => w.title === "Master Suite Refit").title = "Changed by the package";
  pkg.uploads["photos/damaged.jpg"] = "%%% not base64 %%%";
  const res = await request.post("/api/settings/restore", {
    data: Buffer.from(JSON.stringify(sealPackage(pkg, PASS))),
    headers: { "content-type": "application/octet-stream", ...hexPass(PASS), ...CONFIRM.restore },
  });
  expect(res.status()).toBe(400);
  const titles = (await (await request.get("/api/work-items")).json()).map((w: { title: string }) => w.title);
  expect(titles).toContain("Master Suite Refit");
  expect(titles).not.toContain("Changed by the package");
  expect(Object.keys((await backup()).uploads).sort()).toEqual(files);
});

test("a sealed package whose records break a rule changes nothing: records and files stay", async ({ request }) => {
  const backup = async () => openPackage(await (await request.post("/api/settings/backup", { headers: hexPass(PASS) })).json(), PASS);
  const titles = async () => (await (await request.get("/api/work-items")).json()).map((w: { title: string }) => w.title).sort();
  const workers = async () => (await (await request.get("/api/workers")).json()).length;
  const pkg = await backup();
  const [files, titlesBefore, workersBefore] = [Object.keys(pkg.uploads).sort(), await titles(), await workers()];

  // Every file decodes; one record holds a status the database refuses (its CHECK), beside changes that must not land.
  pkg.tables.work_items.find((w: { title: string }) => w.title === "Retaining Wall Leveling").status = "NotAVariant";
  pkg.tables.work_items.find((w: { title: string }) => w.title === "Master Suite Refit").title = "Changed by the package";
  pkg.uploads["photos/extra-from-package.png"] = pngBuffer(20, 20).toString("base64");
  const res = await request.post("/api/settings/restore", {
    data: Buffer.from(JSON.stringify(sealPackage(pkg, PASS))),
    headers: { "content-type": "application/octet-stream", ...hexPass(PASS), ...CONFIRM.restore },
  });
  expect(res.status()).toBe(400);
  expect(await res.text()).toContain("refuses");
  expect(await titles()).toEqual(titlesBefore);
  expect(await workers()).toBe(workersBefore);
  expect(Object.keys((await backup()).uploads).sort()).toEqual(files);
});

test("Clear data, Load sample data and restore refuse without their confirmation, and change nothing", async ({ request }) => {
  const titles = async () => (await (await request.get("/api/work-items")).json()).map((w: { title: string }) => w.title).sort();
  const before = await titles();
  for (const path of ["/api/settings/clear-data", "/api/settings/sample-data"]) {
    expect((await request.post(path)).status(), `${path}, no body`).toBe(400);
    expect((await request.post(path, { data: { confirm: "yes" } })).status(), `${path}, wrong word`).toBe(400);
  }
  expect((await request.post("/api/settings/clear-data", { data: CONFIRM.sampleData })).status(), "the other action's word").toBe(400);
  const file = await (await request.post("/api/settings/backup", { headers: hexPass(PASS) })).text();
  const unconfirmed = await request.post("/api/settings/restore", { data: Buffer.from(file), headers: { "content-type": "application/octet-stream", ...hexPass(PASS) } });
  expect(unconfirmed.status()).toBe(400);
  expect(await unconfirmed.text()).toContain("x-confirm");
  expect(await titles()).toEqual(before);
});

test("downloading or restoring a package and loading the sample estate are in the access log", async ({ request }) => {
  const latest = async () => (await (await request.get("/api/access")).json()).audit[0].summary;
  const res = await request.post("/api/settings/backup", { headers: hexPass(PASS) });
  expect(res.ok(), await res.text()).toBeTruthy();
  expect(await latest()).toBe("Downloaded a database package");
  const restored = await request.post("/api/settings/restore", {
    data: Buffer.from(await res.text()),
    headers: { "content-type": "application/octet-stream", ...hexPass(PASS), ...CONFIRM.restore },
  });
  expect(restored.ok(), await restored.text()).toBeTruthy();
  expect(await latest()).toBe("Restored a database package");
  expect((await request.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).status()).toBe(204);
  expect(await latest()).toBe("Replaced the estate with the sample estate");
});

// Keep last: it empties the estate.
test("Clear data keeps the workforce snapshots, takes one first, and is in the access log", async ({ request }) => {
  const before = await (await request.get("/api/workforce/snapshots")).json();
  expect((await request.post("/api/settings/clear-data", { data: CONFIRM.clearData })).status()).toBe(204);
  const after = await (await request.get("/api/workforce/snapshots")).json();
  expect(after.length).toBe(before.length + 1);
  expect(after[0].reason).toBe("before Clear data");
  const { audit } = await (await request.get("/api/access")).json();
  expect(audit[0].summary).toContain("Cleared the estate data");
});
