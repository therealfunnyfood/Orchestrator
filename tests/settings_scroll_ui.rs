//! Settings must keep the reader's place when a change re-renders it (bug: every save jumped to the top).
//! Every re-render path (save helpers, vault/schedule/phone/client actions, opening the tab) goes
//! through `renderSettings()`, so these static checks pin the keep-place logic at that one spot.

const APP_JS: &str = include_str!("../ui/app.js");

fn render_settings() -> String {
    let app = APP_JS.replace("\r\n", "\n");
    let start = app.find("async function renderSettings()").expect("renderSettings");
    let len = app[start..].find("\n}\n").expect("end of renderSettings");
    app[start..start + len].to_string()
}

#[test]
fn settings_remembers_scroll_before_rebuilding() {
    let f = render_settings();
    let saved = f.find("scrollState(pane)").expect("renderSettings must save the place with the shared scrollState helper");
    let first_await = f.find("await ").expect("renderSettings awaits the settings fetch");
    assert!(saved < first_await, "the place must be saved before any await, while the old page is still there");
    assert!(!f.contains("pane.textContent = \"\""), "emptying the pane before the awaits collapses the page and loses the scroll");
}

#[test]
fn settings_restores_scroll_after_swapping_in_the_new_page() {
    let f = render_settings();
    let swap = f.find("pane.replaceChildren(page)").expect("the new page replaces the old one in one step");
    let restore = f.find("restoreScroll(pane,").expect("renderSettings must restore the place with the shared restoreScroll helper");
    assert!(swap < restore, "restore after the new page is in the pane");
}

#[test]
fn settings_cards_are_scroll_anchors() {
    // restoreScroll pins the first card in view by its data-anchor, so sections that grow above
    // (a pending phone enrolment, a new secret) don't shift what the reader was looking at.
    let f = render_settings();
    let at = f.find("const setting = (cat, title, desc, control) => {").expect("setting helper");
    let helper = &f[at..at + f[at..].find("\n  };").unwrap()];
    assert!(helper.contains("dataset.anchor"), "each setting card carries a data-anchor");
}

#[test]
fn settings_puts_focus_back_on_the_same_control() {
    let f = render_settings();
    assert!(f.contains("document.activeElement"), "the focused control is remembered before rebuilding");
    assert!(f.contains("preventScroll: true"), "refocusing must not scroll the page");
}
