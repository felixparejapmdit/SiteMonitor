/**
 * Who sees what in Infractions, and how it looks. Synthetic people and accounts only, on the guarded, disposable
 * sample database.
 *
 *   no grant            no sidebar item; /infractions says so
 *   owner with reads    sees the cases, history and printed pages, never a write button
 *   no evidence grant   sees the case but none of its statements (page or API)
 *   both designs        the cases list, a case and the statement workspace, phone width and desktop, no sideways scroll
 */
import { DEMO_PASSWORD, User, expect, resetDatabase, test, userFor } from "./helpers";
import { MAKER, PEOPLE, account, browse, call, importPeople, officeContext, watch } from "./idm";
import type { APIRequestContext } from "@playwright/test";

test.describe.configure({ mode: "serial" });
test.setTimeout(300_000);

const TAG = `${Date.now()}`.slice(-6);
const READS = ["ViewInfractions", "ViewInfractionEvidence", "PrintInfractions", "ViewRepeatInfractions"];

let office: APIRequestContext;
let maker: User, nobody: User, noEvidence: User, vip: User;
let caseId = "", statementId = "";

test.beforeAll(async () => {
  resetDatabase();
  office = await officeContext();
  const ids = await importPeople(office);
  maker = await account(office, `idm.rec${TAG}`, MAKER);
  nobody = await account(office, `idm.none${TAG}`, []);
  noEvidence = await account(office, `idm.noev${TAG}`, ["ViewInfractions"]);
  vip = await userFor(undefined as unknown as APIRequestContext, "VipClient");
  const grant = await office.put("/api/access", { data: { changes: [{ user_id: vip.id, access: { granted: READS, revoked: [] } }] } });
  expect(grant.ok(), await grant.text()).toBeTruthy();

  const category = (await call(maker, "POST", "/infractions/categories", { name: `Access ${TAG}`, description: "", default_severity: "Light", active: true })).json();
  const day = new Date().toISOString().slice(0, 10);
  const made = await call(maker, "POST", "/infractions/cases", {
    incident_date: day, reported_date: day, location: `Dock ${TAG}`, category_id: category.id, severity: "Light", reporter: "", description: "Synthetic", remarks: "",
  });
  expect(made.status, made.text).toBeLessThan(300);
  caseId = made.json().id;
  const tagged = await call(maker, "POST", `/infractions/cases/${caseId}/people`, { worker_id: ids[PEOPLE[0].name], role: "Respondent" });
  expect(tagged.status, tagged.text).toBeLessThan(300);
  const statement = await call(maker, "POST", `/infractions/cases/${caseId}/statements`, { case_person_id: null, title: `Statement ${TAG}`, statement_date: day });
  expect(statement.status, statement.text).toBeLessThan(300);
  statementId = statement.json().id;
});

test("without the grant there is no sidebar item and the page says so", async ({ browser }) => {
  const page = await browse(browser, nobody, "/");
  await expect(page.getByTestId("nav-infractions")).toHaveCount(0);
  await page.goto("/infractions");
  await expect(page.getByText("You don't have access to infractions")).toBeVisible();
  await expect(page.getByTestId("case-row")).toHaveCount(0);
  expect((await call(nobody, "GET", "/infractions/cases")).status).toBe(403);
  await page.context().close();
});

test("an owner with the read grants sees the cases but no write button", async ({ browser }) => {
  const page = await browse(browser, vip, "/infractions", DEMO_PASSWORD);
  const problems = watch(page);
  await expect(page.getByTestId("nav-infractions").first()).toBeVisible();
  await expect(page.getByTestId("case-row")).toHaveCount(1);
  await expect(page.getByTestId("case-new")).toHaveCount(0);
  await page.getByTestId("case-row").first().click();
  await expect(page.getByTestId("case-detail")).toBeVisible();
  for (const id of ["case-edit", "tag-person", "statement-add", "upload-original", "action-propose", "person-remove", "role-change"]) {
    await expect(page.getByTestId(id), id).toHaveCount(0);
  }
  await expect(page.locator("[data-testid^=case-transition-], [data-testid^=finding-]:not([data-testid=finding-status])")).toHaveCount(0);
  await expect(page.getByTestId("case-statements")).toBeVisible();
  await expect(page.getByTestId("print-case")).toBeVisible();
  expect((await call(vip, "POST", `/infractions/cases/${caseId}/people`, { worker_id: caseId, role: "Witness" })).status).toBe(403);
  expect(problems, problems.join("\n")).toEqual([]);
  await page.context().close();
});

test("without the evidence grant the case shows no statements, on the page or in the API", async ({ browser }) => {
  const page = await browse(browser, noEvidence, `/infractions/cases/${caseId}`);
  await expect(page.getByTestId("case-detail")).toBeVisible();
  await expect(page.getByTestId("case-statements")).toHaveCount(0);
  await expect(page.getByTestId("statement-row")).toHaveCount(0);
  await page.goto(`/infractions/statements/${statementId}`);
  await expect(page.getByText("You don't have access to statements")).toBeVisible();
  await expect(page.getByTestId("statement-workspace")).toHaveCount(0);
  expect((await call(noEvidence, "GET", `/infractions/statements/${statementId}/transcription`)).status).toBe(403);
  await page.context().close();
});

type Look = { name: string; design: "Classic" | "GoldenGate"; color: "Light" | "Dark" };
const LOOKS: Look[] = [
  { name: "Classic", design: "Classic", color: "Light" },
  { name: "Golden Gate", design: "GoldenGate", color: "Light" },
  { name: "Golden Gate dark", design: "GoldenGate", color: "Dark" },
];
const SIZES = [{ name: "phone", width: 375, height: 800 }, { name: "desktop", width: 1280, height: 900 }];

for (const look of LOOKS) {
  test(`${look.name}: the cases list, a case and the statement workspace fit without sideways scroll`, async ({ browser }) => {
    const set = await call(maker, "PUT", "/auth/appearance", { design: look.design, color: look.color, window: "FullScreen" });
    expect(set.status, set.text).toBe(204);
    const page = await browse(browser, maker, "/infractions");
    const problems = watch(page);
    const fits = async (what: string) => {
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${look.name} ${what} scrolls sideways`).toBeLessThanOrEqual(1);
    };
    for (const size of SIZES) {
      await page.setViewportSize({ width: size.width, height: size.height });
      await page.goto("/infractions");
      await expect(page.getByTestId("case-row").first()).toBeVisible();
      await fits(`cases list at ${size.name}`);
      await page.goto(`/infractions/cases/${caseId}`);
      await expect(page.getByTestId("case-detail")).toBeVisible();
      await expect(page.getByTestId("person-card").first()).toBeVisible();
      await fits(`case at ${size.name}`);
      await page.goto(`/infractions/statements/${statementId}`);
      await expect(page.getByTestId("statement-workspace")).toBeVisible();
      await fits(`statement workspace at ${size.name}`);
      // The new-case form is a dialog: it fits too.
      await page.goto("/infractions");
      await page.getByTestId("case-new").click();
      await expect(page.getByTestId("case-form")).toBeVisible();
      await fits(`new case form at ${size.name}`);
      await page.keyboard.press("Escape");
    }
    expect(problems, problems.join("\n")).toEqual([]);
    await page.context().close();
  });
}

test.afterAll(async () => {
  // Leave the look as it was found.
  if (maker) await call(maker, "PUT", "/auth/appearance", { design: "Classic", color: "Auto", window: "FullScreen" });
});
