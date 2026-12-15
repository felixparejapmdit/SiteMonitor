# SiteMonitor dual design system

SiteMonitor has two interface designs on the same pages, routes, data and permissions:

- **SiteMonitor Classic**: the original look (calm, light, emerald). It is the default for every account.
- **macOS Golden Gate**: a Mac-style look built from the Golden Gate design system's tokens: system colours, SF type, capsule controls, a flush sidebar, one 12 px window radius, and light and dark appearances.

Each person picks their own look in **Settings → Appearance**: interface design, colour appearance (Light, Dark, Auto) and window presentation (full screen, or a desktop-style window for Golden Gate on wide screens). Everyone can open Settings for this; the estate's own settings tabs still need "Change estate settings".

## How it works

| Piece | Where | What it does |
|---|---|---|
| Tokens | [frontend/styles/input.css](../../frontend/styles/input.css) | Every colour is a CSS variable (`--c-page`, `--c-surface`, `--c-ink`, `--c-accent`, …). Classic defines them on `:root`; Golden Gate redefines them under `html[data-design="golden-gate"]`, with dark values for `[data-appearance="dark"]` and for `"auto"` under `prefers-color-scheme: dark`. |
| Tailwind | [frontend/tailwind.config.js](../../frontend/tailwind.config.js) | Utility colours (`bg-surface`, `text-ink`, `border-line`, `bg-accent`, `accent-accent`, `tag-*`) read those variables, so every page follows the active design without knowing about it. |
| Components | `styles/input.css` (`.btn*`, `.card`, `.field`, `.glass`, `.nav-*`, `.page-tab`, `.pill`) | Shared classes. Golden Gate adjusts shape and behaviour (capsule buttons, 8 px fields, 12 px cards and dialogs, quiet sidebar selection, Liquid Glass on floating controls) in one scoped block at the end of the file. |
| Provider | [frontend/src/services/appearance.rs](../../frontend/src/services/appearance.rs) | `apply()` sets `data-design`, `data-appearance` and `data-window` on `<html>` and keeps a copy in `localStorage` (`sm-appearance`). Nothing re-renders or reloads. |
| First paint | [frontend/index.html](../../frontend/index.html) | An inline script applies the stored look before anything is painted, so the wrong design never flashes. The boot screen has Golden Gate colours too. |
| Preference | `users.appearance` (migration `000020`), `PUT /api/auth/appearance` | Each account's own choice, applied at sign-in on any device. `{}` means Classic. Other people never see or change it. |
| Settings | [frontend/src/views/appearance.rs](../../frontend/src/views/appearance.rs) | The three choices. A choice shows at once and is saved in the background; a failed save shows a message but never undoes the look. |

Switching changes three attributes. The browser restyles from the variables it already has: no stylesheet is downloaded, no component remounts, no data is requested, and no page reloads. Colours fade for 180 ms, and only while a switch is happening (`html[data-switching]`), never during normal use. The fade is off with `prefers-reduced-motion`.

## Golden Gate token mapping

The values come from the Golden Gate design system's tokens, which are Apple's published macOS system colours and metrics. Its translucent fills (for example label at 85 % black) are flattened onto the surface they sit on, because SiteMonitor's tokens are RGB triplets that Tailwind adds its own alpha to.

| SiteMonitor token | Golden Gate source | Light | Dark |
|---|---|---|---|
| `--c-page` | content background | `#ffffff` | `#1e1e1e` |
| `--c-surface` | content / alternating row | `#ffffff` | `#262626` |
| `--c-sidebar` | window background | `#ececec` | `#323232` |
| `--c-hover` | fill (black 5 % / white 6 %) | `#f2f2f2` | `#2c2c2c` |
| `--c-ink` | label (85 %) | `#262626` | `#dddddd` |
| `--c-muted` | secondary label (50 % / 55 %), darkened in light (D-111) | `#686868` | `#9a9a9a` |
| `--c-line` | separator (10 %) | `#e6e6e6` | `#383838` |
| `--c-accent` | system blue (default accent) | `#007aff` | `#0a84ff` |
| `--c-accent-soft` | system blue at 15–20 % | `#d9ebff` | `#1a324b` |
| tag green / amber / red / gray / blue | system green, orange, red, gray, blue | `#28cd41` `#ff9500` `#ff3b30` `#8e8e93` `#007aff` at 15 % | the dark system colours at 20 % |
| type | SF Pro through the system font stack | `-apple-system, BlinkMacSystemFont, "SF Pro Text", system-ui, "Segoe UI"` | same |
| radii | window 12 px, field 8 px, controls capsule | | |
| Liquid Glass | glass tint, `blur(24px) saturate(1.6)`, edge and highlight | | |
| motion | press spring `cubic-bezier(.3, 1.4, .5, 1)`, 0.12 s fills | | |

## Extensions and deviations (documented on purpose)

- **Text colours use Apple's increased-contrast variants** (`--c-accent-ink` `#0040dd` / `#409cff`, tag text such as `#248a3d`, `#c93400`, `#d70015`). The plain system colours as small text on white fall below WCAG AA (system blue is about 4.0 : 1). Fills and accents keep the plain system colours.
- **The sidebar is near-white `#fbfbfb` in light** (as in the Golden Gate reference), separated from the content by the hairline; in dark it keeps the window grey `#323232`. Its primary icons (top-level rows and category headers) take the accent colour, as in the reference; sub-pages keep their quiet dots. `--c-sidebar` stays `#ececec` because it also fills insets, table group rows and the sign-in background, which would vanish on white.
- **Type sizes are SiteMonitor's.** Golden Gate's 13 pt body suits a desktop app, but SiteMonitor runs on phones in the field. The family changes to SF Pro (or the platform's system font), not the scale.
- **Liquid Glass only on floating controls** (`.glass`, over maps). Sidebars, headers and lists use solid window and content colours, so scrolling, typing and the map stay smooth on integrated graphics. With `prefers-reduced-transparency` the glass becomes solid.
- **Desktop-style window**: an original CSS gradient wallpaper; no photographs are bundled. The traffic lights are decoration (the browser keeps its own window controls). Only Golden Gate on screens at least 1,024 px wide; phones, tablets and Classic always use the full screen.
- **Maps:** zone status keeps its meaning in Golden Gate's system colours: optimal green, active blue, attention orange, critical red, archived gray. Map Studio's editing layers, selection and handles follow the accent, and the map background is the neutral window colour. Photo call-out pins and chart legend swatches keep their status colours in both designs.
- **Muted text is darker than macOS's secondary label in light** (`#686868`, not `#808080`; D-111). The system value is about 3.9 : 1 on white and 3.2 : 1 on the sidebar, below WCAG AA for body text; `#686868` reaches 4.5 : 1 on every light background, tags included. Classic's muted moved the same way (`#6b6a67`, was `#787774`), which also reaches 4.5 : 1 on the map background.
- **Print is always on white paper**, in every design and appearance.
- **Embedded Service 5 pages** (the workforce print and parity pages shown in frames) are reproductions of Service 5's paper forms and keep Service 5's look in both designs.
- **Classic stays light.** Light, Dark and Auto apply to Golden Gate; with Classic selected the choice is kept for later and the screen says so.

## Licence

The reference repository ([huesagi/macos-golden-gate-hig](https://github.com/huesagi/macos-golden-gate-hig)) has **no licence file**, so its files are all rights reserved. SiteMonitor copies none of them: no CSS, JavaScript, wallpapers or text. The stylesheet is SiteMonitor's own, written from the design values (Apple's published system colours and metrics). SF Pro is not shipped; Golden Gate uses whatever system font the device has.

## Conventions for every new page and component

1. **Use the tokens, never raw colours.** Write `bg-surface`, `bg-page`, `bg-sidebar`, `text-ink`, `text-muted`, `border-line`, `bg-accent`, `text-accent-ink`, `bg-accent-soft`, `accent-accent` and the `tag-*` pairs. Don't use `bg-white`, `text-gray-*`, hex values or `[#…]` arbitrary colours for interface chrome. A fill that needs a fixed colour (like the danger button) gets a shared class in `styles/input.css`, with its Golden Gate value in the scoped block. The only raw colours allowed are these (D-108):
   - **paper:** print and report templates, and the white frames that show paper or embedded Service 5 pages;
   - **photos:** overlays drawn on a photo (the live feed caption, photo markup);
   - **maps:** zone status colours, the map pins and Map Studio's dimming outside a zone;
   - **the Appearance previews,** which draw each design's own colours;
   - **colours people choose as data** (for example a zone's colour).
2. **Use the shared classes.** Use `.btn-primary`, `.btn-secondary`, `.btn-ghost`, `.btn-danger`, `.photo-action` / `.photo-action-danger` (buttons placed on top of a photo), `.card`, `.field`, `.label`, `.hint`, `.pill`, `.glass`, `PageTabs`, `Modal`, `EmptyState`. Both designs style them; a hand-rolled button won't change with the design.
3. **No per-design branches in Rust.** Pages never check which design is active. If a component needs a different shape in Golden Gate, add a rule to the scoped Golden Gate block in `styles/input.css`.
4. **Floating controls over a map get `.glass`**; nothing else gets blur.
5. **Sidebar icons** go through `Hue::ink()` so they carry `nav-hue`.
6. **Check both designs.** Spec `e2e/tests/36-design-system.spec.ts` scans every route for the other design's signature colours. Add a new route to its route list.

## Verification

`e2e/tests/36-design-system.spec.ts` covers the following and writes screenshots and a results file to `data/design-verification/` (gitignored):

- every route in Classic, Golden Gate light and Golden Gate dark (the spec's route list holds them all and asserts its length), every page tab in Golden Gate dark, and the sign-in and first-time setup screens;
- phone layouts;
- Auto following the device;
- the desktop window;
- switching speed, requests, remounts and unsaved input;
- each person's look following their account.

[VERIFICATION.md](VERIFICATION.md) has the latest matrix.
