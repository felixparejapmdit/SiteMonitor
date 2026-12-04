# Design system verification matrix

Generated from `e2e/tests/36-design-system.spec.ts` (Chromium, desktop 1440 × 900 unless noted). Screenshots of every
route in every look are in `data/design-verification/<look>/<route>.png` on the machine that ran the tests; they are
not committed (gitignored with the rest of `data/`). Each check fails on any script error, console error, failed API
request, error message, or element showing the other design's signature colours (computed text, background, border,
accent, SVG fill and stroke colours) or type.

**Result: 94 of 94 page checks passed.** Full regression on the final build (specs 01–36, 231 tests): 222 passed; the two failures were an outdated spec 09 expectation (staff now see Settings for Appearance) and spec 36's unbounded network-idle wait. Both were fixed, and specs 09 and 36 re-run: 17 of 17 passed.

## Every route

| Route | SiteMonitor Classic | Golden Gate light | Golden Gate dark (with every page tab) |
|---|---|---|---|
| `/` | Pass | Pass | Pass (2 tabs) |
| `/agenda` | Pass | Pass | Pass |
| `/crew` | Pass | Pass | Pass |
| `/equipment` | Pass | Pass | Pass |
| `/decisions` | Pass | Pass | Pass (5 tabs) |
| `/map-studio` | Pass | Pass | Pass |
| `/people` | Pass | Pass | Pass |
| `/assignments` | Pass | Pass | Pass |
| `/personnel` | Pass | Pass | Pass |
| `/workforce` | Pass | Pass | Pass (11 tabs) |
| `/operations` | Pass | Pass | Pass (13 tabs) |
| `/clinic` | Pass | Pass | Pass (7 tabs) |
| `/access` | Pass | Pass | Pass (4 tabs) |
| `/settings` | Pass | Pass | Pass (10 tabs) |
| `/archive` | Pass | Pass | Pass |
| `/maintenance/alerts-reports` | Pass | Pass | Pass |
| `/maintenance/monitors` | Pass | Pass | Pass |
| `/maintenance/forms` | Pass | Pass | Pass (5 tabs) |
| `/maintenance/inspections` | Pass | Pass | Pass (3 tabs) |
| `/maintenance/concerns` | Pass | Pass | Pass |
| `/maintenance/work-orders` | Pass | Pass | Pass |
| `/maintenance/equipment-care` | Pass | Pass | Pass (2 tabs) |
| `/maintenance/emergency` | Pass | Pass | Pass (2 tabs) |
| `/zones/e2010aae-704f-48e9-966e-5c919b05ac5a` | Pass | Pass | Pass |
| `/projects/a65490b9-b885-48dc-a8b2-51195d8b24f6` | Pass | Pass | Pass |
| `/handover/a65490b9-b885-48dc-a8b2-51195d8b24f6` | Pass | Pass | Pass |
| `/no-such-page` | Pass | Pass | Pass |
| `sign-in, first-time setup` | not run | not run | Pass |

## Phones, sign-in and first-time setup

| Look | Page | Result |
|---|---|---|
| golden-gate-dark-phone | `/` | Pass |
| golden-gate-dark-phone | `/people` | Pass |
| golden-gate-dark-phone | `/workforce` | Pass |
| golden-gate-dark-phone | `/settings` | Pass |
| golden-gate-dark-phone | `/maintenance/work-orders` | Pass |
| golden-gate-dark-phone | `/projects/a65490b9-b885-48dc-a8b2-51195d8b24f6` | Pass |
| classic-phone | `/` | Pass |
| classic-phone | `/people` | Pass |
| classic-phone | `/workforce` | Pass |
| classic-phone | `/settings` | Pass |
| classic-phone | `/maintenance/work-orders` | Pass |
| classic-phone | `/projects/a65490b9-b885-48dc-a8b2-51195d8b24f6` | Pass |

## Switching performance (measured, not assumed)

| Measure | Target | Measured |
|---|---|---|
| First switch, click to painted frame | under 100 ms | 38 ms |
| Light to dark | under 100 ms | 12 ms |
| 20 repeated switches | under 100 ms each | average 13 ms, slowest 20 ms |
| Page reloads | 0 | 0 |
| Remounted page or sidebar | none | none (the same DOM nodes before and after) |
| Data requests | 0 | 0 |
| Stylesheet or asset downloads | 0 | 0 |
| Saves to the account | one per choice, in the background | 22 |
| Unsaved value typed before switching | kept | kept (the spec fails otherwise) |
| Layout shift during the switches | intended only | 0 (the type family changes between designs; nothing else moves) |
| JavaScript heap after 20 switches | no growth | 0 KB |

## Bundle size

| File | Before | After | Change |
|---|---|---|---|
| WebAssembly (gzip) | 1805.0 KB | 1812.2 KB | +7.2 KB (0.4 %) |
| WebAssembly (raw) | 5419.8 KB | 5440.0 KB | +20.2 KB (0.4 %) |
| Stylesheet (gzip) | 12.3 KB | 14.4 KB | +2.1 KB (17.3 %) |
| Stylesheet (raw) | 62.9 KB | 76.5 KB | +13.7 KB (21.8 %) |

No fonts, images, wallpapers, JavaScript libraries or extra stylesheets were added: Golden Gate uses the system font
and lives in the one stylesheet the app already loads.

## Not verified here

- Safari / WebKit and Firefox engines, real Windows machines with integrated graphics, and the installed PWA on
  phones: the automated run uses Chromium on one development PC. Frame rate was not profiled frame by frame; the
  switch completes within one or two frames (see the timings above).
- Embedded Service 5 print pages keep Service 5's look by design (see DESIGN_SYSTEM.md).
