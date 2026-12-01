import { Page } from "@playwright/test";
import { expect, openAs, pngBuffer, test } from "./helpers";

// This spec mocks map images; service-worker fetches bypass Playwright page routes.
test.use({ serviceWorkers: "block" });

// Override only the picture returned to this browser; the estate's records stay intact.
async function useMapPicture(page: Page, width: number, height: number, tiled = false) {
  const picture = pngBuffer(width, height);
  await page.route("**/__map-test/**", route => route.fulfill({ contentType: "image/png", body: picture }));
  await page.route("**/api/estate/map", async route => {
    const response = await route.fetch();
    const map = await response.json();
    map.base_map.orthographic_image_url = "/__map-test/picture.png";
    map.base_map.tiles = tiled ? { width, height, tile_size: 512, max_level: 3, base_url: "/__map-test" } : null;
    await route.fulfill({ response, json: map });
  });
}

async function transform(page: Page, selector: string) {
  return page.locator(selector).evaluate(el => {
    const matrix = new DOMMatrix(getComputedStyle(el).transform);
    return { scale: matrix.a, x: matrix.e, y: matrix.f };
  });
}

for (const [width, height, tiled] of [[400, 800, false], [2400, 1200, true]] as const) {
  test(`maps preserve a ${width}:${height} picture and overlay coordinate space @safari`, async ({ page }) => {
    await useMapPicture(page, width, height, tiled);
    for (const [role, path, surface] of [["VipClient", "/", "#estate-map-surface"], ["OfficeAdmin", "/map-studio", "#studio-surface"]] as const) {
      await openAs(page, role, path);
      await expect.poll(async () => page.locator(surface).evaluate(el => {
        const r = el.getBoundingClientRect();
        return r.width / r.height;
      })).toBeCloseTo(width / height, 2);
      const image = page.locator(surface).getByAltText("Map of the estate");
      await expect(image).toHaveCSS("object-fit", "contain");
      const sizes = await page.locator(surface).evaluate(el => {
        const r = el.getBoundingClientRect();
        const svg = el.querySelector("svg")!.getBoundingClientRect();
        return { image: r.width / r.height, overlay: svg.width / svg.height };
      });
      expect(sizes.overlay).toBeCloseTo(sizes.image, 3);
    }
  });
}

test("estate wheel zoom anchors at the cursor, dragging pans without opening zones, and reset restores the view @safari", async ({ page }) => {
  await openAs(page, "VipClient");
  const map = page.getByTestId("estate-map");
  await expect(map).toBeVisible();
  await map.scrollIntoViewIfNeeded();
  const box = (await map.boundingBox())!;
  const beforeScroll = await page.evaluate(() => window.scrollY);
  await page.mouse.move(box.x + box.width * .65, box.y + box.height * .6);
  await page.mouse.wheel(0, -180);
  await expect.poll(async () => (await transform(page, "#estate-map-surface > .map-stage")).scale).toBeCloseTo(Math.exp(.36), 3);
  await expect.poll(async () => page.evaluate(() => window.scrollY)).toBe(beforeScroll);
  const zoomed = await transform(page, "#estate-map-surface > .map-stage");
  const surface = (await page.locator("#estate-map-surface").boundingBox())!;
  expect(zoomed.x).toBeCloseTo((1 - zoomed.scale) * (box.x + box.width * .65 - surface.x), 0);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * .65 + 70, box.y + box.height * .6 + 25, { steps: 8 });
  await page.mouse.up();
  await expect.poll(async () => (await transform(page, "#estate-map-surface > .map-stage")).x).toBeGreaterThan(zoomed.x + 20);
  await expect(page.getByRole("button", { name: "Back", exact: true })).toHaveCount(0);
  await map.getByRole("button", { name: "Show the whole estate", exact: true }).click();
  await expect.poll(async () => transform(page, "#estate-map-surface > .map-stage")).toEqual({ scale: 1, x: 0, y: 0 });
});

test("studio wheel zoom and draw-mode panning keep drafts unchanged @safari", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/map-studio");
  const canvas = page.getByTestId("studio-canvas");
  await page.getByTestId("draw-zone").click();
  await canvas.scrollIntoViewIfNeeded();
  const box = (await canvas.boundingBox())!;
  await page.mouse.move(box.x + box.width * .55, box.y + box.height * .5);
  await page.mouse.wheel(0, -180);
  await expect.poll(async () => (await transform(page, "#studio-stage")).scale).toBeCloseTo(Math.exp(.36), 3);
  const zoomed = await transform(page, "#studio-stage");
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * .55 + 60, box.y + box.height * .5 + 20, { steps: 8 });
  await page.mouse.up();
  await expect.poll(async () => (await transform(page, "#studio-stage")).x).toBeGreaterThan(zoomed.x + 20);
  await expect(page.getByTestId("new-zone-panel")).toContainText("0 corners");
  await canvas.getByRole("button", { name: "Show the whole estate", exact: true }).click();
  await expect.poll(async () => transform(page, "#studio-stage")).toEqual({ scale: 1, x: 0, y: 0 });
});

test("studio vertex clicks keep selection and releasing outside ends the drag @safari", async ({ page }) => {
  await openAs(page, "OfficeAdmin", "/map-studio");
  await page.getByTestId("tree-zone").filter({ hasText: "Grand Garden" }).first().click();
  const canvas = page.getByTestId("studio-canvas");
  await canvas.scrollIntoViewIfNeeded();
  await page.waitForTimeout(650); // Let the focus animation finish before grabbing its corner.
  const vertex = page.getByTestId("vertex").first();
  await vertex.click();
  await expect(page.getByTestId("edit-zone-panel")).toContainText("Grand Garden");
  const box = (await canvas.boundingBox())!;
  const corner = (await vertex.boundingBox())!;
  await page.mouse.move(corner.x + corner.width / 2, corner.y + corner.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width + 20, box.y + box.height / 2, { steps: 8 });
  await page.mouse.up();
  await expect(page.locator("#studio-stage")).not.toHaveClass(/dragging/);
  const shape = page.getByTestId("studio-zone-Grand Garden");
  const points = await shape.getAttribute("points");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await expect(shape).toHaveAttribute("points", points!);
});
