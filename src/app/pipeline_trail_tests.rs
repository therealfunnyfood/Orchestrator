//! Tests for the handoff trail (P23) (docs/pipeline-wave4-plan.md Slice 5). Owned by Slice 5.

use super::*;
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

/// A test app whose window workspace is `ws` (a second workspace `other` beside it). The
/// first value is the scratch root (deleted when dropped): bind it first.
fn setup() -> (crate::pipeline::tests::Tmp, Arc<App>, String, String) {
    let root = crate::pipeline::tests::tmp("ptrail");
    let (data, ws, other) = (root.join("data"), root.join("ws"), root.join("other"));
    for d in [&data, &ws, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (ws, other) = (ws.to_string_lossy().to_string(), other.to_string_lossy().to_string());
    let state = json!({"workspace": ws, "open_workspaces": [ws, other],
        "projects": {ws.clone(): {"paused": true}, other.clone(): {"paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    (root, app, ws, other)
}

/// Pipeline `pid` of `ws` with stages a (user gate) and b, items `(id, a status, b status,
/// a's agent)`. Written to the file too.
fn man(ws: &str, pid: &str, items: &[(&str, &str, &str, &str)]) -> Manifest {
    let its: Vec<Value> = items.iter().map(|(id, a, b, agent)| json!({"id": id, "stages": {
        "a": {"status": a, "agent": agent, "outputs": ["out/a.txt"]},
        "b": {"status": b, "agent": "voice-1"}}})).collect();
    let v = json!({"schema": crate::pipeline::SCHEMA, "id": pid, "title": "P",
        "stages": [{"id": "a", "label": "Script", "gate": "user"}, {"id": "b", "label": "Voice"}], "items": its});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(Path::new(ws).join("out")).unwrap();
    std::fs::write(Path::new(ws).join("out/a.txt"), "take 1").unwrap();
    std::fs::write(dir.join(format!("{pid}.json")), v.to_string()).unwrap();
    let p = crate::pipeline::load(Path::new(ws), pid).unwrap();
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    p.manifest.unwrap()
}

/// One scan's look at pipeline `pid` at the time `t` (the scan's order: observe, then the trail).
fn look(app: &App, ws: &str, pid: &str, m: &Manifest, t: f64) {
    app.pipeline_floors(ws, pid, m);
    app.pipeline_observe(ws, pid, m);
    app.pipeline_trail_observe_at(ws, pid, m, t);
}

fn trail(app: &App, ws: &str, pid: &str, m: &Manifest) -> Value {
    app.pipeline_trail(ws, pid, m)
}

fn writes() -> usize {
    WRITES.with(|n| n.get())
}

fn reads() -> usize {
    READS.with(|n| n.get())
}

fn removes() -> usize {
    REMOVES.with(|n| n.get())
}

fn seen_keys(app: &App) -> Vec<String> {
    let mut k: Vec<String> = app.store.lock().unwrap().pipeline_trail_seen.keys().cloned().collect();
    k.sort();
    k
}

#[test]
fn transitions_are_recorded_in_order_with_the_app_clock() {
    let (_root, app, ws, _) = setup();
    let m = man(&ws, "p", &[("i", "todo", "todo", "writer-1")]);
    look(&app, &ws, "p", &m, 100.0);
    let m = man(&ws, "p", &[("i", "working", "todo", "writer-1")]);
    look(&app, &ws, "p", &m, 200.0);
    let m = man(&ws, "p", &[("i", "done", "working", "writer-1")]);
    look(&app, &ws, "p", &m, 300.0);
    assert_eq!(trail(&app, &ws, "p", &m), json!({"i": [
        {"at": 200.0, "stage": "a", "status": "working", "agent": "writer-1"},
        {"at": 300.0, "stage": "a", "status": "done", "agent": "writer-1"},
        {"at": 300.0, "stage": "b", "status": "working", "agent": "voice-1"}]}));
}

#[test]
fn the_first_look_records_nothing_and_an_unchanged_scan_writes_nothing() {
    let (_root, app, ws, _) = setup();
    let m = man(&ws, "p", &[("i", "done", "working", "writer-1")]);
    let w0 = writes();
    look(&app, &ws, "p", &m, 100.0);
    look(&app, &ws, "p", &m, 200.0);
    assert_eq!(trail(&app, &ws, "p", &m), json!({}));
    assert_eq!(writes(), w0, "nothing changed: nothing written");
    let r0 = reads();
    look(&app, &ws, "p", &m, 250.0);
    assert_eq!(reads(), r0, "nothing changed: the trail file isn't even read");
    assert!(!app.paths.data_dir.join(DIR).exists(), "no trail file for a pipeline with no events");
    // A restart forgets the seen statuses: its first look records nothing either.
    app.store.lock().unwrap().pipeline_trail_seen.clear();
    let m = man(&ws, "p", &[("i", "review", "done", "writer-1")]);
    look(&app, &ws, "p", &m, 300.0);
    assert_eq!(trail(&app, &ws, "p", &m), json!({}));
    // A change in a scan is written once, however many cells changed.
    let m = man(&ws, "p", &[("i", "done", "redo", "writer-1"), ("j", "todo", "todo", "writer-1")]);
    let w1 = writes();
    look(&app, &ws, "p", &m, 400.0);
    assert_eq!(writes(), w1 + 1);
    assert_eq!(trail(&app, &ws, "p", &m)["i"].as_array().unwrap().len(), 2);
}

/// Pipeline `pid` of `ws` (stages a, b) with `items` as given: cells may be missing.
fn man_raw(ws: &str, pid: &str, items: Value) -> Manifest {
    let v = json!({"schema": crate::pipeline::SCHEMA, "id": pid, "title": "P",
        "stages": [{"id": "a", "label": "Script", "gate": "user"}, {"id": "b", "label": "Voice"}], "items": items});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{pid}.json")), v.to_string()).unwrap();
    let p = crate::pipeline::load(Path::new(ws), pid).unwrap();
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    p.manifest.unwrap()
}

/// Live-pass P23: an agent's first update of a stage creates its cell (`pipeline_update`):
/// for an item already seen, the missing cell was "todo", so that first status is a change.
#[test]
fn a_seen_items_first_update_of_a_stage_is_recorded() {
    let (_root, app, ws, _) = setup();
    let m = man_raw(&ws, "p", json!([{"id": "i", "stages": {"a": {"status": "done", "agent": "writer-1"}}}, {"id": "e"}]));
    look(&app, &ws, "p", &m, 100.0);
    // i starts b; e (seen with no cells at all) starts a; n is new: its first look records nothing.
    let m = man_raw(&ws, "p", json!([
        {"id": "i", "stages": {"a": {"status": "done", "agent": "writer-1"}, "b": {"status": "working", "agent": "voice-1"}}},
        {"id": "e", "stages": {"a": {"status": "working", "agent": "writer-2"}}},
        {"id": "n", "stages": {"a": {"status": "working", "agent": "writer-3"}}}]));
    look(&app, &ws, "p", &m, 200.0);
    assert_eq!(trail(&app, &ws, "p", &m), json!({
        "i": [{"at": 200.0, "stage": "b", "status": "working", "agent": "voice-1"}],
        "e": [{"at": 200.0, "stage": "a", "status": "working", "agent": "writer-2"}]}));
    // A missing cell first seen as "todo" is no change.
    let m2 = man_raw(&ws, "p", json!([
        {"id": "i", "stages": {"a": {"status": "done"}, "b": {"status": "working", "agent": "voice-1"}}},
        {"id": "e", "stages": {"a": {"status": "working", "agent": "writer-2"}}},
        {"id": "n", "stages": {"a": {"status": "working"}, "b": {"status": "todo"}}}]));
    look(&app, &ws, "p", &m2, 250.0);
    assert!(trail(&app, &ws, "p", &m2).get("n").is_none());
    // After a restart, a seen item's new cell is a first look again: nothing.
    app.store.lock().unwrap().pipeline_trail_seen.clear();
    let m3 = man_raw(&ws, "p", json!([
        {"id": "i", "stages": {"a": {"status": "done"}, "b": {"status": "working"}}},
        {"id": "e", "stages": {"a": {"status": "working"}, "b": {"status": "working"}}},
        {"id": "n", "stages": {"a": {"status": "working"}, "b": {"status": "todo"}}}]));
    look(&app, &ws, "p", &m3, 300.0);
    assert_eq!(trail(&app, &ws, "p", &m3), trail(&app, &ws, "p", &m), "a restart records nothing");
}

#[test]
fn an_agent_that_is_not_a_checked_id_is_dropped() {
    let (_root, app, ws, _) = setup();
    let bad = "writer 1\n## [x](http://evil) <img src=x>";
    let m = man(&ws, "p", &[("i", "todo", "todo", bad)]);
    look(&app, &ws, "p", &m, 100.0);
    let m = man(&ws, "p", &[("i", "working", "todo", bad)]);
    look(&app, &ws, "p", &m, 200.0);
    assert_eq!(trail(&app, &ws, "p", &m), json!({"i": [{"at": 200.0, "stage": "a", "status": "working"}]}));
    let file = std::fs::read_to_string(app.trail_path(&ws, "p")).unwrap();
    for s in ["evil", "writer 1", "Script", "out/a.txt"] {
        assert!(!file.contains(s), "the trail file holds {s:?}: {file}");
    }
}

#[test]
fn at_most_thirty_events_per_item_newest_kept() {
    let (_root, app, ws, _) = setup();
    for n in 0..40 {
        let a = if n % 2 == 0 { "working" } else { "review" };
        let m = man(&ws, "p", &[("i", a, "todo", "writer-1")]);
        look(&app, &ws, "p", &m, f64::from(n));
    }
    let m = man(&ws, "p", &[("i", "review", "todo", "writer-1")]);
    let ev = trail(&app, &ws, "p", &m)["i"].as_array().unwrap().clone();
    assert_eq!(ev.len(), MAX_PER_ITEM);
    assert_eq!(ev[0]["at"], json!(10.0));
    assert_eq!(ev[MAX_PER_ITEM - 1]["at"], json!(39.0));
}

#[test]
fn a_trail_file_stays_under_256_kb_oldest_events_dropped() {
    let (_root, app, ws, _) = setup();
    let long = "w".repeat(64);
    let ids: Vec<String> = (0..300).map(|i| format!("{i:0>64}")).collect();
    let mk = |a: &str| -> Manifest {
        let items: Vec<(&str, &str, &str, &str)> = ids.iter().map(|i| (i.as_str(), a, "todo", long.as_str())).collect();
        man(&ws, "p", &items)
    };
    let mut m = mk("todo");
    for n in 1..=31 {
        look(&app, &ws, "p", &m, f64::from(n));
        m = mk(if n % 2 == 0 { "working" } else { "review" });
    }
    look(&app, &ws, "p", &m, 32.0);
    let len = std::fs::metadata(app.trail_path(&ws, "p")).unwrap().len();
    assert!(len as usize <= MAX_BYTES, "trail file is {len} bytes");
    let t = trail(&app, &ws, "p", &m);
    let all: Vec<f64> = t.as_object().unwrap().values().flat_map(|v| v.as_array().unwrap().iter().map(|e| e["at"].as_f64().unwrap())).collect();
    assert!(all.len() > 100, "the cap keeps what fits ({} events)", all.len());
    assert!(all.iter().all(|&a| a > 2.0), "the oldest events went first");
    for id in &ids {
        assert_eq!(t[id].as_array().unwrap().last().unwrap()["at"], json!(32.0), "the newest event of {id} is kept");
    }
}

#[test]
fn two_workspaces_with_the_same_pipeline_id_keep_separate_trails() {
    let (_root, app, ws, other) = setup();
    let m = man(&ws, "p", &[("i", "todo", "todo", "writer-1")]);
    let o = man(&other, "p", &[("i", "todo", "todo", "writer-2")]);
    look(&app, &ws, "p", &m, 1.0);
    look(&app, &other, "p", &o, 1.0);
    let m = man(&ws, "p", &[("i", "working", "todo", "writer-1")]);
    look(&app, &ws, "p", &m, 2.0);
    let o = man(&other, "p", &[("i", "todo", "working", "writer-2")]);
    look(&app, &other, "p", &o, 3.0);
    assert_eq!(trail(&app, &ws, "p", &m), json!({"i": [{"at": 2.0, "stage": "a", "status": "working", "agent": "writer-1"}]}));
    assert_eq!(trail(&app, &other, "p", &o), json!({"i": [{"at": 3.0, "stage": "b", "status": "working", "agent": "voice-1"}]}));
    assert_ne!(app.trail_path(&ws, "p"), app.trail_path(&other, "p"));
}

#[tokio::test]
async fn a_decision_appears_with_its_source_and_no_note() {
    let (_root, app, ws, _) = setup();
    let m = man(&ws, "p", &[("i", "review", "todo", "writer-1")]);
    let p = crate::pipeline::load(Path::new(&ws), "p").unwrap();
    let fp = app.pipeline_board(&ws, "p", &p)["cells"]["i/a"]["fingerprint"].as_str().unwrap_or("").to_string();
    app.pipeline_decide(&crate::test_seal(), &json!({"pipeline": "p", "item": "i", "stage": "a", "verdict": "approve", "fingerprint": fp, "note": "secret-note-words"})).unwrap();
    let t = trail(&app, &ws, "p", &m);
    let ev = t["i"].as_array().unwrap();
    assert_eq!(ev.len(), 1);
    assert_eq!((ev[0]["stage"].clone(), ev[0]["verdict"].clone(), ev[0]["source"].clone()), (json!("a"), json!("approved"), json!("window")));
    assert!(ev[0]["at"].as_f64().unwrap() > 0.0);
    let file = std::fs::read_to_string(app.trail_path(&ws, "p")).unwrap();
    assert!(!file.contains("secret-note-words"), "no notes in the trail: {file}");
}

#[test]
fn items_no_longer_in_the_file_are_dropped() {
    let (_root, app, ws, _) = setup();
    let m = man(&ws, "p", &[("i", "todo", "todo", "writer-1"), ("j", "todo", "todo", "writer-1")]);
    look(&app, &ws, "p", &m, 1.0);
    let m = man(&ws, "p", &[("i", "working", "todo", "writer-1"), ("j", "working", "todo", "writer-1")]);
    look(&app, &ws, "p", &m, 2.0);
    let m = man(&ws, "p", &[("i", "working", "todo", "writer-1")]);
    look(&app, &ws, "p", &m, 3.0);
    let file: Value = serde_json::from_slice(&std::fs::read(app.trail_path(&ws, "p")).unwrap()).unwrap();
    assert_eq!(file.as_object().unwrap().keys().collect::<Vec<_>>(), vec!["i"]);
}

#[test]
fn a_removed_pipeline_loses_its_trail_on_the_next_scan_other_workspaces_untouched() {
    let (_root, app, ws, other) = setup();
    let flip = |w: &str, pid: &str| {
        man(w, pid, &[("i", "todo", "todo", "writer-1")]);
        app.pipeline_scan(w);
        man(w, pid, &[("i", "working", "todo", "writer-1")]);
        app.pipeline_scan(w);
    };
    flip(&ws, "p");
    flip(&ws, "q");
    flip(&other, "q");
    for (w, pid) in [(&ws, "p"), (&ws, "q"), (&other, "q")] {
        assert!(app.trail_path(w, pid).exists(), "{w} {pid} has a trail");
    }
    std::fs::remove_file(Path::new(&ws).join(".orchestrator/pipelines/q.json")).unwrap();
    app.pipeline_scan(&ws);
    assert!(!app.trail_path(&ws, "q").exists(), "the removed pipeline's trail is deleted");
    assert!(app.trail_path(&ws, "p").exists(), "the workspace's other pipeline keeps its trail");
    assert!(app.trail_path(&other, "q").exists(), "another workspace's trail is untouched");
    // Only files in the trail folder, named from a floor key.
    let names: Vec<String> = std::fs::read_dir(app.paths.data_dir.join(DIR)).unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|n| n.len() == 37 && n.ends_with(".json")), "{names:?}");
}

#[test]
fn the_seen_statuses_forget_removed_pipelines_and_workspaces_no_longer_scanned() {
    let (_root, app, ws, other) = setup();
    man(&ws, "p", &[("i", "todo", "todo", "writer-1")]);
    man(&ws, "q", &[("i", "todo", "todo", "writer-1")]);
    man(&other, "r", &[("i", "todo", "todo", "writer-1")]);
    app.pipeline_scan(&ws);
    app.pipeline_scan(&other);
    let key = |w: &str, id: &str| pd::floor_key(w, id);
    assert_eq!(seen_keys(&app).len(), 3);
    std::fs::remove_file(Path::new(&ws).join(".orchestrator/pipelines/q.json")).unwrap();
    app.pipeline_scan(&ws);
    assert!(!seen_keys(&app).contains(&key(&ws, "q")), "a removed pipeline is forgotten");
    // The ETA's seen map forgets a workspace not scanned for a day; the trail's follows it.
    app.store.lock().unwrap().pipeline_seen.remove(&key(&other, "r"));
    app.pipeline_scan(&ws);
    assert_eq!(seen_keys(&app), vec![key(&ws, "p")], "a workspace no longer scanned is forgotten");
}

#[test]
fn no_trail_without_a_gate_floor_when_the_floors_are_full() {
    let (_root, app, ws, _) = setup();
    {
        let mut st = app.store.lock().unwrap();
        for n in 0..pd::MAX_FLOOR_PIPELINES {
            st.pipeline_floors.insert(format!("elsewhere|f{n}"), Default::default());
        }
    }
    man(&ws, "p", &[("i", "todo", "todo", "writer-1")]);
    app.pipeline_scan(&ws);
    man(&ws, "p", &[("i", "working", "todo", "writer-1")]);
    app.pipeline_scan(&ws);
    assert!(!app.trail_path(&ws, "p").exists(), "a trail the prune couldn't find later is never written");
}

#[test]
fn the_prune_tries_each_gone_trail_once_until_it_is_written_again() {
    let (_root, app, ws, _) = setup();
    let flip = |pid: &str| {
        man(&ws, pid, &[("i", "todo", "todo", "writer-1")]);
        app.pipeline_scan(&ws);
        man(&ws, pid, &[("i", "working", "todo", "writer-1")]);
        app.pipeline_scan(&ws);
    };
    flip("p");
    flip("q");
    let q = Path::new(&ws).join(".orchestrator/pipelines/q.json");
    std::fs::remove_file(&q).unwrap();
    let r0 = removes();
    app.pipeline_scan(&ws);
    app.pipeline_scan(&ws);
    assert_eq!(removes(), r0 + 1, "one removal, not one per scan");
    assert!(!app.trail_path(&ws, "q").exists());
    // Back, with a trail again, then gone again: removed again.
    flip("q");
    assert!(app.trail_path(&ws, "q").exists());
    std::fs::remove_file(&q).unwrap();
    app.pipeline_scan(&ws);
    assert!(!app.trail_path(&ws, "q").exists());
    assert_eq!(removes(), r0 + 2);
}

/// Static (P22/P23): every agent string reaches the page as text, and the cast strip opens
/// a thread through the existing side pane, never a send path of its own.
#[test]
fn trail_and_cast_ui_use_no_html_sinks_and_cast_sends_nothing() {
    for (name, js) in [("pipe_trail.js", include_str!("../../ui/pipe_trail.js")), ("pipe_cast.js", include_str!("../../ui/pipe_cast.js"))] {
        for sink in [".innerHTML", ".outerHTML", ".insertAdjacentHTML", "document.write("] {
            assert!(!js.contains(sink), "{name} uses {sink}");
        }
    }
    let cast = include_str!("../../ui/pipe_cast.js");
    assert!(!cast.contains("ipcCall("), "pipe_cast.js has its own IPC path");
    assert!(cast.contains("openSide("), "pipe_cast.js opens the role's thread in the side pane");
    assert!(include_str!("../../ui/pipe_trail.js").contains("PIPE_HOOKS.card.push("), "pipe_trail.js uses the card hook");
}
