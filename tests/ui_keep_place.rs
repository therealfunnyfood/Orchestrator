//! Queue, Needs, sweep and Brief keep or reset their place (static checks on the render functions).

const APP_JS: &str = include_str!("../ui/app.js");

fn func(name: &str) -> String {
    let app = APP_JS.replace("\r\n", "\n");
    let start = app.find(&format!("function {name}(")).unwrap_or_else(|| panic!("{name}"));
    let len = app[start..].find("\n}\n").expect("end of function");
    app[start..start + len].to_string()
}

#[test]
fn every_change_signature_key_is_unique() {
    let mut keys: Vec<String> = Vec::new();
    let mut srcs = vec![APP_JS.replace("\r\n", "\n")];
    for e in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/ui")).expect("ui dir") {
        let p = e.expect("entry").path();
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        if n.starts_with("pipe_") && n.ends_with(".js") { srcs.push(std::fs::read_to_string(&p).expect("read")); }
    }
    for s in srcs {
        for part in s.split("changed(\"").skip(1) {
            keys.push(part[..part.find('"').unwrap()].to_string());
        }
    }
    assert!(keys.len() > 5, "found the changed() keys");
    let mut seen = std::collections::HashSet::new();
    for k in &keys { assert!(seen.insert(k.clone()), "changed key {k:?} is used twice: the two renders overwrite each other's signature"); }
}

#[test]
fn needs_resets_scroll_when_the_view_changes() {
    let f = func("renderNeedsPane");
    let view = f.find("pane.dataset.view === view").expect("compares the view");
    let saved = f.find("scrollState(pane)").expect("scrollState");
    assert!(view < saved, "the place is only taken when the same view is shown");
    assert!(f.contains("if (ND.player) restoreScroll"), "a dropped player must not push its place onto the list");
}

#[test]
fn sweep_resets_for_a_new_item() {
    let f = func("renderSweep");
    assert!(f.contains("restoreScroll(pane, keep && keep.anchor === v.id ? keep : null);"));
    assert!(f.contains("pane.dataset.view = \"sweep\""));
}

#[test]
fn queue_page_resets_after_the_sweep() {
    assert!(func("renderQueuePane").contains("pane.dataset.view === \"list\" ? scrollState(pane) : null"));
}

#[test]
fn brief_keeps_its_place_across_save() {
    let f = func("renderBrief");
    let saved = f.find("scrollState(pane)").expect("scrollState");
    let clear = f.find("pane.textContent = \"\"").expect("clear");
    assert!(saved < clear);
    assert!(f.contains("dataset.anchor = field"));
    let app = f.find("pane.append(page)").expect("append");
    assert!(f[app..].contains("restoreScroll(pane, keep)"));
}
