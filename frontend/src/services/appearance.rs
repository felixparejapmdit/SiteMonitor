//! The look (Settings → Appearance): SiteMonitor Classic or macOS Golden Gate,
//! light / dark / auto, full screen or a desktop-style window.
//!
//! Applying a look only sets three attributes on `<html>`; the stylesheet's
//! tokens do the rest, so a switch never re-renders, remounts, reloads or asks
//! the server for data. The browser keeps a copy (`sm-appearance`) that
//! `index.html` applies before the app loads, so the right look is on screen
//! from the first frame.

use shared::{Appearance, ColorAppearance, InterfaceDesign, WindowPresentation};

const KEY: &str = "sm-appearance";

fn html() -> Option<web_sys::Element> {
    crate::util::window().document()?.document_element()
}

/// Shows `a` at once and remembers it on this device.
pub fn apply(a: Appearance) {
    let Some(html) = html() else { return };
    let attrs = [("data-design", a.design.attr()), ("data-appearance", a.color.attr()), ("data-window", a.window.attr())];
    if attrs.iter().all(|(k, v)| html.get_attribute(k).as_deref() == Some(*v)) {
        return;
    }
    // Colours fade only while switching (styles/input.css), never during normal use.
    let _ = html.set_attribute("data-switching", "");
    for (k, v) in attrs {
        let _ = html.set_attribute(k, v);
    }
    let done = html.clone();
    gloo_timers::callback::Timeout::new(220, move || {
        let _ = done.remove_attribute("data-switching");
    })
    .forget();
    crate::util::storage_set(KEY, &serde_json::to_string(&a).unwrap_or_default());
}

/// The look on screen now (read back from `<html>`).
pub fn current() -> Appearance {
    let get = |k: &str| html().and_then(|h| h.get_attribute(k)).unwrap_or_default();
    Appearance {
        design: InterfaceDesign::ALL.into_iter().find(|d| d.attr() == get("data-design")).unwrap_or_default(),
        color: ColorAppearance::ALL.into_iter().find(|c| c.attr() == get("data-appearance")).unwrap_or_default(),
        window: WindowPresentation::ALL.into_iter().find(|w| w.attr() == get("data-window")).unwrap_or_default(),
    }
}
