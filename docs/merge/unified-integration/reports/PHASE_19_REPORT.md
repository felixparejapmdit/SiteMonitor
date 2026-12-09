# Phase 19 report: both designs on every route

**Date:** 2026-12-08 (Asia/Singapore). **Status:** Phase 19 is closed. Every route works in both designs and three looks, checked for leaks, outside requests, accessible names and muted contrast. Dialogs keep the keyboard; phone layouts for Financial and Residential pass. D-107 to D-113 await the owner's confirmation.

D-107 to D-113 are logged as "Proposed, awaiting owner confirmation", after the Phase 18 checkpoint (`data/backups/close-phase18-20261208-0612/`). Changes are in the working tree; nothing is committed.
The user's instruction "after phase 16 completed, proceed to 17–19 phases" authorizes this phase.

## Carried over from Phase 18

- **Spec 05's OfficeAdmin control sweep now passes on the Phase 18 code** (`run-p19-sweep-officeadmin-baseline.log`): 532 controls, no findings, in 25.5 minutes. That closes the check Phase 18 left open.
- **The sweep's limit is now 60 minutes,** with the reason in a comment. The limit only stops a runaway run, and the test's check is "no findings". It ran out twice at 40 minutes on a slowed machine (`PHASE_18_REPORT.md`, Tests).
- **The Phase 18 baseline for this phase:** spec 36's screenshots made on the final Phase 18 code are kept in the session scratchpad (`p19/baseline-design-verification/`).

## Scope

The 26 register rows of `MAP17-19.md` §4.1. Frontend and CSS only. Plan: the session's `PLAN19.md` (revision 3, after two advisor reviews).

## Decisions (proposed, awaiting owner confirmation)

- **D-107:** design rows from BMP and S5 that the host already replaces close without code. There is no per-person motion setting; the system setting is honoured.
- **D-108:** colour only through tokens and shared classes, without restyling Classic. Exceptions are written into `DESIGN_SYSTEM.md`.
- **D-109:** a unit test guards against raw colours and design branching.
- **D-110:** dialogs keep Tab focus inside and return it on close.
- **D-111:** muted text reaches 4.5:1 on every background in both light designs.
- **D-112:** phone layouts for Financial and Residential, measured first.
- **D-113:** spec 36 checks same-origin requests, the query routes, the keyboard and accessible names. Spec 05 keeps its scope.

## Result 19A (docs)

- **`DESIGN_SYSTEM.md`:**
  - Convention 1 now lists the only raw colours allowed (paper, photos, maps, the Appearance previews, and colours people choose as data) and says a fixed fill gets a shared class.
  - The verification section no longer hard-codes a route count ("27"; spec 36 holds 50 and asserts the count).

## Result 19B and 19C

- **Colours (D-108):**
  - **Where they went:** every raw colour in interface chrome moved into `frontend/styles/input.css`, keeping its exact Classic value.
  - **One new token:** `--c-scrim` (15 15 15), set in `:root`, Golden Gate light, Golden Gate dark and the auto-dark block, which every backdrop uses.
  - **New shared classes:** the eight Avatar tints, the ten navigation hues, the live dots, the count badge, the critical banner and its button, amber warning text, the critical note, the solid red pill, photo pin rings, the progress bar tones, the agenda tones, the donut chart colours, the handover hairline and a hover border.
  - **The encoder's selected view** uses the existing `.chip-on`.
- **Visible changes, all small:**
  - **The quick-search backdrop** is #0f0f0f at 30 % instead of black at 30 %.
  - **In Golden Gate, the critical banner** uses Golden Gate's red, as `.btn-danger` does. Before, it was Classic's red in both designs.
  - **In Golden Gate dark, the halo round timeline dots** is the surface colour instead of white.
  - **In Golden Gate dark,** the solid red pill's text uses the page colour so it stays readable on the light red.
- **Colour is never the only signal:** the live dot is hidden from screen readers, and its state word ("Live", "Offline", "Connecting…") is always present, visually hidden in compact mode.
- **The guard (D-109):**
  - `frontend/src/design_guard.rs` scans `frontend/src` and fails, naming `file:line`, on:
    - palette colour classes, and white or black classes;
    - `[#…]` classes, and hex or `rgb(`/`hsl(` literals other than `rgb(var(`;
    - design branching outside the two appearance files.
  - Its allowlist holds only the written exceptions: photo overlays, map colours, the Appearance previews, the paper frames, a colour people choose, and one print line.
  - A second test proves the scanner flags what it should and ignores `#[derive]`, `href: "#…"` and `rgb(var(…))`.
  - It found `ring-white` on photo pins and timeline dots, which the scope map had missed.
- **Dialogs (D-110):** `components/dialog_focus.rs` holds one focusable rule.
  - `use_dialog_focus()` remembers the focused element on open and returns focus to it on close, or to `main` if it is gone.
  - `trap_tab` keeps Tab and Shift+Tab inside the topmost `[role=dialog]`. Enter and Escape are untouched.
  - `Modal`, QuickSearch, MobileDrawer and MoreSheet all use it.

### Lead review before merging 19B and 19C

- **The CSS:** the implementer couldn't run Tailwind. The lead compiled the worktree's stylesheet with the main tree's Tailwind, and every new class is in the output.
- **The focus helper:** read in full. A dialog nested in another's DOM runs the trap twice on one key, which is harmless: the second call finds focus already inside and does nothing.
- **Kept as built:** the Golden Gate banner red and the dark-mode dot halo, which are consistent with `.btn-danger` and fix a white ring on a dark page.
- **Line endings:** `maint/assets.rs` had mixed endings in the main tree (34 LF lines among CRLF). It is now uniformly CRLF; Git stores it as LF anyway.

## Readable muted text (D-111)

Measured against every light background, as WCAG contrast ratios:

| Design | Muted before | Worst before | Muted now | Worst now | On white |
|---|---|---|---|---|---|
| Classic | `#787774` | 3.88 (blue tag) | `#6b6a67` | 4.56 (map background) | 5.41 |
| Golden Gate light | `#808080` | 3.24 (red tag) | `#686868` | 4.57 | 5.57 |
| Golden Gate dark | `#9a9a9a` | 3.93 (green tag) | unchanged | 3.93 | — |

- **Golden Gate dark** passes on the page (5.9), surfaces (5.4), sidebar (4.6) and hover (5.0). It is under 4.5 only on the green and amber tag backgrounds. It stays unchanged unless spec 36's real-background check finds muted text on one of them.
- **Classic was darkened twice.** The first value (`#6d6c69`) reached 4.56 on every token background, but spec 36's real-background check found Map Studio's labels on the map background (`#e9ede4`) at 4.43. `#6b6a67` reaches 4.56 there and 4.69 on the blue tag.
- **The print block** follows Golden Gate light.
- **`DESIGN_SYSTEM.md`** records the change in its token table and as a deviation from macOS's secondary label.

## Result 19D and 19E (tests, then fixes)

The implementer wrote the checks into specs 36 and 13 only, with no app code. The lead fixed one syntax error before merging (a line break inside a string in spec 13). The specs were then run against the current code, and only what failed was fixed.

**What the new checks cover**
- **Spec 36, on every route in Classic, Golden Gate light and Golden Gate dark (53 routes; three query routes added):**
  - no request leaves the app's own origin (`data:`, `blob:` and the same-host WebSocket allowed);
  - every visible button, link and field in the page and its dialogs has an accessible name;
  - muted text reaches 4.5:1 (3:1 for large text) against its nearest opaque background.
- **Spec 36, a keyboard test:** in a `Modal` and in quick search, Tab and Shift+Tab stay inside and wrap; Escape closes and returns focus to the opener.
- **Spec 13, eight phone tests at 390 × 844:** the Financial list, a project, its Purchases tab, review, and the Residential overview, work orders, a work order and a replacement. Each checks for no sideways scroll, clicks every page tab, and checks that dialogs fit the screen.

**What the first runs found, and the fixes**

| Finding | Cause | Fix |
|---|---|---|
| Tab left quick search at once | `autofocus` is ignored for elements added after load, so focus stayed on the page and the trap never ran | The input takes focus when it mounts (`set_focus`, as four Financial dialogs already do) |
| Five unnamed fields on `/decisions` (publish form) | Labels not tied to their fields | `for` and `id` on each pair |
| Muted text at 4.43 in Map Studio (Classic) | The map background is lighter than any token | Classic muted `#6d6c69` → `#6b6a67` |
| Layout shift 0.12–0.16 on `/maintenance/residential/access?zone=…` | While the page's entrance animation (`riseIn`) animates `transform`, Chromium makes the page wrapper the containing block of a fixed dialog opened inside it; when the animation ends the dialog jumps to the viewport | `riseIn` fades only (the 6 px rise is gone); measured shift 0, and nothing replays when the dialog closes (see the audit below) |
| One `div` button not reachable by keyboard (`/decisions` issue list, BMP-1024-M23) | `role="button"` without `tabindex` or keys | `tabindex="0"`, Enter and Space |
| Spec 13 setup refused (403) | The Maintenance workspace is off by default | The setup switches it on, as spec 36 does, and back afterwards |

- A temporary diagnostic spec recorded each layout shift's source. It was deleted after use.

### Final audit (advisor) and what changed after the full suite

- **The first fix for the shift replayed the page's entrance whenever a dialog closed.** That fix was `.rise-in:has([role=dialog]) { animation: none; }`. A diagnostic confirmed the page at opacity 0, with a fresh `riseIn`, right after Escape.
  - `transform: none !important` did not help: Chromium still treats the running transform animation as a containing block.
  - The shipped fix makes `riseIn` opacity-only, and the `:has` rule is gone. Measured: shift 0, the dialog spans the viewport from its first frame, and nothing replays.
  - Trade-off: pages fade in without the 6 px rise, in both designs.
- **The accessible-name check now covers the whole page** (top bar, sidebar, bottom bar), not only `main` and dialogs.
- **The contrast check measures `main` and dialogs first,** with its cap raised from 40 to 200 elements, so the shell can't use up the sample.
- **Spec 13's drawer test** now also checks that Tab stays inside the drawer and that Escape returns focus to the menu button.
- **M-23 wording was narrowed** to what was checked:
  - the quick-search field keeps only its caret, with no outline;
  - the other three `outline-none` uses are code-focused containers or have their own focus style;
  - a multiline search found no other clickable non-button without a keyboard path (the Deployment table's rows have the Worker select and Previous/Next).
- **The final code** (after these changes) passed specs 36, 13 and 05 (`run-p19-audit-focused-1.log`: 33 passed in 42.6 min) and `cargo test -p frontend -p shared` (107 and 127). The 508-test full run covers everything else, which these changes don't touch: CSS keyframes, the spec 36 audit and the spec 13 drawer test.
- **Phone layouts (D-112):** all eight passed on the first real run. No layout fix was needed; BMP-928-H10 described BMP's own app.
- **Two unit tests were added** so that two rows closed without code cite a check: `reduced_motion_stops_every_animation` (BMP-443-04) and `residential_pages_draw_no_pie_charts` (RES-018-20).

**Results**
- `cargo test -p frontend -p shared`: frontend 107, shared 127 passed. The wasm check has no warnings.
- Specs 36 and 13 (`run-p19de-focused-2.log`): 30 passed in 6.8 min.
- **The full e2e suite** on `sitemonitor_e2e` (`run-p19-full-1.log`): 508 passed, none failed or skipped, in 1.1 h. Spec 05's sweeps, which drive every dialog and the drawer, are included.

## Register

`register_19.py` rewrote the 24 Phase 19 rows it covers and kept 2 (HOST-015-11, HOST-105-10, already verified).

| Status | Rows |
|---|---|
| Done: replaced (D-107) (7) | BMP-443-01, BMP-443-02, BMP-443-04, BMP-443-05, BMP-589-10, BMP-086-06, RES-171-03 |
| Done (12) | HOST-105-11, HOST-504-11, RES-018-19 (D-108, D-109); BMP-383-08, BMP-1024-M12 (D-110); BMP-1024-M23 (D-111, D-113); BMP-928-H10, HOST-105-04 (D-112); RES-171-05, HOST-122-10, HOST-504-03 (D-113); RES-018-20 |
| Fixed (2) | HOST-463-09 (shell hex colours); HOST-463-03 (the route count in `DESIGN_SYSTEM.md`) |
| Partly done (2) | RES-018-18 (contrast only, the rest of the typography untested); RES-179-08 (no Residential print test) |
| Deferred (1) | RES-018-01 (approved devices are owner policy, as RES-141-10) |

- `parity_check.py`: no errors; the section matrix was refreshed (`--rollup`), and the self-test passed.
- **Totals:** Done 612, Pending 264, Implemented-verified 248, Partly done 134, Fixed 104, Preserved 9, Deferred 5, see <ID> 1. Against Phase 18: Pending down 22. Implemented-verified down 2 (HOST-105-04 and HOST-105-11 now read Done, with the new tests).

## Rollback and compatibility

- **No migration and no server change.** Phase 19 is frontend, CSS, tests and docs only.
- **Look:** Classic is unchanged apart from muted text (`#787774` → `#6b6a67`). Its 54 screenshots matched the Phase 18 baseline within 0.16 % before D-111. Golden Gate light's muted text is `#686868`, a recorded deviation from macOS.
- **Code before Phase 19:** `data/backups/close-phase18-20261208-0612/`.
- **Code after Phase 19:** `data/backups/close-phase19-20261208-1123/` (code only, no database dump; verified with `sha256sum -c` and `git apply --check --reverse`)

## Open questions for the owner

- **D-107 to D-113** are proposed, awaiting confirmation. D-111 departs from the macOS secondary-label colour in Golden Gate light.
- **Golden Gate dark muted** stays at `#9a9a9a`: under 4.5:1 only on the green and amber tag backgrounds, where spec 36 found no muted text.
- **RES-018-01:** which devices are approved is a policy decision (with RES-141-10).
