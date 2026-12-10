/**
 * Sidebar dropdowns and page tabs: categories open and close like dropdowns,
 * and a tabbed page's tabs appear as sub-items under it. Picking a tab in
 * either place changes both.
 */
import { request as pwRequest } from "@playwright/test";
import { BASE_URL, expect, openAs, resetDatabase, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.beforeAll(() => resetDatabase());

const shots = (name: string) => `test-results/nav-${name}.png`;

test("a tabbed page's tabs are sidebar sub-items, and the two stay in step", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/operations");
  const sidebar = page.getByTestId("sidebar");
  // The open page's tabs are listed under it, with the open tab marked.
  await expect(sidebar.getByTestId("nav-tab-Overnight Duty")).toHaveClass(/active/);
  await page.screenshot({ path: shots("operations"), clip: { x: 0, y: 0, width: 1440, height: 900 } });

  // Sidebar → page.
  await sidebar.getByTestId("nav-tab-OT Entries").click();
  await expect(page.getByTestId("tab-OT Entries")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId("s5-page-ot-entries")).toBeVisible();

  // Page → sidebar.
  await page.getByTestId("tab-Signatories").click();
  await expect(sidebar.getByTestId("nav-tab-Signatories")).toHaveClass(/active/);
  await expect(sidebar.getByTestId("nav-tab-OT Entries")).not.toHaveClass(/active/);

  // Another page's tabs, straight from the sidebar.
  const settings = sidebar.locator("li", { has: page.getByRole("link", { name: "Settings" }) }).first();
  await settings.getByTestId("nav-expand").click();
  await expect(settings.getByTestId("nav-expand")).toHaveAttribute("aria-expanded", "true");
  await settings.getByTestId("nav-tab-Estate data").click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByTestId("tab-Estate data")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId("load-sample")).toBeVisible();
  await page.screenshot({ path: shots("settings"), clip: { x: 0, y: 0, width: 1440, height: 900 } });
});

test("categories open and close like dropdowns, and stay as left", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/");
  const sidebar = page.getByTestId("sidebar");
  const admin = sidebar.getByTestId("nav-group").filter({ hasText: "System & admin" });
  await expect(admin).toHaveAttribute("aria-expanded", "true");
  await expect(sidebar.getByRole("link", { name: "Access" })).toBeVisible();
  await admin.click();
  await expect(admin).toHaveAttribute("aria-expanded", "false");
  await expect(sidebar.getByRole("link", { name: "Access" })).toHaveCount(0);
  await page.reload();
  await expect(sidebar.getByTestId("nav-group").filter({ hasText: "System & admin" })).toHaveAttribute("aria-expanded", "false");
  await page.screenshot({ path: shots("collapsed"), clip: { x: 0, y: 0, width: 1440, height: 900 } });
  // Going to a page inside a closed category opens it.
  await page.goto("/access");
  await expect(sidebar.getByTestId("nav-group").filter({ hasText: "System & admin" })).toHaveAttribute("aria-expanded", "true");
  await expect(sidebar.getByRole("link", { name: "Access" })).toHaveClass(/active/);
});

test("each workspace's pages show their sections and tabs in the sidebar", async ({ page, request }) => {
  const admin = await userFor(request, "OfficeAdmin");
  const office = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  const settings = await (await office.get("/api/settings")).json();
  expect((await office.put("/api/settings", { data: { ...settings, workspaces_enabled: true } })).ok()).toBeTruthy();
  const granted = ["AccessConstruction", "AccessMaintenance", "AccessFinancial", "ViewFinancial", "EditFinancial",
    "ViewConstructionProgress", "ViewMaintenance", "ViewResidential"];
  const r = await office.put("/api/access", { data: { changes: [{ user_id: admin.id, access: { granted, revoked: [] } }] } });
  expect(r.ok(), await r.text()).toBeTruthy();
  await office.dispose();

  await openAs(page, "OfficeAdmin", "/");
  const sidebar = page.getByTestId("sidebar");
  const to = async (domain: string) => {
    const switcher = sidebar.getByTestId(`workspace-${domain}`);
    if ((await switcher.getAttribute("aria-checked")) !== "true") await switcher.click();
    await expect(switcher).toHaveAttribute("aria-checked", "true");
  };

  // Financial: its separate pages sit under the item, the open one marked.
  await to("Financial");
  await page.goto("/financial");
  await expect(sidebar.getByTestId("nav-section-Overview")).toHaveAttribute("aria-current", "page");
  for (const s of ["Review", "Audit", "Encode receipts", "Import"]) await expect(sidebar.getByTestId(`nav-section-${s}`)).toBeVisible();
  await sidebar.getByTestId("nav-section-Review").click();
  await expect(page).toHaveURL(/\/financial\/review/);
  await expect(sidebar.getByTestId("nav-section-Review")).toHaveAttribute("aria-current", "page");
  await expect(sidebar.getByTestId("nav-section-Overview")).toHaveAttribute("aria-current", "false");
  // Ledger, BOQ, Purchases and Costing open a project at that page; with several projects the sidebar asks which.
  for (const s of ["Ledger", "BOQ", "Purchases", "Costing"]) await expect(sidebar.getByTestId(`nav-section-${s}`)).toBeVisible();
  const fin = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${admin.token}` } });
  for (const name of ["Sidebar picker A", "Sidebar picker B"]) {
    const made = await fin.post("/api/financial/projects", { data: { name, client: "Client", scope: "", start_date: null } });
    expect(made.ok(), await made.text()).toBeTruthy();
  }
  await fin.dispose();
  await sidebar.getByTestId("nav-section-Ledger").click();
  await expect(page).toHaveURL(/\/financial\/open\/Ledger$/);
  await expect(sidebar.getByTestId("nav-section-Ledger")).toHaveAttribute("aria-current", "page");
  await expect(sidebar.getByTestId("nav-section-BOQ")).toHaveAttribute("aria-current", "false");
  await page.getByTestId("fin-open-pick").filter({ hasText: "Sidebar picker A" }).click();
  await expect(page).toHaveURL(/\/financial\/projects\/[0-9a-f-]+$/);
  await expect(page.getByTestId("tab-Ledger")).toHaveAttribute("aria-selected", "true");
  await sidebar.getByTestId("nav-section-Costing").click();
  await expect(page.getByTestId("fin-open-pick").first(), "the last-opened project comes first").toContainText("Sidebar picker A");
  await page.getByTestId("fin-open-pick").first().click();
  await expect(page).toHaveURL(/\/financial\/projects\/[0-9a-f-]+\/costing$/);
  await expect(sidebar.getByRole("link", { name: "Projects", exact: true }), "no Construction pages in Financial").toHaveCount(0);

  // Maintenance: Residential and its sections; a page's own tabs follow the sidebar.
  await to("Maintenance");
  await sidebar.getByRole("link", { name: "Residential", exact: true }).click();
  await expect(page).toHaveURL(/\/maintenance\/residential$/);
  await sidebar.getByTestId("nav-section-Work").click();
  await expect(page).toHaveURL(/\/maintenance\/residential\/work$/);
  await expect(sidebar.getByTestId("nav-section-Work")).toHaveAttribute("aria-current", "page");
  await expect(sidebar.getByRole("link", { name: "Residential", exact: true })).toHaveClass(/current/);
  await sidebar.getByRole("link", { name: "Paper forms", exact: true }).click();
  await sidebar.getByTestId("nav-tab-Register").click();
  await expect(page.getByTestId("mf-tab-Register")).toHaveAttribute("aria-selected", "true");
  await page.getByTestId("mf-tab-Schedules").click();
  await expect(sidebar.getByTestId("nav-tab-Schedules")).toHaveClass(/active/);
  await expect(sidebar.getByRole("link", { name: "Materials", exact: true }), "no Construction pages in Maintenance").toHaveCount(0);

  // Construction: Materials' tabs, and no Maintenance pages.
  await to("Construction");
  await sidebar.getByRole("link", { name: "Materials", exact: true }).click();
  await expect(page).toHaveURL(/\/construction\/materials$/);
  await sidebar.getByTestId("nav-tab-Stock").click();
  await expect(page.getByTestId("tab-Stock")).toHaveAttribute("aria-selected", "true");
  for (const name of ["Residential", "Paper forms", "Financial records"]) await expect(sidebar.getByRole("link", { name, exact: true })).toHaveCount(0);
  await page.screenshot({ path: shots("construction-tabs"), clip: { x: 0, y: 0, width: 1440, height: 900 } });
});
