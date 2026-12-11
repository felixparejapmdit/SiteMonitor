import { execFileSync } from "node:child_process";
import { createCipheriv, createDecipheriv, createHash, pbkdf2Sync, randomBytes } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { isAbsolute, join, resolve } from "node:path";
import { APIRequestContext, Page, expect, request as pwRequest, test as base } from "@playwright/test";

export { expect };

const ROOT = join(__dirname, "..", "..");

/** The test build of the backend (resets and audits), never a running installation's `target/release`. */
export const TEST_BACKEND =
  process.env.SITEMONITOR_TEST_BACKEND ??
  join(resolve(ROOT, process.env.CARGO_TARGET_DIR ?? "target"), "release", process.platform === "win32" ? "backend.exe" : "backend");

/** Drops and re-seeds the database so every spec starts from the same estate. */
export function resetDatabase() {
  const exe = TEST_BACKEND;
  if (existsSync(exe)) {
    // The suite works on the sample estate (a fresh install starts empty).
    execFileSync(exe, ["reset-sample"], { cwd: ROOT, stdio: "pipe" });
  } else {
    execFileSync("cargo", ["run", "-p", "backend", "--release", "--", "reset-sample"], { cwd: ROOT, stdio: "pipe" });
  }
}

export type Role = "VipClient" | "OfficeAdmin" | "SiteMonitor" | "OfficeStaff" | "Maytungkulin";

export interface User {
  id: string;
  name: string;
  username: string;
  role: Role;
  assigned_area_ids: string[];
  permissions: string[];
  /** Session token for API calls as this person (Authorization: Bearer). */
  token: string;
}

export const BASE_URL = `http://localhost:${process.env.SITEMONITOR_PORT ?? 8737}`;
/** Password of the seeded demo accounts (server runs with SITEMONITOR_DEMO=1). */
export const DEMO_PASSWORD = "SiteMonitor-demo";

interface DemoAccount {
  name: string;
  role: Role;
  username: string;
}

async function demoAccount(role: Role, firstName?: string): Promise<DemoAccount> {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL });
  const res = await ctx.get("/api/auth/options");
  const opts = await res.json();
  await ctx.dispose();
  const a = (opts.demo_accounts as DemoAccount[]).find((x) => x.role === role && (!firstName || x.name.startsWith(firstName)));
  if (!a) throw new Error(`no ${role} demo account (is the server running with SITEMONITOR_DEMO=1?)`);
  return a;
}

/** Signs in on a separate connection and returns the person with a session token. */
export async function signIn(username: string, password = DEMO_PASSWORD): Promise<User> {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL });
  const res = await ctx.post("/api/auth/login", { data: { username, password } });
  expect(res.ok(), `sign-in as ${username} → ${res.status()} ${await res.text()}`).toBeTruthy();
  const body = await res.json();
  await ctx.dispose();
  return { ...body.user, token: body.token };
}

export async function userFor(_request: APIRequestContext, role: Role, firstName?: string): Promise<User> {
  return signIn((await demoAccount(role, firstName)).username);
}

/** Signs a browser page in (sets the HttpOnly session cookie for its context). */
export async function signInPage(page: Page, role: Role, firstName?: string) {
  const a = await demoAccount(role, firstName);
  const res = await page.request.post("/api/auth/login", { data: { username: a.username, password: DEMO_PASSWORD } });
  expect(res.ok(), `sign-in as ${a.username} → ${res.status()}`).toBeTruthy();
  const body = await res.json();
  return { ...body.user, token: body.token } as User;
}

/** Opens the app signed in as the given role. */
export async function openAs(page: Page, role: Role, path = "/", firstName?: string) {
  const u = await signInPage(page, role, firstName);
  await page.goto(path);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.locator("main")).toBeVisible();
  return u;
}

/**
 * `request` and `page` start signed in as the Office Admin so read-only API
 * calls work; `openAs` / `api(request, user)` act as someone else.
 */
export const test = base.extend({
  request: async ({ playwright, baseURL }, use) => {
    const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
    const ctx = await playwright.request.newContext({ baseURL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
    await use(ctx);
    await ctx.dispose();
  },
  page: async ({ page }, use) => {
    await signInPage(page, "OfficeAdmin");
    await use(page);
  },
});

/** Authenticated API helper acting as `user`. */
export function api(request: APIRequestContext, user: User) {
  const headers = { authorization: `Bearer ${user.token}` };
  return {
    get: async (path: string) => {
      const r = await request.get(`/api${path}`, { headers });
      expect(r.ok(), `${path} → ${r.status()} ${await r.text()}`).toBeTruthy();
      return r.json();
    },
    post: (path: string, data: unknown = {}) => request.post(`/api${path}`, { headers, data }),
    put: (path: string, data: unknown = {}) => request.put(`/api${path}`, { headers, data }),
  };
}

/**
 * What the server needs before it replaces data: Clear data and Load sample
 * data name themselves in the body, a restore in a header. Without it: 400,
 * and nothing changes.
 */
export const CONFIRM = {
  clearData: { confirm: "clear-data" },
  sampleData: { confirm: "sample-data" },
  restore: { "x-confirm": "restore" },
} as const;

export async function workItemByTitle(request: APIRequestContext, title: string) {
  const items = await (await request.get("/api/work-items")).json();
  const w = items.find((x: { title: string }) => x.title === title);
  if (!w) throw new Error(`work item ${title} not found`);
  return w;
}

/** A small 4:3 PNG (red with a blue band) for the 16:9 cropper tests. */
export function pngBuffer(width = 800, height = 600): Buffer {
  // Minimal uncompressed PNG encoder (zlib "stored" blocks).
  const zlib = require("node:zlib");
  const row = Buffer.alloc(1 + width * 3);
  const raw = Buffer.alloc((1 + width * 3) * height);
  for (let y = 0; y < height; y++) {
    row[0] = 0;
    for (let x = 0; x < width; x++) {
      const band = y > height * 0.4 && y < height * 0.6;
      row[1 + x * 3] = band ? 40 : 200;
      row[2 + x * 3] = band ? 90 : 60;
      row[3 + x * 3] = band ? 200 : 50;
    }
    row.copy(raw, y * row.length);
  }
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (buf: Buffer) => {
    let c = 0xffffffff;
    for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const c = Buffer.alloc(4);
    c.writeUInt32BE(crc(td));
    return Buffer.concat([len, td, c]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

export const toast = (page: Page) => page.getByTestId("toast");

/**
 * Counts personnel data readable in the database without the key (`backend
 * audit-data`): workers, workforce records and snapshots, profile change
 * requests, and kept write replies (`replies` counts those with a body).
 */
export function auditData(): {
  workers: number; workers_plain: number; records: number; records_plain: number; snapshots_plain: number;
  profile_requests: number; profile_requests_plain: number; replies: number; replies_plain: number;
} {
  const exe = TEST_BACKEND;
  const out = existsSync(exe)
    ? execFileSync(exe, ["audit-data"], { cwd: ROOT, encoding: "utf8" })
    : execFileSync("cargo", ["run", "-q", "-p", "backend", "--release", "--", "audit-data"], { cwd: ROOT, encoding: "utf8" });
  const line = out.trim().split("\n").reverse().find((l) => l.trim().startsWith("{"));
  return JSON.parse(line!);
}

/** Switches the Clinic module (off by default) on or off, as the Office Admin. */
export async function setClinic(on: boolean) {
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await ctx.get("/api/settings")).json();
  const res = await ctx.put("/api/settings", { data: { ...settings, clinic_enabled: on } });
  if (!res.ok()) throw new Error(`could not switch the clinic module: ${await res.text()}`);
  await ctx.dispose();
}

/** A fresh install (`backend reset`): empty estate and workforce, and no accounts until first-time setup. */
export function resetDatabaseEmpty() {
  const exe = TEST_BACKEND;
  execFileSync(existsSync(exe) ? exe : "cargo", existsSync(exe) ? ["reset"] : ["run", "-p", "backend", "--release", "--", "reset"], { cwd: ROOT, stdio: "pipe" });
}

/**
 * The one-time setup code a fresh install wrote beside its uploads folder
 * (`data/setup-code.txt` by default; follows UPLOAD_DIR like the server).
 */
export async function setupCode(): Promise<string> {
  // Asking for the sign-in options makes a waiting server write a code if it has none.
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL });
  const options = await (await ctx.get("/api/auth/options")).json();
  await ctx.dispose();
  if (!options.setup_needed) throw new Error("first-time setup isn't waiting");
  const uploads = process.env.UPLOAD_DIR ?? join("data", "uploads");
  const file = join(isAbsolute(uploads) ? uploads : join(ROOT, uploads), "..", "setup-code.txt");
  return readFileSync(file, "utf8").trim().split(/\r?\n/).pop()!.trim();
}

export const SETUP_PASSWORD = "first admin passphrase 2026";

/** Completes first-time setup over the API; returns the new, signed-in Office Admin. */
export async function completeSetup(username = "first.admin", name = "First Administrator"): Promise<User> {
  const code = await setupCode();
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL });
  const res = await ctx.post("/api/setup", { data: { code, name, username, password: SETUP_PASSWORD } });
  expect(res.ok(), `first-time setup → ${res.status()} ${await res.text()}`).toBeTruthy();
  const body = await res.json();
  await ctx.dispose();
  return { ...body.user, token: body.token };
}

/** The .agwcz envelope of an encrypted database package. */
type Envelope = { salt: string; iv: string; iterations: number; data: string };
export const openPackage = (env: Envelope, pass: string) => {
  const key = pbkdf2Sync(pass, Buffer.from(env.salt, "base64"), env.iterations, 32, "sha256");
  const data = Buffer.from(env.data, "base64");
  const d = createDecipheriv("aes-256-gcm", key, Buffer.from(env.iv, "base64"));
  d.setAuthTag(data.subarray(data.length - 16));
  return JSON.parse(Buffer.concat([d.update(data.subarray(0, data.length - 16)), d.final()]).toString("utf8"));
};
export const sealPackage = (pkg: unknown, pass: string) => {
  const plain = Buffer.from(JSON.stringify(pkg), "utf8");
  const [salt, iv, iterations] = [randomBytes(16), randomBytes(12), 1_000];
  const c = createCipheriv("aes-256-gcm", pbkdf2Sync(pass, salt, iterations, 32, "sha256"), iv);
  const data = Buffer.concat([c.update(plain), c.final(), c.getAuthTag()]);
  return {
    _isAgwcEncrypted: true, format: "agwcz", version: 1, algo: "AES-GCM", kdf: "PBKDF2-HMAC-SHA256", iterations,
    salt: salt.toString("base64"), iv: iv.toString("base64"), sha256: createHash("sha256").update(plain).digest("hex"), data: data.toString("base64"),
  };
};
