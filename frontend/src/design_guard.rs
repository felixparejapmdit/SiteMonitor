//! Design guard (D-109): the interface takes its colours from the tokens and shared classes in `styles/input.css`,
//! and never branches on the interface design in Rust. This test scans `src` and names `file:line` for each breach.
//! A new exception goes into `ALLOW` with its reason; the list is exactly the D-108 exceptions.

use std::fs;
use std::path::{Path, PathBuf};

const PREFIXES: [&str; 16] = [
    "bg", "text", "border", "from", "to", "via", "ring", "fill", "stroke", "outline", "divide", "decoration", "shadow", "accent", "caret", "placeholder",
];
const PALETTE: [&str; 22] = [
    "red", "rose", "pink", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia", "slate", "gray", "zinc", "neutral", "stone",
];
/// The only files that may mention the interface design.
const DESIGN_FILES: [&str; 2] = ["services/appearance.rs", "views/appearance.rs"];

/// (path suffix, text the line must contain, reason).
const ALLOW: &[(&str, &str, &str)] = &[
    // Photo overlays: a shade over a picture, not interface chrome.
    ("components/live_feed.rs", "from-black/75", "photo overlay"),
    ("components/live_feed.rs", "bg-white/90", "photo overlay"),
    ("services/media_canvas.rs", "#ffffff", "photo overlay (canvas fill)"),
    // Map colours: status colours on the estate map and Map Studio.
    ("components/estate_map.rs", "LegendDot { color:", "map status colours"),
    ("views/admin_map_studio.rs", "rgba(4,10,8,.45)", "map colours"),
    // The Appearance page previews both designs, so it names their colours.
    ("views/appearance.rs", "\"#", "Appearance preview of each design"),
    ("views/appearance.rs", "rgba(0,0,0", "Appearance preview of each design"),
    // White frames that show paper and legacy pages.
    ("views/maint/mod.rs", "maint-print-frame", "white iframe for paper"),
    ("views/workforce_ops.rs", "s5-page-", "white iframe for paper"),
    ("views/workforce_ops.rs", "s5-preview", "white iframe for paper"),
    // A colour people choose (the area colour), with the check's fallback and its tests.
    ("views/workforce_extra.rs", "#3b82f6", "colour people choose: fallback"),
    ("views/workforce_extra.rs", "#ef4444", "colour people choose: test value"),
    // Paper and print templates.
    ("views/maint/overview.rs", "border:2px solid #000", "print template"),
];

/// What is wrong with one line of source, if anything.
fn scan_line(line: &str, rel: &str) -> Vec<String> {
    let mut out = Vec::new();
    if line.trim_start().starts_with("//") {
        return out;
    }
    for tok in line.split(|c: char| !(c.is_ascii_alphanumeric() || "-_:/[]#.%()".contains(c))) {
        // Drop variants (hover:, md:, dark:) and the /alpha.
        let base = tok.rsplit(':').next().unwrap_or(tok);
        let base = base.split('/').next().unwrap_or(base);
        if base.contains("-[#") {
            out.push(format!("arbitrary hex class `{tok}`"));
        } else if let Some(rest) = PREFIXES.iter().filter_map(|p| base.strip_prefix(p).and_then(|r| r.strip_prefix('-'))).next() {
            if matches!(rest, "white" | "black") {
                out.push(format!("white/black class `{tok}`"));
            } else if let Some((hue, shade)) = rest.rsplit_once('-') {
                if PALETTE.contains(&hue) && !shade.is_empty() && shade.bytes().all(|b| b.is_ascii_digit()) {
                    out.push(format!("palette colour class `{tok}`"));
                }
            }
        }
    }
    out.extend(hex_literals(line));
    for f in ["rgb(", "rgba(", "hsl(", "hsla("] {
        for (i, _) in line.match_indices(f) {
            let before_ok = !line[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
            if before_ok && !line[i + f.len()..].starts_with("var(") {
                out.push(format!("`{f}` colour literal"));
            }
        }
    }
    if !DESIGN_FILES.iter().any(|f| rel.ends_with(f)) && (line.contains("InterfaceDesign") || line.contains("data-design")) {
        out.push("design branching outside the appearance files".to_string());
    }
    out
}

/// `#` plus 3, 4, 6 or 8 hex digits inside a string literal. `href: "#…"` fragments, `&#…;` entities, `#[` attributes
/// and `r#"` markers (outside any string) are not colours.
fn hex_literals(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut start, mut skip) = (0, None::<usize>, false);
    while i < b.len() {
        match (b[i], start) {
            (b'\\', Some(_)) => i += 1,
            (b'"', None) => {
                start = Some(i);
                skip = line[..i].trim_end().ends_with("href:");
            }
            (b'"', Some(_)) => start = None,
            (b'#', Some(_)) if !skip && !(i > 0 && b[i - 1] == b'&') => {
                let n = b[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
                let after = b.get(i + 1 + n).copied().unwrap_or(b' ');
                if matches!(n, 3 | 4 | 6 | 8) && !after.is_ascii_alphanumeric() {
                    out.push(format!("hex colour literal `{}`", &line[i..i + 1 + n]));
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("design_guard.rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_raw_colours_or_design_branching() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
    let mut files = Vec::new();
    rust_files(root, &mut files);
    let mut bad = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let text = fs::read_to_string(&f).unwrap();
        for (n, line) in text.lines().enumerate() {
            for what in scan_line(line, &rel) {
                if !ALLOW.iter().any(|(path, needle, _)| rel.ends_with(path) && line.contains(needle)) {
                    bad.push(format!("{rel}:{}: {what}", n + 1));
                }
            }
        }
    }
    assert!(bad.is_empty(), "colours go through tokens and shared classes in styles/input.css (D-108):\n{}", bad.join("\n"));
}

#[test]
fn the_scanner_flags_what_it_should() {
    let flagged = |l: &str| !scan_line(l, "views/x.rs").is_empty();
    assert!(flagged(r#"div { class: "p-2 hover:bg-red-700/50" }"#));
    assert!(flagged(r#"div { class: "text-white" }"#));
    assert!(flagged(r#"div { class: "md:bg-black/30" }"#));
    assert!(flagged(r#"div { class: "bg-[#fff]" }"#));
    assert!(flagged(r##"let c = "#d97706";"##));
    assert!(flagged(r#"style: "color: rgb(1,2,3)""#));
    assert!(flagged("let d = InterfaceDesign::Classic;"));
    assert!(!scan_line("let d = InterfaceDesign::Classic;", "views/appearance.rs").iter().any(|_| true));
    assert!(!flagged("#[derive(Clone)]"));
    assert!(!flagged(r##"a { href: "#top" }"##));
    assert!(!flagged(r##"let s = r#"plain"#;"##));
    assert!(!flagged(r#"style: "color: rgb(var(--c-ink))""#));
    assert!(!flagged(r#"div { class: "bg-surface text-ink border-line bg-scrim/30 ring-2" }"#));
    assert!(!flagged("// bg-white in a comment"));
}

/// BMP-443-04 (D-107): no per-person motion setting; the system's reduced-motion preference stops every animation.
#[test]
fn reduced_motion_stops_every_animation() {
    let css = include_str!("../styles/input.css");
    let i = css.find("@media (prefers-reduced-motion: reduce) {").expect("a reduced-motion block in styles/input.css");
    let block = &css[i..i + css[i..].find("
}").unwrap()];
    for rule in ["*, *::before, *::after", "animation-duration: .01ms !important", "transition-duration: .01ms !important"] {
        assert!(block.contains(rule), "the reduced-motion block lost `{rule}`");
    }
}

/// RES-018-20: Residential pages draw no pie or donut charts.
#[test]
fn residential_pages_draw_no_pie_charts() {
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/views/maint"));
    let mut seen = 0;
    for e in fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("residential") {
            seen += 1;
            let text = fs::read_to_string(e.path()).unwrap();
            for mark in ["<circle", "circle {", "conic-gradient", "stroke-dasharray", "donut"] {
                assert!(!text.contains(mark), "{name} draws a pie or donut chart ({mark})");
            }
        }
    }
    assert!(seen >= 7, "the Residential views moved: {seen} found");
}
