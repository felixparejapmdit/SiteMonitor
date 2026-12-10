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
 * Pages load without moving under the reader: layout shift stays under 0.1 per
 * route. A Maytungkulin's portal (not a route) gets the same checks.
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
const results: { look: string; route: string; ok: boolean; problems: string[]; tabs?: number; cls?: number }[] = [];
/** Layout shift budget per route (Core Web Vitals "good"). */
const MAX_CLS = 0.1;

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

/**
 * D-113 and D-111, read from the page: controls without an accessible name, and muted text that is
 * under 4.5:1 (3:1 for large text) on the first opaque background behind it.
 */
async function audit(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out: string[] = [];
    const skip = (el: Element) => !!el.closest('[data-testid="appearance-settings"] [aria-hidden="true"], iframe, [aria-hidden="true"]');
    const shown = (el: Element) => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden";
    const clip = (el: Element) => (el.getAttribute("data-testid") ? `[${el.getAttribute("data-testid")}]` : el.outerHTML.slice(0, 120));

    // Accessible names.
    const referenced = (el: Element) => (el.getAttribute("aria-labelledby") ?? "").split(/\s+/).some((id) => (document.getElementById(id)?.textContent ?? "").trim());
    const named = (el: Element) => {
      if ((el.getAttribute("aria-label") ?? "").trim() || (el.getAttribute("title") ?? "").trim() || referenced(el)) return true;
      const tag = el.tagName.toLowerCase();
      if (tag === "button" || tag === "a") return (el.textContent ?? "").trim() !== "";
      const f = el as HTMLInputElement;
      if (Array.from(f.labels ?? []).some((l) => (l.textContent ?? "").trim())) return true;
      if (tag === "input" && ["submit", "button", "reset"].includes(f.type) && f.value) return true;
      return tag === "input" && !!(f.placeholder ?? "").trim();
    };
    // The whole page: the top bar, sidebar and bottom bar hold the icon-only buttons.
    const scope = new Set<Element>(document.body.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea'));
    scope.forEach((el) => {
      if (skip(el) || !shown(el) || named(el)) return;
      out.push(`no accessible name: ${el.tagName.toLowerCase()} ${clip(el)}`);
    });

    // Muted text contrast. A canvas turns any CSS colour into rgba bytes.
    const cv = document.createElement("canvas");
    cv.width = cv.height = 1;
    const g = cv.getContext("2d", { willReadFrequently: true })!;
    const rgba = (css: string) => {
      g.clearRect(0, 0, 1, 1);
      g.fillStyle = "#000";
      g.fillStyle = css;
      g.fillRect(0, 0, 1, 1);
      const d = g.getImageData(0, 0, 1, 1).data;
      return { r: d[0], g: d[1], b: d[2], a: d[3] / 255 };
    };
    const lum = (c: { r: number; g: number; b: number }) => {
      const f = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4));
      return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b);
    };
    const probe = document.createElement("span");
    probe.className = "text-muted";
    (document.querySelector("main") ?? document.body).appendChild(probe);
    const muted = getComputedStyle(probe).color;
    probe.remove();
    let checked = 0;
    // The page's own content and its dialogs first, then the shell, so the cap never hides the main area.
    const first = Array.from(document.querySelectorAll("main *, [role=dialog] *"));
    const rest = Array.from(document.querySelectorAll("body *")).filter((e) => !e.closest("main, [role=dialog]"));
    for (const el of [...first, ...rest]) {
      if (checked >= 200) break;
      if (skip(el) || !shown(el) || el.closest(":disabled, [aria-disabled=true]")) continue;
      const own = Array.from(el.childNodes).some((n) => n.nodeType === 3 && (n.textContent ?? "").trim() !== "");
      const cs = getComputedStyle(el);
      if (!own || cs.color !== muted) continue;
      let bg: Element | null = el;
      let back: ReturnType<typeof rgba> | null = null;
      for (; bg; bg = bg.parentElement) {
        const c = rgba(getComputedStyle(bg).backgroundColor);
        if (c.a >= 0.99) { back = c; break; }
      }
      if (!back) continue; // nothing opaque behind it (a wallpaper): not measurable here
      checked++;
      const fg = rgba(cs.color);
      const mix = { r: fg.r * fg.a + back.r * (1 - fg.a), g: fg.g * fg.a + back.g * (1 - fg.a), b: fg.b * fg.a + back.b * (1 - fg.a) };
      const [hi, lo] = [lum(mix), lum(back)].sort((a, b) => b - a);
      const ratio = (hi + 0.05) / (lo + 0.05);
      const size = parseFloat(cs.fontSize);
      const large = size >= 24 || (size >= 18.66 && parseInt(cs.fontWeight) >= 700);
      if (ratio < (large ? 3 : 4.5)) {
        out.push(`low contrast ${ratio.toFixed(2)}:1 (${large ? 3 : 4.5} needed) ${el.tagName.toLowerCase()} "${(el.textContent ?? "").trim().slice(0, 30)}" ${cs.color} on ${getComputedStyle(bg!).backgroundColor}`);
      }
    }
    return out;
  });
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
  // D-113: nothing is fetched from another origin (data:, blob: and the app's own WebSocket are fine).
  const origin = new URL(BASE_URL).host;
  const foreign: string[] = [];
  page.on("request", (r) => {
    const u = new URL(r.url());
    if (!["data:", "blob:", "about:"].includes(u.protocol) && u.host !== origin) foreign.push(r.url().slice(0, 200));
  });
  // Layout shift from the start of every page load; shifts right after a click or key (hadRecentInput) don't count.
  await page.addInitScript(() => {
    (window as any).__cls = 0;
    new PerformanceObserver((l) => l.getEntries().forEach((e: any) => ((window as any).__cls += e.hadRecentInput ? 0 : e.value))).observe({ type: "layout-shift", buffered: true });
  });
  await setLook(look);
  await signInPage(page, "OfficeAdmin");
  await page.goto("/");
  await settle(page);
  expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(look.design === "GoldenGate" ? "golden-gate" : "classic");
  mkdirSync(join(OUT, look.name), { recursive: true });
  for (const r of routes) {
    const before = problems.length;
    const foreignBefore = foreign.length;
    await page.goto(r.path);
    await settle(page);
    const found = await leaks(page, look.design);
    const audited = await audit(page);
    // The route's own load, before any tab is clicked.
    const cls = Number((await page.evaluate(() => (window as any).__cls as number)).toFixed(4));
    console.log(`layout shift ${look.name} ${r.path}: ${cls}`);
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
    const pageProblems = [...problems.slice(before), ...foreign.slice(foreignBefore).map((u) => `other origin: ${u}`), ...audited, ...found.map((f) => `leak: ${f}`), ...(cls < MAX_CLS ? [] : [`layout shift ${cls} (budget ${MAX_CLS})`])];
    results.push({ look: look.name, route: r.path, ok: pageProblems.length === 0, problems: pageProblems, tabs: withTabs ? tabs : undefined, cls });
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
  await ctx.put("/api/access", { data: { changes: [{ user_id: marco, access: { granted: [...ALL_MAINT, "AccessFinancial", "ViewFinancial", "EditFinancial", "ApproveFinancial", "ViewResidential", "ManageResidential", "WorkResidential", "ManageResidentialAlerts",
    "ViewInfractions", "ViewRepeatInfractions", "ManageInfractionSettings", "ViewInfractionEvidence", "ViewConstructionProgress", "PublishProgressReports"], revoked: [] } }] } });
  const items = await (await ctx.get("/api/work-items")).json();
  // A construction project for the daily-update route (the sample estate has several).
  const capital = items.find((i: { stream: string; domain: string | null }) => i.stream === "CapitalProject" && i.domain === "Construction");
  expect(capital, "the sample estate has a construction project").toBeTruthy();
  // A published report for the owner's report route (D9).
  const published = await ctx.post(`/api/construction/projects/${capital.id}/publications`, { data: { period: "Daily", day: "2026-12-01" } });
  expect(published.ok(), await published.text()).toBeTruthy();
  const report = await published.json();
  const area = (await (await ctx.get("/api/estate/map")).json()).areas[0].area.id;
  // The sample estate includes the synthetic Residential import; open its first zone.
  const residential = await (await ctx.get("/api/maintenance/residential/overview")).json();
  const residentialZone = residential.zones.find((z: { id: string | null }) => z.id).id;
  // A work order id from the API for the :id route (the account holds WorkResidential above).
  const order = await (await ctx.post("/api/maintenance/residential/work-orders", { data: { zone_id: residentialZone, task_labels: ["Synthetic check"] } })).json();
  // Phase 12B: an equipment id and a replacement request id from the API (the first live record of the sample).
  const equipment = (await (await ctx.get("/api/maintenance/residential/equipment?retired=false&limit=1")).json()).items[0];
  const replacement = await (await ctx.post("/api/maintenance/residential/replacements", { data: { device_id: equipment.id, scope: "Whole", reason: "Synthetic check" } })).json();
  // Phase 13B: a Financial project id from the API (the account holds ViewFinancial above).
  const financialProject = (await (await ctx.get("/api/financial/projects")).json()).items[0];
  await ctx.dispose();
  const fixed = [
    "/", "/agenda", "/crew", "/equipment", "/decisions", "/map-studio", "/people", "/assignments", "/personnel", "/workforce", "/operations",
    "/workforce/dashboard", "/infractions", "/clinic", "/access", "/settings", "/archive", "/construction/projects", "/construction/daily", "/construction/reports", "/construction/materials", "/maintenance/dashboard", "/maintenance/alerts-reports", "/maintenance/monitors", "/maintenance/forms",
    "/maintenance/inspections", "/maintenance/concerns", "/maintenance/work-orders", "/maintenance/equipment-care", "/maintenance/emergency",
    "/maintenance/residential", "/maintenance/residential/review", "/maintenance/residential/alerts", "/maintenance/residential/work",
    "/maintenance/residential/plans", "/maintenance/residential/monitoring", "/maintenance/residential/reports",
    "/maintenance/residential/equipment", "/maintenance/residential/access", "/maintenance/residential/replacements",
  ];
  routes = [
    ...fixed.map((p) => ({ name: p === "/" ? "home" : p.slice(1).replaceAll("/", "-"), path: p })),
    { name: "zone", path: `/zones/${area}` },
    { name: "project", path: `/projects/${items[0].id}` },
    { name: "handover", path: `/handover/${items[0].id}` },
    { name: "construction-day", path: `/construction/projects/${capital.id}/daily/2026-12-01` },
    { name: "construction-schedule", path: `/construction/projects/${capital.id}/schedule` },
    { name: "project-report", path: `/projects/${capital.id}/reports/${report.id}` },
    { name: "not-found", path: "/no-such-page" },
    { name: "infractions-repeat", path: "/infractions?tab=Repeat" },
    { name: "infractions-settings", path: "/infractions?tab=Settings" },
    { name: "financial", path: "/financial" },
    { name: "financial-project", path: `/financial/projects/${financialProject.id}` },
    { name: "financial-review", path: "/financial/review" },
    { name: "financial-audit", path: "/financial/audit" },
    { name: "financial-review-overpaid", path: "/financial/review?kind=Overpaid" },
    { name: "financial-audit-project", path: `/financial/audit?project=${financialProject.id}` },
    { name: "residential-access-zone", path: `/maintenance/residential/access?zone=${residentialZone}` },
    { name: "financial-costing", path: `/financial/projects/${financialProject.id}/costing` },
    { name: "financial-encode", path: "/financial/encode" },
    { name: "financial-import", path: "/financial/import" },
    { name: "financial-open-ledger", path: "/financial/open/Ledger" },
    { name: "residential-items", path: "/maintenance/residential/items?kpi=unverified&zone=unmapped&window=7d" },
    { name: "residential-zone", path: `/maintenance/residential/zones/${residentialZone}` },
    { name: "residential-order", path: `/maintenance/residential/work/${order.id}` },
    { name: "residential-equipment-item", path: `/maintenance/residential/equipment/${equipment.id}` },
    { name: "residential-replacement", path: `/maintenance/residential/replacements/${replacement.id}` },
  ];
  // 40 fixed paths (with Construction Projects, Daily updates, Reports and Materials) + 7 detail pages (with a construction day, schedule and a published report) + 12 routes with ids or query values + 3 query routes (review kind, audit project, access zone) + 2 Infractions tabs + 1 Financial sidebar section (Ledger, which asks for a project or opens the only one).
  // The Infractions detail, person, statement and print routes need ids that exist only after a case is made; specs 70 and 71 open them in both looks.
  expect(routes).toHaveLength(65);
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

/** Where Tab is among the topmost dialog's controls (same filter as the app's focus trap). */
const dialogFocus = (page: Page) =>
  page.evaluate(() => {
    const all = document.querySelectorAll("[role=dialog]");
    const d = all[all.length - 1];
    if (!d) return { inside: false, index: -1, count: 0 };
    const f = Array.from(d.querySelectorAll("a[href], button, input, select, textarea, [tabindex]")).filter(
      (e: any) => !e.disabled && e.type !== "hidden" && e.getAttribute("tabindex") !== "-1" && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden",
    );
    return { inside: d.contains(document.activeElement), index: f.indexOf(document.activeElement as Element), count: f.length };
  });

/** Tab never leaves the open dialog, wraps from the last control to the first, and Shift+Tab from the first lands on the last. */
async function expectTrapped(page: Page, what: string) {
  const start = await dialogFocus(page);
  expect(start.count, `${what} has controls`).toBeGreaterThan(0);
  for (let i = 0; i < start.count + 2; i++) {
    await page.keyboard.press("Tab");
    expect((await dialogFocus(page)).inside, `${what}: Tab ${i + 1} stays inside the dialog`).toBe(true);
  }
  // The first control, then back.
  await page.evaluate(() => {
    const all = document.querySelectorAll("[role=dialog]");
    const d = all[all.length - 1];
    const f = Array.from(d.querySelectorAll("a[href], button, input, select, textarea, [tabindex]")).filter(
      (e: any) => !e.disabled && e.type !== "hidden" && e.getAttribute("tabindex") !== "-1" && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden",
    );
    (f[0] as HTMLElement).focus();
  });
  await page.keyboard.press("Shift+Tab");
  const back = await dialogFocus(page);
  expect(back, `${what}: Shift+Tab from the first control lands on the last`).toEqual({ inside: true, index: back.count - 1, count: back.count });
}

test("dialogs keep the keyboard: Tab stays inside, Escape returns focus to what opened them (Classic)", async ({ browser }) => {
  await setLook(CLASSIC);
  const page = await browser.newPage();
  const problems = watch(page);
  await signInPage(page, "OfficeAdmin");
  await page.goto("/people");
  await settle(page);
  const opener = page.getByTestId("add-person");

  // A Modal: New person.
  await opener.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("[role=dialog]")).toHaveCount(1);
  await expectTrapped(page, "the New person dialog");
  await page.keyboard.press("Escape");
  await expect(page.locator("[role=dialog]")).toHaveCount(0);
  await expect(opener, "Escape returns focus to the New person button").toBeFocused();

  // Quick search (Ctrl+K).
  await page.keyboard.press("Control+k");
  await expect(page.getByTestId("quick-search")).toBeVisible();
  await expect(page.locator("[role=dialog]")).toHaveCount(1);
  await expectTrapped(page, "quick search");
  await page.getByTestId("quick-search-input").focus();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("quick-search")).toHaveCount(0);
  await expect(opener, "Escape returns focus from quick search").toBeFocused();
  expect(problems).toEqual([]);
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
  expect(metrics.layout_shift, "nothing moves once a switch has settled").toBeLessThan(MAX_CLS);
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

test("the Maytungkulin portal and each of its tabs in every look, on desktop and phone", async ({ browser }) => {
  // Last, on its own sample estate: the test before leaves a fresh installation.
  resetDatabase();
  const [FIRST, OWN] = ["first-password-2026", "portal own passphrase 2026"];
  // A synthetic worker and their linked account, made through the admin API (as spec 39 does).
  const office = await admin();
  const made = await office.post("/api/workers", {
    data: { name: "Design Check Worker", a_number: "99036", phone: "0917 000 3636", trade: "Mason", department: "Job-site Construction",
      area: "", project_group: "", group_role: "Member", status: "Present", archived: false },
  });
  expect(made.ok(), await made.text()).toBeTruthy();
  const account = await office.post("/api/users", {
    data: { name: "Design Check Worker", role: "Maytungkulin", phone: "", username: "portal.design", assigned_area_ids: [], is_active: true,
      initial_password: FIRST, worker_id: (await made.json()).id },
  });
  expect(account.ok(), await account.text()).toBeTruthy();
  await office.dispose();
  const first = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${(await signIn("portal.design", FIRST)).token}` } });
  expect((await first.post("/api/auth/password", { data: { current_password: FIRST, new_password: OWN } })).ok()).toBeTruthy();
  await first.dispose();
  const me = await pwRequest.newContext({ baseURL: BASE_URL, extraHTTPHeaders: { authorization: `Bearer ${(await signIn("portal.design", OWN)).token}` } });
  // Something waiting in each list, so the status pills and the waiting note are drawn too.
  const tomorrow = new Date(Date.now() + (8 + 24) * 3_600_000).toISOString().slice(0, 10); // tomorrow in Manila (UTC+8)
  const asked = await me.post("/api/portal/job-orders/requests", { data: { date: tomorrow } });
  expect(asked.ok(), await asked.text()).toBeTruthy();
  const change = await me.post("/api/portal/profile-requests", { data: { changes: [{ field: "address", old: "", new: "12 Sample Street" }], reason: "" } });
  expect(change.ok(), await change.text()).toBeTruthy();

  for (const look of [CLASSIC, GG_LIGHT, GG_DARK]) {
    expect((await me.put("/api/auth/appearance", { data: { design: look.design, color: look.color, window: "FullScreen" } })).status()).toBe(204);
    for (const phone of [false, true]) {
      const context = await browser.newContext({ baseURL: BASE_URL, viewport: phone ? { width: 390, height: 844 } : { width: 1440, height: 900 } });
      const page = await context.newPage();
      const problems = watch(page);
      expect((await page.request.post("/api/auth/login", { data: { username: "portal.design", password: OWN } })).ok()).toBeTruthy();
      await page.goto("/");
      await expect(page.getByTestId("portal")).toBeVisible({ timeout: 30_000 });
      await expect(page.getByTestId("sidebar")).toHaveCount(0);
      expect(await page.evaluate(() => document.documentElement.dataset.design)).toBe(look.design === "GoldenGate" ? "golden-gate" : "classic");
      const folder = phone ? `${look.name}-phone` : look.name;
      mkdirSync(join(OUT, folder), { recursive: true });
      const found: string[] = [];
      // Each tab, and something only that tab draws (the waiting request's amber note on My Profile).
      const tabs = { "My Job Orders": "portal-jo-requests", "My Profile": "portal-waiting", Notices: "portal-notices", Appearance: "appearance-settings" };
      for (const [tab, shows] of Object.entries(tabs)) {
        await page.getByTestId(`tab-${tab}`).click();
        await expect(page.getByTestId(shows)).toBeVisible();
        for (const l of await leaks(page, look.design)) found.push(`${tab}: ${l}`);
        await page.screenshot({ path: join(OUT, folder, `portal-${tab.toLowerCase().replaceAll(" ", "-")}.png`), fullPage: true });
      }
      const all = [...problems, ...found.map((f) => `leak: ${f}`)];
      results.push({ look: folder, route: "portal (Maytungkulin)", ok: all.length === 0, problems: all, tabs: Object.keys(tabs).length });
      expect(all, all.join("\n")).toEqual([]);
      await context.close();
    }
  }
  await me.dispose();
});
