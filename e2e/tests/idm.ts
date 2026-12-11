/** Shared setup for the Infractions specs (70 and 71): synthetic people, accounts with exact grants, a signed-in browser. */
import { Browser, Page, APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, User, expect, signIn, userFor } from "./helpers";

export const FIRST = "first-password-2026";
export const OWN = "idm own passphrase 2026";

/** The ten Infractions grants (shared::access::INFRACTIONS). */
export const ALL_IDM = [
  "ViewInfractions", "RecordInfractions", "DecideFindings", "ApproveDiscipline", "ManageInfractionSettings",
  "ViewInfractionEvidence", "TranscribeStatements", "VerifyTranscriptions", "PrintInfractions", "ViewRepeatInfractions",
];
/** The one who records, decides, transcribes and manages the settings (never approves or verifies). */
export const MAKER = ALL_IDM.filter((p) => !["ApproveDiscipline", "VerifyTranscriptions"].includes(p));
/** The second person: approves actions and verifies transcriptions. */
export const CHECKER = ["ViewInfractions", "ApproveDiscipline", "ViewInfractionEvidence", "VerifyTranscriptions", "PrintInfractions", "ViewRepeatInfractions"];

export const PEOPLE = [
  { aNumber: "7001", name: "Idm Alpha Respondent" },
  { aNumber: "7002", name: "Idm Bravo Respondent" },
  { aNumber: "7003", name: "Idm Charlie Respondent" },
  { aNumber: "7004", name: "Idm Delta Witness" },
];

export async function officeContext(): Promise<APIRequestContext> {
  const admin = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
}

/** Four synthetic people through the workforce import (as spec 69 does); returns their worker ids by name. */
export async function importPeople(office: APIRequestContext): Promise<Record<string, string>> {
  const backup = { version: 11, workers: PEOPLE.map((p) => ({ ...p, groupRole: "Member", projectGroup: "Team Idm", trade: "Mason", dailyStatus: "Present" })) };
  const loaded = await office.post("/api/workforce/import?file_name=idm.json&mode=Merge", { data: Buffer.from(JSON.stringify(backup)), headers: { "content-type": "application/octet-stream" } });
  expect(loaded.ok(), await loaded.text()).toBeTruthy();
  const workers: { id: string; name: string }[] = await (await office.get("/api/workers")).json();
  const ids: Record<string, string> = {};
  for (const p of PEOPLE) ids[p.name] = workers.find((w) => w.name === p.name)!.id;
  return ids;
}

/** An Office Staff account holding exactly `granted`, signed in with its own password. */
export async function account(office: APIRequestContext, username: string, granted: string[]): Promise<User> {
  const zones: string[] = ((await (await office.get("/api/estate/map")).json()).areas ?? []).map((a: { area: { id: string } }) => a.area.id);
  const made = await office.post("/api/users", {
    data: { name: `Idm ${username}`, role: "OfficeStaff", phone: "", username, assigned_area_ids: zones, is_active: true, initial_password: FIRST },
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

/** A browser page signed in as `u` (the session cookie), at the Infractions page `path`. */
export async function browse(browser: Browser, u: User, path = "/", password = OWN): Promise<Page> {
  const ctx = await browser.newContext({ baseURL: BASE_URL });
  const page = await ctx.newPage();
  const login = await page.request.post("/api/auth/login", { data: { username: u.username, password } });
  expect(login.ok(), await login.text()).toBeTruthy();
  await page.goto(path);
  await expect(page.locator("body.app-ready")).toHaveCount(1, { timeout: 30_000 });
  await expect(page.locator("main")).toBeVisible();
  return page;
}

/** Calls the API as `u`. */
export async function call(u: User, method: "GET" | "POST" | "PUT", path: string, data?: unknown) {
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const r = await ctx.fetch(`/api${path}`, { method, data });
  const out = { status: r.status(), text: await r.text() };
  await ctx.dispose();
  return { ...out, json: () => JSON.parse(out.text) };
}

/** Script errors and failed API calls the test didn't expect. */
export function watch(page: Page, allowed: RegExp[] = []) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("response", (r) => {
    const line = `${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`;
    if (new URL(r.url()).pathname.startsWith("/api/") && r.status() >= 400 && !allowed.some((x) => x.test(line))) problems.push(line);
  });
  return problems;
}

/** A tiny but real PDF header and body (the server reads the first bytes). */
export const PDF = Buffer.from("%PDF-1.4\n1 0 obj<</Type/Catalog>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n");
/** Not a PDF at all, whatever its name says. */
export const HTML_AS_PDF = Buffer.from("<html><body><script>alert(1)</script></body></html>");
