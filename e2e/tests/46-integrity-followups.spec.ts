/**
 * Integration plan follow-ups (WP6): the rules around a project's "before"
 * photo, write replies kept sealed at rest, and database packages kept from
 * zone-limited roles. Synthetic data only, on the sample estate.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, User, auditData, expect, pngBuffer, resetDatabase, signIn, test, userFor, workItemByTitle } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(180_000);

const FIRST = "first-password-2026";
const OWN = "follow-ups own passphrase 2026";
const PASS = "follow-ups drill passphrase";
const hexPass = (p: string) => ({ "x-backup-passphrase": Buffer.from(p, "utf8").toString("hex") });
const photo = () => `data:image/png;base64,${pngBuffer(64, 36).toString("base64")}`;

test.beforeAll(async () => {
  resetDatabase();
});

/** The API as `u`, on its own connection (another phone). */
const as = (u: User) => pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });

/** A second Site Monitor working Jun's zones, signed in with their own password. */
async function teammate(request: APIRequestContext, jun: User): Promise<User> {
  const made = await request.post("/api/users", {
    data: { name: "Test Teammate", role: "SiteMonitor", phone: "", username: "followups.mate", assigned_area_ids: jun.assigned_area_ids, is_active: true, initial_password: FIRST },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const first = await as(await signIn("followups.mate", FIRST));
  const changed = await first.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } });
  expect(changed.ok(), await changed.text()).toBeTruthy();
  await first.dispose();
  return signIn("followups.mate", OWN);
}

test("a project's first photo becomes its before photo; only its taker or the office removes it", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const mate = await teammate(request, jun);
  const title = "Swimming Pool Cleanup"; // in Jun's zones, no before photo in the sample
  const pool = await workItemByTitle(request, title);
  const before = async () => (await workItemByTitle(request, title)).before_photo_url;
  expect(await before()).toBeNull();
  const [junApi, mateApi] = [await as(jun), await as(mate)];
  const upload = async (caption: string) => {
    const r = await junApi.post("/api/photos", { data: { work_item_id: pool.id, caption, image_data_url: photo() } });
    expect(r.ok(), await r.text()).toBeTruthy();
    return (await r.json()) as { id: string; image_url: string };
  };

  const a = await upload("First look");
  expect(await before()).toBe(a.image_url);
  const b = await upload("Second look");
  expect(await before(), "a later photo leaves the before photo alone").toBe(a.image_url);

  const refused = await mateApi.delete(`/api/photos/${a.id}`);
  expect(refused.status(), await refused.text()).toBe(403);
  expect(await before()).toBe(a.image_url);

  const byOffice = await request.delete(`/api/photos/${a.id}`);
  expect(byOffice.status(), await byOffice.text()).toBe(204);
  expect(await before(), "removing the before photo clears it").toBeNull();

  const c = await upload("Fresh before");
  expect(await before()).toBe(c.image_url);
  const byTaker = await junApi.delete(`/api/photos/${c.id}`);
  expect(byTaker.status(), await byTaker.text()).toBe(204);
  expect(await before()).toBeNull();
  expect((await junApi.delete(`/api/photos/${b.id}`)).status()).toBe(204);
  await junApi.dispose();
  await mateApi.dispose();
});

test("a write's kept reply is sealed at rest and still replays", async ({ request }) => {
  const jun = await userFor(request, "SiteMonitor", "Jun");
  const pool = await workItemByTitle(request, "Swimming Pool Cleanup");
  const headers = { authorization: `Bearer ${jun.token}`, "x-idempotency-key": "spec46-sealed-reply" };
  const data = { work_item_id: pool.id, caption: "Keyed upload", image_data_url: photo() };
  const first = await request.post("/api/photos", { headers, data });
  expect(first.ok(), await first.text()).toBeTruthy();
  const again = await request.post("/api/photos", { headers, data });
  expect(again.ok(), await again.text()).toBeTruthy();
  expect(again.headers()["x-idempotent-replay"]).toBe("1");
  expect((await again.json()).id).toBe((await first.json()).id);
  const counts = auditData();
  expect(counts.replies).toBeGreaterThan(0);
  expect([counts.replies_plain, counts.profile_requests_plain]).toEqual([0, 0]);
});

test("zone-limited roles never handle database packages, whatever they were granted", async ({ request }) => {
  const id = (await userFor(request, "SiteMonitor", "Jun")).id;
  const grant = (granted: string[]) => request.put("/api/access", { data: { changes: [{ user_id: id, access: { granted, revoked: [] } }] } });
  const saved = await grant(["ManageSettings", "BackupWorkforce"]);
  expect(saved.ok(), await saved.text()).toBeTruthy();
  try {
    const jun = await userFor(request, "SiteMonitor", "Jun");
    expect(jun.permissions, "the grant took effect").toEqual(expect.arrayContaining(["ManageSettings", "BackupWorkforce"]));
    const junApi = await as(jun);
    const made = await junApi.post("/api/settings/backup", { headers: hexPass(PASS) });
    expect(made.status(), await made.text()).toBe(403);
    const file = await (await request.post("/api/settings/backup", { headers: hexPass(PASS) })).text();
    const restored = await junApi.post("/api/settings/restore", {
      data: Buffer.from(file),
      headers: { "content-type": "application/octet-stream", ...hexPass(PASS), ...CONFIRM.restore },
    });
    expect(restored.status(), await restored.text()).toBe(403);
    await junApi.dispose();
  } finally {
    await grant([]);
  }
});
