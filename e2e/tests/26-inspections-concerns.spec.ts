/**
 * Phase 2: encoding returned SM-F01 checklists exactly as written, and
 * maintenance concerns in the one shared issue registry. Blank is never OK;
 * N/A and not-inspected need reasons; every defect lands on a concern in the
 * same transaction (new, or an existing one a person confirmed); nobody
 * reviews their own encoding; corrections keep the original. Concerns stay
 * internal unless authorized staff send one to the owner's decision queue.
 */
import { APIRequestContext, request as pwRequest } from "@playwright/test";
import { BASE_URL, CONFIRM, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(120_000);

const ALL_MAINT = ["ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues"];
const NIL = "00000000-0000-0000-0000-000000000000";
const auth = (token: string) => ({ headers: { authorization: `Bearer ${token}` } });
const today = () => {
  const d = new Date();
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
};
const plus = (day: string, n: number) => {
  const d = new Date(`${day}T12:00:00Z`);
  d.setUTCDate(d.getUTCDate() + n);
  return d.toISOString().slice(0, 10);
};

async function admin() {
  const a = await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin");
  return pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${a.token}` } });
}

let area = "";
let items: { key: string; label: string }[] = [];
let forms: { id: string; serial: string }[] = [];
let worker = "";

test.beforeAll(async () => {
  resetDatabase();
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  expect((await ctx.post("/api/settings/sample-data", { data: CONFIRM.sampleData })).ok()).toBeTruthy();
  const users: { id: string; username: string; assigned_area_ids: string[] }[] = await (await ctx.get("/api/users")).json();
  const id = (u: string) => users.find((x) => x.username === u)!.id;
  // Marco encodes; Ana (a Site Monitor) reviews, within her own zones.
  const grant = await ctx.put("/api/access", {
    data: {
      changes: [
        { user_id: id("marco"), access: { granted: ALL_MAINT, revoked: [] } },
        { user_id: id("ana"), access: { granted: ["ViewMaintenance", "ReviewInspections"], revoked: [] } },
      ],
    },
  });
  expect(grant.ok(), await grant.text()).toBeTruthy();
  area = users.find((u) => u.username === "ana")!.assigned_area_ids[0];
  worker = (await (await ctx.get("/api/workers")).json())[0].id;
  const tpl = (await (await ctx.get("/api/maintenance/templates")).json())[0];
  await ctx.post(`/api/maintenance/templates/${tpl.id}/publish`);
  items = tpl.items;
  const sched = await ctx.post("/api/maintenance/schedules", {
    data: { id: NIL, template_slug: tpl.slug, area_id: area, frequency: "Daily", due_time: "16:55", starts_on: today(), assignee_worker_id: worker },
  });
  expect(sched.ok(), await sched.text()).toBeTruthy();
  await ctx.post("/api/maintenance/occurrences/generate", { data: { from: today(), to: plus(today(), 3) } });
  const occ = await (await ctx.get(`/api/maintenance/occurrences?from=${today()}&to=${plus(today(), 3)}`)).json();
  const issued = await (await ctx.post("/api/maintenance/forms/issue", { data: { occurrence_ids: occ.map((o: { id: string }) => o.id) } })).json();
  forms = issued.map((p: { form: { id: string; serial: string } }) => ({ id: p.form.id, serial: p.form.serial }));
  for (const f of forms.slice(0, 3)) {
    expect((await ctx.post(`/api/maintenance/forms/${f.id}/return`, { data: { received_by: "Office clerk" } })).ok()).toBeTruthy();
  }
  await ctx.dispose();
});

test.afterAll(async () => {
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: false } });
  await ctx.dispose();
});

const started = () => new Date(Date.now() - 2 * 3600_000).toISOString();

test("encoding follows the paper: reasons required, drafts are idempotent, stale edits are refused", async ({ request }) => {
  const [ok, ns, defect] = items;
  const base = { form_id: forms[0].id, answers: [{ item_key: ok.key, result: "Ok" }, { item_key: ns.key, result: "NotInspected" }] };
  expect((await request.post("/api/maintenance/inspections/encode", { data: base })).status(), "not inspected needs a reason").toBe(400);
  const issuedOnly = await request.post("/api/maintenance/inspections/encode", { data: { form_id: forms[3].id, answers: [] } });
  expect(issuedOnly.status(), "a form still out can't be encoded").toBe(400);

  const answers = [
    { item_key: ok.key, result: "Ok" },
    { item_key: ns.key, result: "NotInspected", reason: "Room locked" },
    { item_key: defect.key, result: "Defect", observation: "Water stain on the ceiling by the stairs", priority: "P2", f02_ref: "SM-F02-2026-0001" },
  ];
  const first = await (await request.post("/api/maintenance/inspections/encode", { data: { form_id: forms[0].id, answers } })).json();
  expect(first.inspection.status).toBe("Draft");
  expect(first.blanks.length, "untouched lines stay blank, not OK").toBe(items.length - 3);
  const again = await (await request.post("/api/maintenance/inspections/encode", { data: { form_id: forms[0].id, answers, version: first.inspection.version } })).json();
  expect(again.inspection.id, "saving again updates the same draft").toBe(first.inspection.id);
  expect((await request.post("/api/maintenance/inspections/encode", { data: { form_id: forms[0].id, answers, version: first.inspection.version } })).status(), "stale").toBe(409);
});

test("submit records each defect on a concern in the shared registry, kept out of Construction and the owner's view", async ({ request }) => {
  const sheet = await (await request.get(`/api/maintenance/inspections/form/${forms[0].id}`)).json();
  const id = sheet.sheet.inspection.id;
  expect((await request.post(`/api/maintenance/inspections/${id}/submit`, { data: { version: sheet.sheet.inspection.version } })).status(), "inspector and start time first").toBe(400);
  const saved = await (await request.post("/api/maintenance/inspections/encode", {
    data: { form_id: forms[0].id, inspector_name: "R. Santos", reviewer_name: "Zone monitor B", started_at: started(), answers: sheet.sheet.answers, version: sheet.sheet.inspection.version },
  })).json();
  const done = await request.post(`/api/maintenance/inspections/${id}/submit`, { data: { version: saved.inspection.version } });
  expect(done.ok(), await done.text()).toBeTruthy();

  const concerns = await (await request.get("/api/maintenance/concerns")).json();
  expect(concerns).toHaveLength(1);
  expect(concerns[0].detail).toMatchObject({ priority: "P2", status: "Open", f02_serial: "SM-F02-2026-0001", reporter_name: "R. Santos" });
  const register = await (await request.get("/api/maintenance/forms?status=Encoded")).json();
  expect(register.map((f: { serial: string }) => f.serial)).toContain(forms[0].serial);

  const decisions = JSON.stringify(await (await request.get("/api/decisions")).json());
  expect(decisions, "Construction issue lists never show maintenance concerns").not.toContain("Water stain");
  const victoria = await userFor(request, "VipClient");
  expect(JSON.stringify(await (await request.get("/api/decisions", auth(victoria.token))).json())).not.toContain("Water stain");
  expect((await request.get("/api/maintenance/concerns", auth(victoria.token))).status()).toBe(403);
});

test("a repeated defect is linked to the same concern by a person, not duplicated", async ({ request }) => {
  const [concern] = await (await request.get("/api/maintenance/concerns")).json();
  const suggestions = await (await request.get(`/api/maintenance/concerns/suggest?area_id=${area}`)).json();
  expect(suggestions.map((c: { id: string }) => c.id)).toContain(concern.id);
  const defect = items[2];
  const saved = await (await request.post("/api/maintenance/inspections/encode", {
    data: { form_id: forms[1].id, inspector_name: "R. Santos", started_at: started(), answers: [{ item_key: defect.key, result: "Defect", observation: "Stain larger today", link_issue: concern.id }] },
  })).json();
  expect((await request.post(`/api/maintenance/inspections/${saved.inspection.id}/submit`, { data: { version: saved.inspection.version } })).ok()).toBeTruthy();
  const after = await (await request.get("/api/maintenance/concerns")).json();
  expect(after).toHaveLength(1);
  expect(after[0].observations).toBe(2);
  const full = await (await request.get(`/api/maintenance/concerns/${concern.id}`)).json();
  expect(full.observations.map((o: { serial: string }) => o.serial).sort()).toEqual([forms[0].serial, forms[1].serial].sort());
});

test("review: never your own; returning needs a reason; a correction is a new revision and the original stays", async ({ request }) => {
  const list = await (await request.get("/api/maintenance/inspections?status=Submitted")).json();
  const first = list.find((r: { form_id: string }) => r.form_id === forms[0].id);
  expect((await request.post(`/api/maintenance/inspections/${first.id}/review`, { data: { accept: true, version: first.version } })).status(), "the encoder can't review").toBe(403);
  const ana = await userFor(request, "SiteMonitor", "Ana");
  expect((await request.post(`/api/maintenance/inspections/${first.id}/review`, { ...auth(ana.token), data: { accept: false, reason: "", version: first.version } })).status()).toBe(400);
  const back = await request.post(`/api/maintenance/inspections/${first.id}/review`, { ...auth(ana.token), data: { accept: false, reason: "Start time missing the date", version: first.version } });
  expect(back.ok(), await back.text()).toBeTruthy();

  const reopened = await (await request.get(`/api/maintenance/inspections/form/${forms[0].id}`)).json();
  const fixed = await (await request.post("/api/maintenance/inspections/encode", {
    data: { form_id: forms[0].id, inspector_name: "R. Santos", started_at: started(), answers: reopened.sheet.answers },
  })).json();
  expect(fixed.inspection.revision).toBe(2);
  expect(fixed.inspection.supersedes).toBe(first.id);
  expect((await request.post(`/api/maintenance/inspections/${fixed.inspection.id}/submit`, { data: { version: fixed.inspection.version } })).ok()).toBeTruthy();
  const resubmitted = (await (await request.get("/api/maintenance/inspections?status=Submitted")).json()).find((r: { id: string }) => r.id === fixed.inspection.id);
  expect((await request.post(`/api/maintenance/inspections/${fixed.inspection.id}/review`, { ...auth(ana.token), data: { accept: true, version: resubmitted.version } })).ok()).toBeTruthy();
  const all = await (await request.get("/api/maintenance/inspections")).json();
  const revisions = all.filter((r: { form_id: string }) => r.form_id === forms[0].id).map((r: { status: string }) => r.status).sort();
  expect(revisions).toEqual(["Accepted", "ReturnedForCorrection"]);
  expect((await request.get("/api/maintenance/concerns")).ok()).toBeTruthy();
  expect(await (await request.get("/api/maintenance/concerns")).json(), "the correction reuses the slip's concern").toHaveLength(1);
});

test("SM-F02 slips, triage with reasons and history, and an explicit send to the owner's queue", async ({ request }) => {
  const slip = { area_id: area, title: "Loose gate latch", priority: "P3", reporter_name: "R. Santos", f02_serial: "SM-F02-2026-0099", description: "Gate does not lock" };
  const created = await request.post("/api/maintenance/concerns", { data: slip });
  expect(created.ok(), await created.text()).toBeTruthy();
  expect((await request.post("/api/maintenance/concerns", { data: slip })).status(), "a slip is encoded once").toBe(409);
  const c = await created.json();
  expect((await request.post(`/api/maintenance/concerns/${c.id}/triage`, { data: { priority: "P1", version: c.detail.version } })).status(), "priority change needs a reason").toBe(400);
  const t = await request.post(`/api/maintenance/concerns/${c.id}/triage`, { data: { priority: "P2", owner_department: "Carpentry", target_date: plus(today(), 3), reason: "Gate is the pool access", version: c.detail.version } });
  expect(t.ok(), await t.text()).toBeTruthy();
  expect((await t.json()).detail.status).toBe("Assigned");
  const full = await (await request.get(`/api/maintenance/concerns/${c.id}`)).json();
  expect(full.events.map((e: { kind: string }) => e.kind)).toEqual(["created", "triage"]);

  const project = (await (await request.get("/api/work-items")).json())[0];
  const sent = await request.post(`/api/maintenance/concerns/${c.id}/to-owner`, { data: { work_item_id: project.id, reason: "Owner chooses the replacement gate" } });
  expect(sent.ok(), await sent.text()).toBeTruthy();
  const queue = await (await request.get("/api/decisions")).json();
  const d = queue.find((x: { id: string }) => x.id === c.id);
  expect(d.status, "it waits in the office review queue; nothing is published automatically").toBe("DraftInAdminQueue");
  expect((await (await request.get(`/api/maintenance/concerns/${c.id}`)).json()).concern.detail.status, "the owner queue never changes the work status").toBe("Assigned");
});

test("the encoder and the Concerns page", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/maintenance/inspections");
  const row = page.getByTestId("encode-row").filter({ hasText: forms[2].serial });
  await row.getByTestId("encode-open").click();
  const enc = page.getByTestId("encoder");
  await expect(enc).toBeVisible();
  const line = (key: string) => enc.locator(`[data-testid=enc-item][data-key="${key}"]`);
  await line(items[0].key).getByTestId("ans-Ok").click();
  await line(items[1].key).getByTestId("ans-NotApplicable").click();
  await line(items[1].key).getByTestId("ans-reason").fill("No garden in this room");
  await enc.locator("input[placeholder='Name as written']").fill("R. Santos");
  // Yesterday: an inspection time can't be in the future, whatever hour the suite runs.
  await enc.getByTestId("enc-start").fill(`${plus(today(), -1)}T08:00`);
  await enc.getByTestId("enc-submit").click();
  await expect(page.getByText("Submitted; defects are recorded on concerns").first()).toBeVisible();

  await page.goto("/maintenance/concerns");
  await expect(page.getByTestId("concern-row").first()).toBeVisible();
  await page.getByTestId("concern-row").filter({ hasText: "Water stain" }).getByTestId("concern-open").click();
  await expect(page.getByTestId("concern-observations")).toContainText(forms[1].serial);
  await expect(page.getByTestId("concern-history")).toContainText("created");
});
