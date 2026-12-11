/**
 * Infraction & disciplinary management (IDM, Phase 23): the whole journey through the screens. Synthetic people and
 * accounts only, on the guarded, disposable sample database.
 *
 *   settings            a category, an action type and a 30-day / 2-case threshold
 *   one case            three respondents and a witness; each respondent's finding is decided on its own card
 *   statements          a statement, a PDF and a picture as originals, the original shown, a typed transcription with
 *                       [unreadable], a second person verifies, an edit makes it a draft again
 *   actions             proposed by one person, approved by another (never the proposer), then implemented and closed
 *   repeat              a second case confirms the same person: the 30-day count is 2, the Repeat tab drills into it
 *   history and print   the person's history and the three print pages
 *   refusals            a file that isn't what its name says, and a kind that isn't allowed, are refused with a message
 */
import { Page } from "@playwright/test";
import { BASE_URL, CONFIRM, User, expect, resetDatabase, signIn, test, pngBuffer } from "./helpers";
import { CHECKER, HTML_AS_PDF, MAKER, OWN, PDF, PEOPLE, account, browse, call, importPeople, officeContext, watch } from "./idm";
import { request as pwRequest } from "@playwright/test";
import type { APIRequestContext } from "@playwright/test";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const TAG = `${Date.now()}`.slice(-6);
const CATEGORY = `Late arrival ${TAG}`;
const ACTION_TYPE = `Written warning ${TAG}`;
const [ALPHA, BRAVO, CHARLIE, DELTA] = PEOPLE.map((p) => p.name);

let office: APIRequestContext;
let maker: User, checker: User;
let ids: Record<string, string> = {};
let caseUrl = "";
let statementUrl = "";
let statementId = "";

test.beforeAll(async () => {
  resetDatabase();
  office = await officeContext();
  ids = await importPeople(office);
  maker = await account(office, `idm.maker${TAG}`, MAKER);
  checker = await account(office, `idm.checker${TAG}`, CHECKER);
});

/** Opens "New case" and saves it; lands on the case. */
async function newCase(page: Page, location: string, description: string) {
  await page.goto("/infractions");
  await page.getByTestId("case-new").click();
  await expect(page.getByTestId("case-form")).toBeVisible();
  await page.getByTestId("case-location").fill(location);
  await page.getByTestId("case-description").fill(description);
  await page.getByTestId("case-save").click();
  await expect(page.getByTestId("case-detail")).toBeVisible();
}

/** Tags `name` with `role` through the search dialog. */
async function tag(page: Page, name: string, role: string) {
  await page.getByTestId("tag-person").click();
  await page.getByTestId("person-search").fill(name);
  await page.getByTestId("person-hit").filter({ hasText: name }).first().click();
  await page.getByTestId("tag-role").selectOption(role);
  await page.getByTestId("tag-save").click();
  await expect(page.getByTestId("person-card").filter({ hasText: name })).toBeVisible();
}

const card = (page: Page, name: string) => page.getByTestId("person-card").filter({ hasText: name });

async function move(page: Page, to: string) {
  await page.getByTestId(`case-transition-${to}`).click();
  await expect(page.getByTestId("case-status")).toHaveAttribute("data-status", to);
}

test("settings: a category, an action type and a 30-day threshold of 2 cases", async ({ browser }) => {
  const page = await browse(browser, maker, "/infractions?tab=Settings");
  const problems = watch(page);
  await expect(page.getByTestId("settings-categories")).toBeVisible();
  await page.getByTestId("category-add").click();
  await page.getByTestId("category-name").fill(CATEGORY);
  await page.getByTestId("category-save").click();
  await expect(page.getByTestId("settings-categories")).toContainText(CATEGORY);
  await page.getByTestId("action-type-add").click();
  await page.getByTestId("action-type-name").fill(ACTION_TYPE);
  await page.getByTestId("action-type-save").click();
  await expect(page.getByTestId("settings-action-types")).toContainText(ACTION_TYPE);
  await page.getByTestId("threshold-add").click();
  await page.getByTestId("threshold-label").fill("Repeat late arrival");
  await page.getByTestId("threshold-window").fill("30");
  await page.getByTestId("threshold-min").fill("2");
  await page.getByTestId("threshold-save").click();
  await expect(page.getByTestId("settings-thresholds")).toContainText("2 or more confirmed cases in 30 days");
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("a case with three respondents and a witness: each finding is decided on its own card", async ({ browser }) => {
  const page = await browse(browser, maker);
  const problems = watch(page);
  await newCase(page, `Gate ${TAG}`, "Synthetic: arrived after the shift started.");
  caseUrl = new URL(page.url()).pathname;
  await tag(page, ALPHA, "Respondent");
  await tag(page, BRAVO, "Respondent");
  await tag(page, CHARLIE, "Respondent");
  await tag(page, DELTA, "Witness");
  await expect(page.getByTestId("person-card")).toHaveCount(4);
  await expect(card(page, ALPHA)).toHaveAttribute("data-worker", ids[ALPHA]);
  // The witness has no finding and no actions.
  await expect(card(page, DELTA).getByTestId("finding-status")).toHaveCount(0);

  await move(page, "Investigation");
  await move(page, "Findings");
  await card(page, ALPHA).getByTestId("finding-Confirmed").click();
  await expect(card(page, ALPHA).getByTestId("finding-status")).toHaveAttribute("data-status", "Confirmed");
  await card(page, BRAVO).getByTestId("finding-Cleared").click();
  await card(page, CHARLIE).getByTestId("finding-Dismissed").click();
  // Each card kept its own finding.
  await expect(card(page, ALPHA).getByTestId("finding-status")).toHaveAttribute("data-status", "Confirmed");
  await expect(card(page, BRAVO).getByTestId("finding-status")).toHaveAttribute("data-status", "Cleared");
  await expect(card(page, CHARLIE).getByTestId("finding-status")).toHaveAttribute("data-status", "Dismissed");
  // Changing a decided finding needs a reason, and still touches only that card.
  await card(page, BRAVO).getByTestId("finding-Confirmed").click();
  await page.getByTestId("reason-input").fill("Synthetic: new evidence");
  await page.getByTestId("reason-confirm").click();
  await expect(card(page, BRAVO).getByTestId("finding-status")).toHaveAttribute("data-status", "Confirmed");
  await card(page, BRAVO).getByTestId("finding-Cleared").click();
  await page.getByTestId("reason-input").fill("Synthetic: evidence withdrawn");
  await page.getByTestId("reason-confirm").click();
  await expect(card(page, BRAVO).getByTestId("finding-status")).toHaveAttribute("data-status", "Cleared");
  await expect(card(page, ALPHA).getByTestId("finding-status")).toHaveAttribute("data-status", "Confirmed");
  await expect(card(page, CHARLIE).getByTestId("finding-status")).toHaveAttribute("data-status", "Dismissed");
  // The history lists what happened.
  await page.getByTestId("audit-toggle").click();
  await expect(page.getByTestId("audit-row").first()).toBeVisible();
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("a statement with a PDF and a picture, a typed transcription, a second person verifies, an edit makes it a draft", async ({ browser }) => {
  const page = await browse(browser, maker, caseUrl);
  const problems = watch(page);
  await page.getByTestId("statement-add").click();
  await page.getByTestId("statement-title").fill(`Statement of the guard ${TAG}`);
  await page.getByTestId("statement-save").click();
  await expect(page.getByTestId("statement-row")).toHaveCount(1);
  await page.getByTestId("upload-target").selectOption({ label: `Statement of the guard ${TAG}` });
  await page.getByTestId("upload-original").setInputFiles({ name: "statement.pdf", mimeType: "application/pdf", buffer: PDF });
  await expect(page.getByTestId("original-row")).toHaveCount(1);
  await page.getByTestId("upload-target").selectOption({ label: `Statement of the guard ${TAG}` });
  await page.getByTestId("upload-original").setInputFiles({ name: "statement.png", mimeType: "image/png", buffer: pngBuffer(60, 40) });
  await expect(page.getByTestId("original-row")).toHaveCount(2);

  await page.getByTestId("statement-open").click();
  await expect(page.getByTestId("statement-workspace")).toBeVisible();
  statementUrl = new URL(page.url()).pathname;
  statementId = statementUrl.split("/").pop()!;
  // The original loads only when asked for.
  await expect(page.getByTestId("original-frame")).toHaveCount(0);
  await page.getByTestId("original-pick").filter({ hasText: "statement.pdf" }).click();
  await page.getByTestId("show-original").click();
  await expect(page.getByTestId("original-frame")).toBeVisible();
  await page.getByTestId("original-pick").filter({ hasText: "statement.png" }).click();
  await page.getByTestId("show-original").click();
  await expect(page.getByTestId("original-image")).toBeVisible();
  await page.getByTestId("zoom-in").click();

  await page.getByTestId("transcription-text").fill("I saw the driver at the gate and the name was ");
  await page.getByTestId("insert-unreadable").click();
  await expect(page.getByTestId("unreadable-count")).toHaveAttribute("data-count", "1");
  await expect(page.getByTestId("transcription-text")).toHaveValue(/\[unreadable\]/);
  await page.getByTestId("transcription-save").click();
  await expect(page.getByTestId("transcription-status")).toHaveAttribute("data-status", "Draft");
  // The one who typed it holds no right to verify it: the button isn't there.
  await expect(page.getByTestId("verify-transcription")).toHaveCount(0);

  const second = await browse(browser, checker, statementUrl);
  await expect(second.getByTestId("transcription-text")).toHaveValue(/\[unreadable\]/);
  await second.getByTestId("verify-transcription").click();
  await expect(second.getByTestId("transcription-status")).toHaveAttribute("data-status", "Verified");
  await second.context().close();

  // An edit after verification is a new revision and a draft again.
  await page.reload();
  await page.getByTestId("transcription-text").fill("I saw the driver at the gate and the name was [unreadable] Santos.");
  await page.getByTestId("transcription-save").click();
  await expect(page.getByTestId("transcription-status")).toHaveAttribute("data-status", "Draft");
  expect(await page.getByTestId("revision-row").count()).toBeGreaterThanOrEqual(1);
  await page.getByTestId("revision-row").first().click();
  await expect(page.getByTestId("revision-text")).toBeVisible();
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("an action is proposed by one person and approved by another, then the case closes", async ({ browser }) => {
  const page = await browse(browser, maker, caseUrl);
  const problems = watch(page);
  await card(page, ALPHA).getByTestId("action-propose").click();
  await page.getByTestId("action-type").selectOption({ label: ACTION_TYPE });
  await page.getByTestId("action-reason").fill("Synthetic: first confirmed late arrival.");
  await page.getByTestId("action-save").click();
  await expect(card(page, ALPHA).getByTestId("action-row")).toHaveCount(1);
  // Only the confirmed respondent can have an action; the proposer can't approve their own.
  await expect(card(page, CHARLIE).getByTestId("action-propose")).toHaveCount(0);
  await expect(page.getByTestId("action-step-Approved")).toHaveCount(0);
  await move(page, "ActionApproval");

  const second = await browse(browser, checker, caseUrl);
  await card(second, ALPHA).getByTestId("action-step-Approved").click();
  await expect(card(second, ALPHA).getByTestId("action-row")).toHaveAttribute("data-status", "Approved");
  await second.context().close();

  await page.reload();
  await move(page, "Implementation");
  await card(page, ALPHA).getByTestId("action-step-Implemented").click();
  await expect(card(page, ALPHA).getByTestId("action-row")).toHaveAttribute("data-status", "Implemented");
  await card(page, ALPHA).getByTestId("action-step-Completed").click();
  await expect(card(page, ALPHA).getByTestId("action-row")).toHaveAttribute("data-status", "Completed");
  await move(page, "Closed");
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("a second case confirms the same person: the 30-day count is 2, with a notification and a drill-down", async ({ browser }) => {
  const page = await browse(browser, maker);
  const problems = watch(page);
  await newCase(page, `Yard ${TAG}`, "Synthetic: late again.");
  await tag(page, ALPHA, "Respondent");
  await move(page, "Investigation");
  await move(page, "Findings");
  await card(page, ALPHA).getByTestId("finding-Confirmed").click();
  await expect(card(page, ALPHA).getByTestId("finding-status")).toHaveAttribute("data-status", "Confirmed");

  await page.goto(`/infractions/people/${ids[ALPHA]}`);
  await expect(page.getByTestId("person-history")).toBeVisible();
  await expect(page.getByTestId("history-row")).toHaveCount(2);
  await expect(page.getByTestId("window-count-30")).toHaveAttribute("data-count", "2");
  await expect(page.getByTestId("threshold-alert")).toContainText("Repeat late arrival");

  // A notice reaches the people who may see repeat history (its wording is the server's).
  await expect
    .poll(async () => ((await call(checker, "GET", "/notifications")).text.match(/repeat|threshold|infraction/i) ? 1 : 0), { timeout: 20_000 })
    .toBe(1);

  await page.goto("/infractions?tab=Repeat");
  await page.getByTestId("repeat-window").selectOption("30");
  const row = page.getByTestId("repeat-row").filter({ hasText: ALPHA });
  await expect(row).toHaveAttribute("data-count", "2");
  await row.getByTestId("repeat-drill-open").click();
  await expect(page.getByTestId("repeat-drill").getByTestId("history-row")).toHaveCount(2);
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("the print pages say Confidential, who printed and when; an unverified statement says so", async ({ browser }) => {
  const page = await browse(browser, maker, `/infractions/print/cases/${caseUrl.split("/").pop()}`);
  const problems = watch(page);
  await expect(page.getByTestId("print-page")).toContainText("Confidential");
  await expect(page.getByTestId("printed-by")).toContainText("Printed by");
  // Each respondent's own finding is in the case print.
  await expect(page.getByTestId("print-person-block")).toHaveCount(4);
  await page.goto(`/infractions/print/people/${ids[ALPHA]}`);
  await expect(page.getByTestId("print-page")).toContainText("Confidential");
  await expect(page.getByTestId("history-row")).toHaveCount(2);
  await page.goto(`/infractions/print/statements/${statementId}`);
  await expect(page.getByTestId("print-page")).toContainText("Confidential");
  await expect(page.getByTestId("print-verification")).toContainText("NOT VERIFIED");
  await expect(page.getByTestId("print-transcription")).toContainText("Santos");
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("a file that isn't what its name says, and a kind that isn't allowed, are refused with a message", async ({ browser }) => {
  // The second case is still open.
  const page = await browse(browser, maker, "/infractions");
  await page.getByTestId("case-search").fill(`Yard ${TAG}`);
  await page.getByTestId("case-row").first().click();
  await expect(page.getByTestId("case-detail")).toBeVisible();
  // Originals belong to a statement, so this case gets one first.
  await page.getByTestId("statement-add").click();
  await page.getByTestId("statement-title").fill(`Statement for refusals ${TAG}`);
  await page.getByTestId("statement-save").click();
  await expect(page.getByTestId("statement-row")).toHaveCount(1);
  const before = await page.getByTestId("original-row").count();
  // HTML bytes named .pdf: the browser lets it through, the server reads the first bytes and refuses.
  await page.getByTestId("upload-original").setInputFiles({ name: "fake.pdf", mimeType: "application/pdf", buffer: HTML_AS_PDF });
  await expect(page.getByTestId("problem").first()).toBeVisible();
  expect(await page.getByTestId("original-row").count()).toBe(before);
  // A kind the browser itself refuses first, with its own words.
  await page.getByTestId("upload-original").setInputFiles({ name: "tool.exe", mimeType: "application/x-msdownload", buffer: Buffer.from("MZ\x90\0") });
  await expect(page.getByTestId("problem").first()).toContainText("isn't allowed");
  await page.context().close();
});

test("the cases, findings, transcriptions, audit trail and original files travel in the encrypted package and come back on restore", async () => {
  const caseId = caseUrl.split("/").pop()!;
  const pass = { "x-backup-passphrase": Buffer.from("idm drill passphrase", "utf8").toString("hex") };
  /** The original's bytes exactly as served. */
  const bytes = async (u: User, id: string) => {
    const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
    const r = await ctx.get(`/api/infractions/attachments/${id}`);
    expect(r.status()).toBe(200);
    const b = await r.body();
    await ctx.dispose();
    return b.toString("base64");
  };
  const auditOf = async (u: User) => (await call(u, "GET", `/infractions/cases/${caseId}/audit`)).json();
  /** Everything that must survive. Opening a file or a transcription adds to the audit trail, which is compared on its own. */
  const snapshot = async (u: User) => {
    const detail = (await call(u, "GET", `/infractions/cases/${caseId}`)).json();
    const transcription = (await call(u, "GET", `/infractions/statements/${statementId}/transcription`)).json();
    const files: Record<string, string> = {};
    for (const s of detail.statements) for (const a of s.attachments) files[a.id] = await bytes(u, a.id);
    return { detail, transcription, files };
  };
  const before = await snapshot(maker);
  const trail = await auditOf(maker);
  expect(Object.keys(before.files).length).toBe(2);
  expect(Object.values(before.files)).toContain(PDF.toString("base64"));
  expect(trail.length).toBeGreaterThan(5);

  const res = await office.post("/api/settings/backup", { headers: pass });
  expect(res.ok(), await res.text()).toBeTruthy();
  const file = await res.text();
  for (const secret of ["I saw the driver", CATEGORY, ALPHA]) expect(file, "nothing readable in the package").not.toContain(secret);
  expect((await office.post("/api/settings/clear-data", { data: CONFIRM.clearData })).ok()).toBeTruthy();
  expect((await call(maker, "GET", `/infractions/cases/${caseId}`)).status).toBe(404);

  const restored = await office.post("/api/settings/restore", { data: Buffer.from(file), headers: { "content-type": "application/octet-stream", ...pass, ...CONFIRM.restore } });
  expect(restored.ok(), await restored.text()).toBeTruthy();
  const back = await signIn(maker.username, OWN);
  // The audit trail comes back as it was (read before anything is opened again), then everything else.
  expect(await auditOf(back)).toEqual(trail);
  expect(await snapshot(back)).toEqual(before);
});
