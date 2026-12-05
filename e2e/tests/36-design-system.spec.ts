/**
 * The dual design system. Every route (and every page tab) opens in SiteMonitor
 * Classic and in macOS Golden Gate, light and dark, without script errors,
 * failed requests or error messages; Golden Gate shows none of Classic's
 * colours or type and Classic none of Golden Gate's. Switching is immediate:
 * no reload, no remount, no data requests, nothing typed is lost. Each person's
 * look is their own and follows their account to another device.
 *
 * Screenshots of every route in every look, and a results file for the
 * verification matrix, go to data/design-verification/ (never committed).
 */
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { APIRequestContext, Page, request as pwRequest } from "@playwright/test";
import { BASE_URL, completeSetup, expect, resetDatabase, resetDatabaseEmpty, setClinic, signIn, signInPage, test, userFor } from "./helpers";

test.describe.configure({ mode: "serial" });
test.setTimeout(600_000);

const OUT = join(__dirname, "..", "..", "data", "design-verification");
const ALL_MAINT = [
  "ViewMaintenance", "AssignMonitors", "ManageInspectionTemplates", "IssueForms", "EncodeInspections", "ReviewInspections", "ManageIssues",
  "AssignWork", "LogWork", "VerifyWork", "ManagePlans", "RecordReadings", "ViewIncidents", "ManageIncidents",
];
type Look = { name: string; design: "Classic" | "GoldenGate"; color: "Light" | "Dark" | "Auto"; window?: "FullScreen" | "Desktop" };
const CLASSIC: Look = { name: "classic", design: "Classic", color: "Auto" };
const GG_LIGHT: Look = { name: "golden-gate-light", design: "GoldenGate", color: "Light" };
const GG_DARK: Look = { name: "golden-gate-dark", design: "GoldenGate", color: "Dark" };
// Signature colours of each design, as computed styles print them (any alpha).
const CLASSIC_MARKS = ["6, 78, 59", "236, 244, 240", "247, 247, 245", "55, 53, 47"];
const GG_MARKS = ["0, 122, 255", "10, 132, 255", "0, 64, 221", "64, 156, 255", "236, 236, 236"];
const results: { look: string; route: string; ok: boolean; problems: string[]; tabs?: number }[] = [];

let routes: { name: string; path: string }[] = [];

const admin = async () => pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${(await userFor(undefined as unknown as APIRequestContext, "OfficeAdmin")).token}` } });

async function setLook(look: Look, who: "OfficeAdmin" | "SiteMonitor" = "OfficeAdmin") {
  const u = await userFor(undefined as unknown as APIRequestContext, who);
  const ctx = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${u.token}` } });
  const res = await ctx.put("/api/auth/appearance", { data: { design: look.design, color: look.color, window: look.window ?? "FullScreen" } });
  expect(res.status(), await res.text()).toBe(204);
  await ctx.dispose();
}

/** Problems on the page: script errors, failed requests, error messages. */
function watch(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(`script error: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && problems.push(`console error: ${m.text()}`));
  page.on("response", (r) => r.url().includes("/api/") && r.status() >= 400 && problems.push(`${r.status()} ${new URL(r.url()).pathname}`));
  return problems;
}

/** Elements showing the other design's signature colours, or the wrong type. */
async function leaks(page: Page, design: Look["design"]): Promise<string[]> {
  return page.evaluate(
    ({ marks, gg }) => {
      const hits: string[] = [];
      const font = getComputedStyle(document.body).fontFamily;
      if (gg && /^"?Inter/.test(font)) hits.push(`body font ${font}`);
      if (!gg && !/^"?Inter/.test(font)) hits.push(`body font ${font}`);
      for (const el of Array.from(document.querySelectorAll("body *"))) {
        // The Appearance previews show both designs on purpose; embedded print pages are paper.
        if (el.closest('[data-testid="appearance-settings"] [aria-hidden="true"], iframe')) continue;
        const s = getComputedStyle(el);
        const props: [string, string][] = [["color", s.color], ["background", s.backgroundColor], ["accent", s.accentColor], ["fill", s.fill], ["stroke", s.stroke]];
        if (parseFloat(s.borderTopWidth) > 0) props.push(["border", s.borderTopColor]);
        for (const [name, value] of props) {
          if (marks.some((m: string) => value.includes(`(${m}`))) {
            hits.push(`${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? "." + el.className.split(" ").slice(0, 3).join(".") : ""} ${name}=${value}`);
          }
        }
        if (hits.length > 6) break;
      }
      return hits;
    },
    { marks: design === "GoldenGate" ? CLASSIC_MARKS : GG_MARKS, gg: design === "GoldenGate" },
  );
}

async function settle(page: Page) {
  // Some pages keep a request going (live lists, embedded Service 5 pages): don't wait for idle forever.
  await page.waitForLoadState("networkidle", { timeout: 5_000 }).catch(() => {});
  await expect(page.locator("main").first()).toBeVisible();
  await expect(page.getByText(/Something went wrong|Couldn.t load/)).toHaveCount(0);
}

async function sweep(page: Page, look: Look, withTabs: boolean) {
  const problems = watch(page);
  await setLook(look);
  await signInPage(page, "OfficeAdmin");
  await page.goto("/");
  await settle(page);
  expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(look.design === "GoldenGate" ? "golden-gate" : "classic");
  mkdirSync(join(OUT, look.name), { recursive: true });
  for (const r of routes) {
    const before = problems.length;
    await page.goto(r.path);
    await settle(page);
    const found = await leaks(page, look.design);
    let tabs = 0;
    if (withTabs) {
      const list = page.locator("main [role=tab]");
      tabs = await list.count();
      for (let i = 0; i < tabs; i++) {
        await list.nth(i).click();
        await settle(page);
        for (const l of await leaks(page, look.design)) found.push(`tab ${i}: ${l}`);
      }
    }
    await page.screenshot({ path: join(OUT, look.name, `${r.name}.png`) });
    const pageProblems = [...problems.slice(before), ...found.map((f) => `leak: ${f}`)];
    results.push({ look: look.name, route: r.path, ok: pageProblems.length === 0, problems: pageProblems, tabs: withTabs ? tabs : undefined });
  }
  const failed = results.filter((x) => x.look === look.name && !x.ok);
  expect(failed, JSON.stringify(failed, null, 1)).toEqual([]);
}

test.beforeAll(async () => {
  resetDatabase();
  await setClinic(true);
  const ctx = await admin();
  const settings = await (await ctx.get("/api/settings")).json();
  await ctx.put("/api/settings", { data: { ...settings, workspaces_enabled: true } });
  const users = await (await ctx.get("/api/users")).json();
  const marco = users.find((u: { username: string }) => u.username === "marco").id;
  await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: ALL_MAINT, revoked: [] } }] } });
  const items = await (await ctx.get("/api/work-items")).json();
  const area = (await (await ctx.get("/api/estate/map")).json()).areas[0].area.id;
  await ctx.dispose();
  const fixed = [
    "/", "/agenda", "/crew", "/equipment", "/decisions", "/map-studio", "/people", "/assignments", "/personnel", "/workforce", "/operations",
    "/clinic", "/access", "/settings", "/archive", "/maintenance/dashboard", "/maintenance/alerts-reports", "/maintenance/monitors", "/maintenance/forms",
    "/maintenance/inspections", "/maintenance/concerns", "/maintenance/work-orders", "/maintenance/equipment-care", "/maintenance/emergency",
  ];
  routes = [
    ...fixed.map((p) => ({ name: p === "/" ? "home" : p.slice(1).replaceAll("/", "-"), path: p })),
    { name: "zone", path: `/zones/${area}` },
    { name: "project", path: `/projects/${items[0].id}` },
    { name: "handover", path: `/handover/${items[0].id}` },
    { name: "not-found", path: "/no-such-page" },
  ];
  expect(routes).toHaveLength(28);
});

test.afterAll(async () => {
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, "results.json"), JSON.stringify(results, null, 1));
  resetDatabase();
});

test("every route in SiteMonitor Classic shows no Golden Gate styling", async ({ browser }) => {
  const page = await browser.newPage();
  await sweep(page, CLASSIC, false);
  await page.close();
});

test("every route in Golden Gate light shows no Classic styling", async ({ browser }) => {
  const page = await browser.newPage();
  await sweep(page, GG_LIGHT, false);
  await page.close();
});

test("every route and every page tab in Golden Gate dark shows no Classic styling", async ({ browser }) => {
  // Workforce and Operations alone have about twenty tabs each, several with embedded pages.
  test.setTimeout(45 * 60_000);
  const page = await browser.newPage();
  await sweep(page, GG_DARK, true);
  await page.close();
});

test("phones: key pages in Golden Gate dark and Classic", async ({ browser }) => {
  for (const look of [GG_DARK, CLASSIC]) {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
    const problems = watch(page);
    await setLook(look);
    await signInPage(page, "OfficeAdmin");
    mkdirSync(join(OUT, `${look.name}-phone`), { recursive: true });
    for (const r of routes.filter((r) => ["/", "/people", "/settings", "/workforce", "/maintenance/work-orders"].includes(r.path) || r.name === "project")) {
      await page.goto(r.path);
      await settle(page);
      const found = await leaks(page, look.design);
      await page.screenshot({ path: join(OUT, `${look.name}-phone`, `${r.name}.png`) });
      results.push({ look: `${look.name}-phone`, route: r.path, ok: found.length === 0, problems: found });
      expect(found, r.path).toEqual([]);
    }
    expect(problems).toEqual([]);
    await page.close();
  }
});

test("switching is instant and keeps everything: no reload, no remount, no data requests, nothing typed lost", async ({ browser }) => {
  await setLook(CLASSIC);
  const page = await browser.newPage();
  const problems = watch(page);
  await signInPage(page, "OfficeAdmin");
  await page.goto("/settings");
  await settle(page);
  // Something typed and not saved yet, on another tab of the same page.
  await page.locator("#t-reset").fill("05:45");
  await page.getByRole("tab", { name: "Appearance" }).click();
  await page.evaluate(() => {
    (window as any).__probe = { main: document.querySelector("main"), aside: document.querySelector("aside"), loads: performance.getEntriesByType("navigation").length };
  });
  // Every request with its time, and every click: only what starts within 300 ms of a switch counts
  // (the app also refreshes on its own when the server pushes a live update).
  const log: { at: number; what: string }[] = [];
  const clicks: number[] = [];
  page.on("request", (r) => log.push({ at: Date.now(), what: `${r.method()} ${new URL(r.url()).pathname}` }));
  const nearSwitch = () => log.filter((e) => clicks.some((t) => e.at >= t && e.at - t <= 300)).map((e) => e.what);
  // From a real click to the first frame painted after the <html> attribute changed.
  const switchTo = async (testid: string, attr: string, value: string) => {
    await page.evaluate(
      ({ attr, value }) => {
        (window as any).__switched = new Promise<number>((done) => {
          let t0 = 0;
          window.addEventListener("pointerdown", () => (t0 = performance.now()), { capture: true, once: true });
          const seen = new MutationObserver(() => {
            if (document.documentElement.getAttribute(attr) === value) {
              seen.disconnect();
              requestAnimationFrame(() => done(performance.now() - t0));
            }
          });
          seen.observe(document.documentElement, { attributes: true, attributeFilter: [attr] });
          // A switch that never lands fails the timing check instead of waiting forever.
          setTimeout(() => (seen.disconnect(), done(Number.POSITIVE_INFINITY)), 3000);
        });
      },
      { attr, value },
    );
    clicks.push(Date.now());
    await page.getByTestId(testid).click();
    return page.evaluate(() => (window as any).__switched as Promise<number>);
  };
  const shifts = await page.evaluate(() => {
    (window as any).__cls = 0;
    new PerformanceObserver((l) => l.getEntries().forEach((e: any) => ((window as any).__cls += e.hadRecentInput ? 0 : e.value))).observe({ type: "layout-shift", buffered: false });
    return 0;
  });
  const first = await switchTo("design-golden-gate", "data-design", "golden-gate");
  const dark = await switchTo("color-dark", "data-appearance", "dark");
  await page.waitForTimeout(600);
  const timings: number[] = [];
  const heapBefore = await page.evaluate(() => (performance as any).memory?.usedJSHeapSize ?? 0);
  for (let i = 0; i < 10; i++) {
    timings.push(await switchTo("design-classic", "data-design", "classic"));
    timings.push(await switchTo("design-golden-gate", "data-design", "golden-gate"));
  }
  await page.waitForTimeout(800);
  const heapAfter = await page.evaluate(() => (performance as any).memory?.usedJSHeapSize ?? 0);
  const cls = await page.evaluate(() => (window as any).__cls as number);
  const same = await page.evaluate(() => {
    const p = (window as any).__probe;
    return { main: p.main === document.querySelector("main"), aside: p.aside === document.querySelector("aside"), reloads: performance.getEntriesByType("navigation").length - p.loads };
  });
  const requests = nearSwitch();
  const dataRequests = requests.filter((r) => r.includes("/api/") && r !== "PUT /api/auth/appearance");
  const otherDownloads = requests.filter((r) => !r.includes("/api/"));
  const metrics = {
    first_switch_ms: Math.round(first), dark_switch_ms: Math.round(dark), shifts,
    repeated_switches: timings.length, average_ms: Math.round(timings.reduce((a, b) => a + b, 0) / timings.length), max_ms: Math.round(Math.max(...timings)),
    layout_shift: Number(cls.toFixed(4)), heap_change_kb: Math.round((heapAfter - heapBefore) / 1024), saves: requests.filter((r) => r === "PUT /api/auth/appearance").length,
    data_requests: dataRequests, other_downloads: otherDownloads, same_nodes: same,
  };
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, "switching.json"), JSON.stringify(metrics, null, 1));
  console.log(`switching: ${JSON.stringify(metrics)}`);
  expect(first, "first visible response").toBeLessThan(100);
  expect(metrics.max_ms, "every switch under 100 ms").toBeLessThan(100);
  expect(same).toEqual({ main: true, aside: true, reloads: 0 });
  expect(dataRequests, "no data reloaded").toEqual([]);
  expect(otherDownloads, "no stylesheet or asset downloads").toEqual([]);
  // The typed value is still there.
  await page.getByRole("tab", { name: "General" }).click();
  await expect(page.locator("#t-reset")).toHaveValue("05:45");
  expect(problems).toEqual([]);
  await page.close();
});

test("each person's look is their own, follows their account and shows before the app loads", async ({ browser }) => {
  await setLook(GG_DARK);
  await setLook(CLASSIC, "SiteMonitor");
  const context = await browser.newContext();
  const page = await context.newPage();
  await signInPage(page, "OfficeAdmin");
  await page.goto("/");
  await settle(page);
  expect(await page.evaluate(() => [document.documentElement.dataset.design, document.documentElement.dataset.appearance])).toEqual(["golden-gate", "dark"]);
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe("rgb(30, 30, 30)");
  // A reload paints Golden Gate before the app has loaded (no flash of Classic).
  await page.reload({ waitUntil: "domcontentloaded" });
  expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe("golden-gate");
  // Another person on the same browser gets their own look once signed in.
  await page.locator('[data-testid="sign-out"]:visible').first().click();
  await expect(page.getByTestId("login-form")).toBeVisible();
  await signInPage(page, "SiteMonitor", "Ana");
  await page.goto("/");
  await settle(page);
  expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe("classic");
  await context.close();
  // A second device picks up the account's look.
  const other = await browser.newPage();
  await signInPage(other, "OfficeAdmin");
  await other.goto("/");
  await settle(other);
  expect(await other.evaluate(() => document.documentElement.dataset.design)).toBe("golden-gate");
  await other.close();
  // Nobody else's account changed.
  const ana = await signIn("ana");
  expect(ana.appearance?.design ?? "Classic").toBe("Classic");
});

test("Auto follows the device, and the desktop window appears only on wide screens", async ({ browser }) => {
  await setLook({ name: "gg-auto-desktop", design: "GoldenGate", color: "Auto", window: "Desktop" });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, colorScheme: "dark" });
  await signInPage(page, "OfficeAdmin");
  await page.goto("/");
  await settle(page);
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).not.toBe("rgb(30, 30, 30)"); // the wallpaper
  expect(await page.evaluate(() => getComputedStyle(document.querySelector("main")!).color)).toBe("rgb(221, 221, 221)");
  const sidebar = () => page.evaluate(() => getComputedStyle(document.querySelector("[data-testid=sidebar]")!).backgroundColor);
  expect(await sidebar()).toBe("rgb(50, 50, 50)");
  await page.emulateMedia({ colorScheme: "light" });
  expect(await page.evaluate(() => getComputedStyle(document.querySelector("main")!).color)).toBe("rgb(38, 38, 38)");
  expect(await sidebar()).toBe("rgb(251, 251, 251)"); // near-white, like the Golden Gate reference
  // Primary icons take the accent; the dropdown chevron stays quiet.
  const iconColor = (sel: string) => page.evaluate((s) => getComputedStyle(document.querySelector(s)!).color, sel);
  expect(await iconColor("[data-testid=sidebar] .nav-parent > svg:first-child")).toBe("rgb(0, 122, 255)");
  expect(await iconColor("[data-testid=sidebar] .nav-link > span > svg")).toBe("rgb(0, 122, 255)");
  expect(await iconColor("[data-testid=sidebar] .nav-parent > svg:last-child")).not.toBe("rgb(0, 122, 255)");
  expect(await page.evaluate(() => getComputedStyle(document.querySelector(".app-shell")!).borderRadius)).toBe("12px");
  mkdirSync(join(OUT, "golden-gate-desktop-window"), { recursive: true });
  await page.screenshot({ path: join(OUT, "golden-gate-desktop-window", "home.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => getComputedStyle(document.querySelector(".app-shell")!).borderRadius)).toBe("0px");
  await page.close();
  await setLook(CLASSIC);
});

test("the sign-in and first-time setup screens follow the look shown before sign-in", async ({ browser }) => {
  const stored = JSON.stringify({ design: "GoldenGate", color: "Dark", window: "FullScreen" });
  const context = await browser.newContext();
  await context.addInitScript((value) => localStorage.setItem("sm-appearance", value), stored);
  const page = await context.newPage();
  const problems = watch(page);
  mkdirSync(join(OUT, "golden-gate-dark"), { recursive: true });
  await page.goto("/");
  await expect(page.getByTestId("login-form")).toBeVisible();
  expect(await leaks(page, "GoldenGate")).toEqual([]);
  await page.screenshot({ path: join(OUT, "golden-gate-dark", "sign-in.png") });
  resetDatabaseEmpty();
  await page.goto("/");
  await expect(page.getByTestId("setup-box")).toBeVisible();
  expect(await leaks(page, "GoldenGate")).toEqual([]);
  await page.screenshot({ path: join(OUT, "golden-gate-dark", "first-time-setup.png") });
  results.push({ look: "golden-gate-dark", route: "sign-in, first-time setup", ok: problems.length === 0, problems });
  expect(problems).toEqual([]);
  await context.close();
  await completeSetup();
});
