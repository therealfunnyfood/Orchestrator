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
fn settings_reads_the_place_after_the_awaits_just_before_the_swap() {
    let f = render_settings();
    let saved = f.find("scrollState(pane)").expect("renderSettings must save the place with the shared scrollState helper");
    let focus = f.find("document.activeElement").expect("the focused control is remembered");
    let last_await = f.rfind("await ").expect("renderSettings awaits the settings fetch");
    let swap = f.find("pane.replaceChildren(page)").expect("swap");
    assert!(last_await < saved && saved < swap, "the place is read after every await, while the old page is still there");
    assert!(last_await < focus && focus < swap, "focus is read after every await, so focus moved meanwhile is respected");
    assert!(!f.contains("pane.textContent = \"\""), "emptying the pane before the awaits collapses the page and loses the scroll");
}

#[test]
fn an_older_render_never_overwrites_a_newer_one() {
    let f = render_settings();
    let bump = f.find("const gen = ++settingsGen").expect("each render takes a generation");
    let first_await = f.find("await ").unwrap();
    let last_await = f.rfind("await ").unwrap();
    let check = f.find("if (gen !== settingsGen) return;").expect("a stale render bails out");
    let swap = f.find("pane.replaceChildren(page)").unwrap();
    assert!(bump < first_await, "the generation is taken before any await");
    assert!(last_await < check && check < swap, "the stale check sits after the last await and before the swap");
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

/// Runs the real ctlKey/findCtl from app.js in node against stub cards.
fn find_ctl(case: &str) -> String {
    let app = APP_JS.replace("\r\n", "\n");
    let start = app.find("const SET_CTL").expect("SET_CTL");
    let end = start + app[start..].find("\n}\n").expect("end of findCtl") + 3;
    let src = &app[start..end];
    let harness = format!(
        r#"{src}
const el = (tagName, type, extra = {{}}) => ({{ tagName, type, name: "", placeholder: "", textContent: "", ...extra }});
const card = (...kids) => ({{ querySelectorAll: () => kids }});
const box = el("INPUT", "checkbox"), txt = el("INPUT", "text", {{ placeholder: "auto" }}), save = el("BUTTON", "submit", {{ textContent: "Save" }});
const cases = {{
  same: () => findCtl(card(box, txt, save), ctlKey(txt)) === txt,
  gained: () => findCtl(card(el("BUTTON", "submit", {{ textContent: "Clear" }}), box, txt, save), ctlKey(txt)) === txt,
  lost: () => findCtl(card(box, save), ctlKey(txt)) === null,
  ambiguous: () => findCtl(card(box, el("INPUT", "checkbox")), ctlKey(box)) === null,
  nocard: () => findCtl(undefined, ctlKey(box)) === null,
}};
console.log(String(cases["{case}"]()));
"#
    );
    let out = std::process::Command::new("node").arg("-e").arg(harness).output().expect("node must be installed to run the UI tests");
    assert!(out.status.success(), "node failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn focus_goes_back_to_the_same_control_even_if_the_card_changed() {
    for case in ["same", "gained", "lost", "ambiguous", "nocard"] {
        assert_eq!(find_ctl(case), "true", "case {case}");
    }
}

#[test]
fn settings_puts_focus_back_on_the_same_control() {
    let f = render_settings();
    assert!(f.contains("key: ctlKey(act)") && !f.contains("indexOf(act)"), "the focused control is remembered by what it is, not its index");
    assert!(f.contains("preventScroll: true"), "refocusing must not scroll the page");
}
