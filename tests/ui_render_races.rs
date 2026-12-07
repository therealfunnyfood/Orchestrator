//! Threads page render race, and scroll resets for Pipelines, Doc and the pipeline review overlay.

const APP_JS: &str = include_str!("../ui/app.js");
const PIPE_REVIEW_JS: &str = include_str!("../ui/pipe_review.js");

fn func(src: &str, head: &str) -> String {
    let s = src.replace("\r\n", "\n");
    let start = s.find(head).unwrap_or_else(|| panic!("{head}"));
    let len = s[start..].find("\n}\n").expect("end of function");
    s[start..start + len].to_string()
}

#[test]
fn manage_ignores_older_renders_and_swaps_without_emptying() {
    let f = func(APP_JS, "async function renderManage(");
    let gen = f.find("const gen = ++manageGen").expect("takes a generation");
    let early = f.find("&& $(\".page\", pane)) return;").expect("early return when nothing changed");
    assert!(early < gen, "the generation is taken after the unchanged early return, which must not cancel a newer render");
    let last_await = f.rfind("await ").unwrap();
    let check = f.find("if (gen !== manageGen) return;").expect("generation check");
    let swap = f.find("pane.replaceChildren(page)").expect("swap");
    assert!(last_await < check && check < swap);
    assert!(!f.contains("pane.textContent = \"\""), "emptying the pane before the awaits shows the page twice");
    let act = f.find("pane.contains(act)").expect("focus read");
    assert!(act < swap, "focus is read before the old page goes");
}

#[test]
fn pipelines_reset_scroll_for_another_pipeline() {
    let f = func(APP_JS, "async function renderPipelines(");
    let keep = f.find("pane.dataset.shown === shown ? $(\".page\", pane)?.scrollTop || 0 : 0").expect("keep only for the same pipeline");
    assert!(keep < f.find("pane.dataset.shown = shown").unwrap());
}

#[test]
fn doc_reload_keeps_its_place() {
    let f = func(APP_JS, "function renderDoc(");
    let read = f.find("pane.dataset.key === t.key").expect("reads the place for the same doc");
    assert!(read < f.find("pane.textContent = \"\"").unwrap());
    let append = f.find("pane.append(page)").unwrap();
    assert!(f[append..].contains("page.scrollTop = top"));
}

#[test]
fn review_overlay_scrolls_to_top_for_the_next_item() {
    assert!(func(PIPE_REVIEW_JS, "function pipeReviewGo(").contains("scrollTop = 0"));
}
