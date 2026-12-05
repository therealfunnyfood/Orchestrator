//! Tests for the output-folder watch (P3) (docs/pipeline-wave4-plan.md Slice 2). Owned by Slice 2.
//! Nothing here shows on screen; the only child process (`mklink /J`) runs with no window.

use super::*;
use crate::local_setup::tests::junction;
use serde_json::json;

/// A test app (its workspace paused, so nothing runs) with its data dir beside the
/// workspace. The first value is the scratch root (deleted when dropped): bind it first.
fn setup() -> (crate::pipeline::tests::Tmp, Arc<App>, String) {
    let root = crate::pipeline::tests::tmp("pwatch");
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let app = app_at(&root, &ws);
    (root, app, ws)
}

/// A new `App` on `root/data` (the same data dir: an app restart).
fn app_at(root: &Path, ws: &str) -> Arc<App> {
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws: {"kind": "business", "paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40))
}

/// Pipeline `p`: stage `a` (`stage` merged in) writing to `o/{item}`; `items` with statuses.
fn pipe(ws: &str, stage: Value, items: &[(&str, &str)]) {
    let mut s = json!({"id": "a", "label": "A", "output_dir": "o/{item}", "gate": "user"});
    s.as_object_mut().unwrap().extend(stage.as_object().unwrap().clone());
    let its: Vec<Value> = items.iter().map(|(i, _)| json!({"id": i, "title": i})).collect();
    let ups: Vec<Value> = items.iter().filter(|(_, st)| *st != "todo").map(|(i, st)| json!({"item": i, "stage": "a", "status": st})).collect();
    pipeline::update(Path::new(ws), &json!({"pipeline": "p", "title": "P", "stages": [s], "items": its, "updates": ups})).unwrap();
    for (i, _) in items {
        std::fs::create_dir_all(Path::new(ws).join("o").join(i)).unwrap();
    }
}

fn load(ws: &str) -> Manifest {
    pipeline::load(Path::new(ws), "p").unwrap().manifest.unwrap()
}

fn outs(ws: &str, item: &str) -> Vec<String> {
    load(ws).items.iter().find(|i| i.id == item).and_then(|i| i.stages.get("a")).map(|s| s.outputs.clone()).unwrap_or_default()
}

/// Set `p`'s modified time `secs` seconds back (doesn't touch its folder).
fn age(p: &Path, secs: u64) {
    let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
}

/// A settled file `rel` in the workspace.
fn put(ws: &str, rel: &str) -> PathBuf {
    let p = Path::new(ws).join(rel);
    std::fs::write(&p, "x").unwrap();
    age(&p, 60);
    p
}

fn dir_mtime(ws: &str, rel: &str) -> SystemTime {
    std::fs::metadata(Path::new(ws).join(rel)).unwrap().modified().unwrap()
}

fn agent_sets(ws: &str, item: &str, outputs: Value) {
    pipeline::update(Path::new(ws), &json!({"pipeline": "p", "updates": [{"item": item, "stage": "a", "outputs": outputs}]})).unwrap();
}

#[tokio::test]
async fn a_new_png_in_a_working_cells_folder_is_added_once() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/a.png");
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png"]);
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png"], "not added twice");
    let m = load(&ws);
    assert_eq!(app.pipeline_extras(&ws, "p", &m)["watch"], json!({"i1": {"a": ["o/i1/a.png"]}}), "the board's mark");
    assert_eq!(load(&ws).items[0].stages["a"].status, "working", "status untouched");
}

#[tokio::test]
async fn done_todo_failed_and_skipped_cells_are_untouched() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "done"), ("i2", "todo"), ("i3", "failed"), ("i4", "skipped"), ("i5", "review"), ("i6", "redo")]);
    for i in ["i1", "i2", "i3", "i4", "i5", "i6"] {
        put(&ws, &format!("o/{i}/a.png"));
    }
    app.pipeline_scan(&ws);
    for i in ["i1", "i2", "i3", "i4"] {
        assert!(outs(&ws, i).is_empty(), "{i}");
    }
    assert_eq!(outs(&ws, "i5"), ["o/i5/a.png"]);
    assert_eq!(outs(&ws, "i6"), ["o/i6/a.png"]);
    assert_eq!(app.watch_counts(&ws).0, 2, "only the review and redo folders listed");
}

/// A folder without `{item}` is shared by every item: never watched.
#[tokio::test]
async fn a_shared_folder_is_not_watched() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({"output_dir": "shared"}), &[("i1", "working"), ("i2", "working")]);
    std::fs::create_dir_all(Path::new(&ws).join("shared")).unwrap();
    put(&ws, "shared/a.png");
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty() && outs(&ws, "i2").is_empty());
    assert_eq!(app.watch_counts(&ws), (0, 0), "not even listed");
}

#[tokio::test]
async fn linked_files_and_a_refused_folder_add_nothing() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working"), ("i2", "working")]);
    let elsewhere = Path::new(&ws).join("x");
    std::fs::create_dir_all(&elsewhere).unwrap();
    // A hard link: a second name for any file.
    put(&ws, "x/h.png");
    std::fs::hard_link(elsewhere.join("h.png"), Path::new(&ws).join("o/i1/h.png")).unwrap();
    // A symlink (only where this account may make one).
    let sym = std::os::windows::fs::symlink_file(elsewhere.join("h.png"), Path::new(&ws).join("o/i1/s.png")).is_ok();
    // i2's folder is a junction (checked_dir refuses it): never listed.
    std::fs::remove_dir(Path::new(&ws).join("o").join("i2")).unwrap();
    std::fs::create_dir_all(elsewhere.join("j")).unwrap();
    put(&ws, "x/j/a.png");
    junction(&Path::new(&ws).join("o").join("i2"), &elsewhere.join("j"));
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "hard link (symlink made: {sym})");
    assert!(outs(&ws, "i2").is_empty());
    assert_eq!(app.watch_counts(&ws).0, 1, "only i1's folder listed");
}

#[tokio::test]
async fn temp_hidden_unknown_off_kind_and_subfolder_files_are_skipped() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({"kinds": ["image"]}), &[("i1", "working")]);
    for n in ["a.tmp", "b.png.part", "c.crdownload", "~$d.png", ".e.png", "f.bin", "g.txt"] {
        put(&ws, &format!("o/i1/{n}"));
    }
    std::fs::create_dir_all(Path::new(&ws).join("o/i1/sub")).unwrap();
    put(&ws, "o/i1/sub/h.png");
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "{:?}", outs(&ws, "i1"));
    assert_eq!(app.watch_counts(&ws).1, 0, "nothing opened");
}

/// A file still being written is skipped, and its folder read again even though the folder
/// itself doesn't change when the file settles.
#[tokio::test]
async fn a_young_file_is_taken_on_a_later_scan_with_the_folder_untouched() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    let p = Path::new(&ws).join("o/i1/a.png");
    std::fs::write(&p, "x").unwrap();
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "young: not yet");
    assert_eq!(app.watch_counts(&ws).1, 0, "young in the listing: not even opened");
    let before = dir_mtime(&ws, "o/i1");
    age(&p, 60);
    assert_eq!(dir_mtime(&ws, "o/i1"), before, "the folder is unchanged");
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png"]);
}

#[tokio::test]
async fn an_unchanged_folder_isnt_read_again_and_a_changed_one_is() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/a.png");
    app.pipeline_scan(&ws);
    app.pipeline_scan(&ws);
    app.pipeline_scan(&ws);
    // The add itself doesn't touch the folder: one listing.
    assert_eq!(app.watch_counts(&ws).0, 1);
    put(&ws, "o/i1/b.png");
    app.pipeline_scan(&ws);
    assert_eq!(app.watch_counts(&ws).0, 2);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png", "o/i1/b.png"]);
}

#[tokio::test]
async fn names_already_listed_are_never_opened() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/a.png");
    put(&ws, "o/i1/b.png");
    put(&ws, "o/i1/c.json");
    pipeline::update(Path::new(&ws), &json!({"pipeline": "p", "updates": [{"item": "i1", "stage": "a",
        "outputs": ["O\\i1\\A.png"], "check": {"result": "pass", "evidence": "o/i1/c.json"}}]})).unwrap();
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["O\\i1\\A.png", "o/i1/b.png"]);
    assert_eq!(app.watch_counts(&ws).1, 1, "only b.png opened");
}

/// 101 folders: the 101st waits for the next scan.
#[tokio::test]
async fn the_101st_folder_waits_for_the_next_scan() {
    let (_root, app, ws) = setup();
    let ids: Vec<String> = (0..101).map(|i| format!("i{i:03}")).collect();
    let items: Vec<(&str, &str)> = ids.iter().map(|i| (i.as_str(), "working")).collect();
    pipe(&ws, json!({}), &items);
    for i in &ids {
        put(&ws, &format!("o/{i}/a.png"));
    }
    app.pipeline_scan(&ws);
    assert_eq!(ids.iter().filter(|i| !outs(&ws, i).is_empty()).count(), 100);
    assert!(outs(&ws, "i100").is_empty());
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i100"), ["o/i100/a.png"]);
}

/// 1,050 candidates: 1,000 opened in a scan (the budget runs out inside a folder), the rest
/// on the next.
#[tokio::test]
async fn the_1001st_candidate_waits_for_the_next_scan() {
    let (_root, app, ws) = setup();
    let ids: Vec<String> = (0..11).map(|i| format!("i{i:02}")).collect();
    let items: Vec<(&str, &str)> = ids.iter().map(|i| (i.as_str(), "working")).collect();
    pipe(&ws, json!({}), &items);
    for (k, i) in ids.iter().enumerate() {
        for n in 0..if k == 0 { 50 } else { 100 } {
            put(&ws, &format!("o/{i}/f{n:03}.png"));
        }
    }
    app.pipeline_scan(&ws);
    let total = |ws: &str| ids.iter().map(|i| outs(ws, i).len()).sum::<usize>();
    assert_eq!(total(&ws), 1000);
    assert_eq!(outs(&ws, "i10").len(), 50, "cut inside i10's folder");
    assert_eq!(app.watch_counts(&ws).1, 1000);
    app.pipeline_scan(&ws);
    assert_eq!(total(&ws), 1050);
}

/// A pipeline before a cut scan's cursor gets its turn once the round ends, however big the
/// pipeline at the cursor is.
#[tokio::test]
async fn a_big_pipeline_doesnt_starve_the_others() {
    let (_root, app, ws) = setup();
    let ids: Vec<String> = (0..150).map(|i| format!("i{i:03}")).collect();
    let items: Vec<(&str, &str)> = ids.iter().map(|i| (i.as_str(), "working")).collect();
    pipe(&ws, json!({}), &items);
    pipeline::update(Path::new(&ws), &json!({"pipeline": "a", "stages": [{"id": "a", "output_dir": "small/{item}"}],
        "items": [{"id": "x"}], "updates": [{"item": "x", "stage": "a", "status": "working"}]})).unwrap();
    std::fs::create_dir_all(Path::new(&ws).join("small/x")).unwrap();
    app.pipeline_scan(&ws);
    put(&ws, "small/x/a.png");
    for _ in 0..3 {
        app.pipeline_scan(&ws);
    }
    let m = pipeline::load(Path::new(&ws), "a").unwrap().manifest.unwrap();
    assert_eq!(m.items[0].stages["a"].outputs, ["small/x/a.png"]);
}

/// At most 500 entries of a folder are read: a 501st (last by name) is never seen.
#[tokio::test]
async fn the_501st_entry_is_not_read() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    for n in 0..500 {
        put(&ws, &format!("o/i1/a{n:03}.bin"));
    }
    put(&ws, "o/i1/z.png");
    app.pipeline_scan(&ws);
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty());
}

/// The file is re-read under the lock: an agent's update after the scan read it is kept,
/// and nothing is replaced.
#[tokio::test]
async fn an_agents_update_in_between_is_kept() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    agent_sets(&ws, "i1", json!(["o/i1/mine.txt"]));
    let stale = load(&ws);
    pipeline::update(Path::new(&ws), &json!({"pipeline": "p", "updates": [{"item": "i1", "stage": "a", "note": "agent", "outputs": ["o/i1/mine.txt", "o/i1/two.txt"]}]})).unwrap();
    put(&ws, "o/i1/a.png");
    let m2 = app.pipeline_watch(&ws, "p", &stale, &mut WatchBudget::default()).expect("added");
    let st = &load(&ws).items[0].stages["a"];
    assert_eq!(st.outputs, ["o/i1/mine.txt", "o/i1/two.txt", "o/i1/a.png"]);
    assert_eq!(st.note.as_deref(), Some("agent"));
    assert_eq!(m2.items[0].stages["a"].outputs, st.outputs);
}

/// `add_outputs` and `update` racing: every change of both survives (one lock).
#[tokio::test]
async fn concurrent_updates_and_adds_lose_nothing() {
    let (_root, _app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working"), ("i2", "working")]);
    let (w1, w2) = (ws.clone(), ws.clone());
    let adder = std::thread::spawn(move || {
        for n in 0..40 {
            pipeline::add_outputs(Path::new(&w1), "p", &[("i1".into(), "a".into(), vec![format!("o/i1/{n}.png")])]).unwrap();
        }
    });
    let agent = std::thread::spawn(move || {
        for n in 0..40 {
            pipeline::update(Path::new(&w2), &json!({"pipeline": "p", "updates": [{"item": "i2", "stage": "a", "note": format!("n{n}")}]})).unwrap();
        }
    });
    adder.join().unwrap();
    agent.join().unwrap();
    assert_eq!(outs(&ws, "i1").len(), 40);
    assert_eq!(load(&ws).items[1].stages["a"].note.as_deref(), Some("n39"));
}

#[test]
fn add_outputs_appends_only_to_watched_cells_and_caps() {
    let root = crate::pipeline::tests::tmp("pwatch-add");
    let ws = root.to_string_lossy().to_string();
    pipe(&ws, json!({}), &[("i1", "working"), ("i2", "done")]);
    agent_sets(&ws, "i1", json!(["o/i1/b.png"]));
    let r = pipeline::add_outputs(Path::new(&ws), "p", &[("i1".into(), "a".into(), vec!["O/I1/B.PNG".into(), "o/i1/c.png".into()]), ("i2".into(), "a".into(), vec!["o/i2/x.png".into()])]).unwrap();
    assert!(r.is_some());
    assert_eq!(outs(&ws, "i1"), ["o/i1/b.png", "o/i1/c.png"], "appended, deduped, nothing removed");
    assert!(outs(&ws, "i2").is_empty(), "a done cell takes nothing");
    assert!(pipeline::add_outputs(Path::new(&ws), "p", &[("i1".into(), "a".into(), vec!["o/i1/c.png".into()])]).unwrap().is_none(), "nothing new: no write");
    let many: Vec<String> = (0..150).map(|n| format!("o/i1/{n}.png")).collect();
    pipeline::add_outputs(Path::new(&ws), "p", &[("i1".into(), "a".into(), many)]).unwrap();
    assert_eq!(outs(&ws, "i1").len(), MAX_OUTPUTS);
}

/// The agent wins: a path it drops (one the app added, or its own) is never added again,
/// also by a new app on the same data dir.
#[tokio::test]
async fn a_removed_path_is_never_added_again_even_after_a_restart() {
    let (root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/a.png");
    put(&ws, "o/i1/mine.png");
    agent_sets(&ws, "i1", json!(["o/i1/mine.png"]));
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/mine.png", "o/i1/a.png"]);
    agent_sets(&ws, "i1", json!([]));
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "not re-added: {:?}", outs(&ws, "i1"));
    put(&ws, "o/i1/new.png");
    let again = app_at(&root, &ws);
    again.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/new.png"], "after a restart only the new file");
}

/// A new file in an approved cell's folder: it waits for the user again.
#[tokio::test]
async fn an_approved_cell_that_gains_a_file_waits_again() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "review")]);
    put(&ws, "o/i1/a.png");
    app.pipeline_scan(&ws);
    let cell = |app: &App| {
        let p = pipeline::load(Path::new(&ws), "p").unwrap();
        app.pipeline_board(&ws, "p", &p)["cells"]["i1/a"].clone()
    };
    let fp = cell(&app)["fingerprint"].as_str().unwrap().to_string();
    let r = app.pipeline_decide(&crate::test_seal(), &json!({"pipeline": "p", "item": "i1", "stage": "a", "verdict": "approve", "fingerprint": fp}));
    assert_eq!(r.unwrap()["state"], "approved");
    put(&ws, "o/i1/b.png");
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png", "o/i1/b.png"]);
    assert_eq!(cell(&app)["state"], "awaiting");
}

/// A pipeline removed from its folder: its state file goes on the next scan (also after a
/// restart); a broken pipeline keeps it; another workspace's file is never touched.
#[tokio::test]
async fn the_state_of_a_removed_pipeline_is_pruned() {
    let (root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/a.png");
    app.pipeline_scan(&ws);
    let data = root.join("data");
    let mine = state_path(&data, &ws, "p");
    assert!(mine.exists());
    let other_ws = root.join("other").to_string_lossy().to_string();
    let theirs = state_path(&data, &other_ws, "p");
    std::fs::write(&theirs, serde_json::to_vec(&Saved { key: pd::floor_key(&other_ws, "p"), ..Default::default() }).unwrap()).unwrap();
    let file = Path::new(&ws).join(crate::tasks::DIR).join(pipeline::SUBDIR).join("p.json");
    let text = std::fs::read(&file).unwrap();
    std::fs::write(&file, "{ broken").unwrap();
    app.pipeline_scan(&ws);
    assert!(mine.exists(), "a broken file keeps its state");
    std::fs::remove_file(&file).unwrap();
    app.pipeline_scan(&ws);
    assert!(!mine.exists(), "gone with its pipeline");
    assert!(theirs.exists(), "another workspace's file untouched");
    // After a restart (nothing in memory): the sweep finds it.
    std::fs::write(&file, &text).unwrap();
    app.pipeline_scan(&ws);
    assert!(mine.exists());
    std::fs::remove_file(&file).unwrap();
    app_at(&root, &ws).pipeline_scan(&ws);
    assert!(!mine.exists(), "swept after a restart");
    assert!(theirs.exists());
}

#[test]
fn the_ui_module_uses_no_html_sinks() {
    let js = include_str!("../../ui/pipe_watch.js");
    for sink in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write"] {
        assert!(!js.contains(sink), "{sink}");
    }
}

/// A state file that can't be trusted (unreadable, or another pipeline's) stops the watch for
/// that pipeline: its removed set is unknown, so nothing is added.
#[tokio::test]
async fn an_untrusted_state_file_stops_the_watch() {
    let (root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/a.png");
    let path = state_path(&root.join("data"), &ws, "p");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_vec(&Saved { key: pd::floor_key(&ws, "q"), ..Default::default() }).unwrap()).unwrap();
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "another pipeline's file");
    std::fs::write(&path, "{ broken").unwrap();
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "unreadable");
}

/// Set a folder's modified time back to `t` (a coarse clock: a change inside one tick).
fn set_dir_mtime(p: &Path, t: SystemTime) {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS (needed to open a folder).
    let f = std::fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(p).unwrap();
    f.set_modified(t).unwrap();
}

/// review-w4-s2 MED-1: a file still held open by its writer: the listing shows the time it
/// had before the write, the open handle the real one. Not taken until the handle says it
/// settled, and its folder (unchanged when the writer closes) is read again.
#[tokio::test]
async fn a_file_still_being_written_is_not_taken_until_it_settles() {
    use std::io::Write;
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    let p = put(&ws, "o/i1/a.png");
    let dir = Path::new(&ws).join("o").join("i1");
    let before = dir_mtime(&ws, "o/i1");
    let mut w = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    w.write_all(&[0u8; 4096]).unwrap();
    w.flush().unwrap();
    set_dir_mtime(&dir, before);
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "taken while still being written");
    drop(w);
    set_dir_mtime(&dir, before);
    age(&p, 60);
    set_dir_mtime(&dir, before);
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png"], "taken once settled, the folder unchanged");
}

/// review-w4-s2 LOW-6: a temp file (renamed later) keeps its folder pending, so a change the
/// folder's clock didn't see is still found.
#[tokio::test]
async fn a_temp_file_keeps_its_folder_pending() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    let dir = Path::new(&ws).join("o").join("i1");
    put(&ws, "o/i1/a.png.part");
    app.pipeline_scan(&ws);
    let before = dir_mtime(&ws, "o/i1");
    std::fs::rename(dir.join("a.png.part"), dir.join("a.png")).unwrap();
    set_dir_mtime(&dir, before);
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png"]);
}

/// review-w4-s2 LOW-5: a folder with more files than the stage has room for stays pending:
/// when the agent frees room, the rest are taken though the folder didn't change.
#[tokio::test]
async fn a_full_stage_leaves_its_folder_pending() {
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    for n in 0..101 {
        put(&ws, &format!("o/i1/f{n:03}.png"));
    }
    app.pipeline_scan(&ws);
    let mut o = outs(&ws, "i1");
    assert_eq!(o.len(), MAX_OUTPUTS);
    o.pop();
    agent_sets(&ws, "i1", json!(o));
    app.pipeline_scan(&ws);
    let now = outs(&ws, "i1");
    assert_eq!(now.len(), MAX_OUTPUTS);
    assert_eq!(now.last().map(String::as_str), Some("o/i1/f100.png"), "the 101st, not the one the agent dropped");
}

/// review-w4-s2 LOW-3: a scan holding an older copy of the manifest doesn't mark an output
/// that is still listed as removed (the watch re-reads the file under its lock).
#[tokio::test]
async fn an_older_manifest_copy_doesnt_remove_a_listed_output() {
    let (root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    put(&ws, "o/i1/y.png");
    let old = load(&ws);
    agent_sets(&ws, "i1", json!(["o/i1/y.png"]));
    app.pipeline_scan(&ws);
    app.pipeline_watch(&ws, "p", &old, &mut WatchBudget::default());
    let s = read_state(&state_path(&root.join("data"), &ws, "p")).unwrap().unwrap();
    assert!(s.cells["i1"]["a"].removed.is_empty(), "{:?}", s.cells["i1"]["a"].removed);
}

/// review-w4-s2 LOW-4: two overlapping scans have their own budgets, and one that ends
/// without running out doesn't clear the cursor the other one left.
#[tokio::test]
async fn overlapping_scans_keep_their_own_budget_and_the_cursor() {
    let (_root, app, ws) = setup();
    let ids: Vec<String> = (0..150).map(|i| format!("i{i:03}")).collect();
    let items: Vec<(&str, &str)> = ids.iter().map(|i| (i.as_str(), "working")).collect();
    pipe(&ws, json!({}), &items);
    pipeline::update(Path::new(&ws), &json!({"pipeline": "q", "stages": [{"id": "a", "output_dir": "small/{item}"}],
        "items": [{"id": "x"}], "updates": [{"item": "x", "stage": "a", "status": "working"}]})).unwrap();
    std::fs::create_dir_all(Path::new(&ws).join("small/x")).unwrap();
    let (p, q) = (load(&ws), pipeline::load(Path::new(&ws), "q").unwrap().manifest.unwrap());
    let good = vec!["p".to_string(), "q".to_string()];
    // Scan B starts (q's folder still empty); scan A runs out; B, on its own budget, still
    // lists q; B ends without running out: A's cursor stays, and A's prune keeps it.
    let (mut a, mut b) = (WatchBudget::default(), WatchBudget::default());
    app.pipeline_watch(&ws, "q", &q, &mut b);
    app.pipeline_watch(&ws, "p", &p, &mut a);
    assert!(app.watch_cursor(&ws).is_some(), "A ran out");
    put(&ws, "small/x/a.png");
    assert!(app.pipeline_watch(&ws, "q", &q, &mut b).is_some(), "B's own budget");
    app.pipeline_watch_prune(&ws, &good, &b);
    assert_eq!(app.watch_cursor(&ws), Some(("p".to_string(), 100)), "B's prune keeps A's cursor");
    app.pipeline_watch_prune(&ws, &good, &a);
    assert_eq!(app.watch_cursor(&ws), Some(("p".to_string(), 100)), "A ran out: its cursor stays");
}

/// review-w4-s2 MED-2: a state file is read at most `MAX_STATE` bytes and must be a regular file.
#[test]
fn read_state_refuses_big_files_and_folders() {
    let root = crate::pipeline::tests::tmp("pwatch-state");
    let big = root.join("big.json");
    std::fs::write(&big, vec![b' '; MAX_STATE + 1]).unwrap();
    assert!(read_state(&big).is_err());
    std::fs::create_dir_all(root.join("dir.json")).unwrap();
    assert!(read_state(&root.join("dir.json")).is_err());
    assert!(matches!(read_state(&root.join("none.json")), Ok(None)));
    // A link to a good state file is refused (only where this account may make one).
    let good = root.join("good.json");
    std::fs::write(&good, serde_json::to_vec(&Saved::default()).unwrap()).unwrap();
    assert!(matches!(read_state(&good), Ok(Some(_))));
    if std::os::windows::fs::symlink_file(&good, root.join("link.json")).is_ok() {
        assert!(read_state(&root.join("link.json")).is_err());
    }
}

/// review-w4-s2 MED-1: a writer that shares nothing (the file can't be opened yet): its
/// folder is read again, and the file taken once it settles, the folder unchanged.
#[tokio::test]
async fn a_file_that_cant_be_opened_yet_is_tried_again() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_root, app, ws) = setup();
    pipe(&ws, json!({}), &[("i1", "working")]);
    let p = put(&ws, "o/i1/a.png");
    let dir = Path::new(&ws).join("o").join("i1");
    let before = dir_mtime(&ws, "o/i1");
    let w = std::fs::OpenOptions::new().write(true).share_mode(0).open(&p).unwrap();
    set_dir_mtime(&dir, before);
    app.pipeline_scan(&ws);
    assert!(outs(&ws, "i1").is_empty(), "can't be opened: not taken");
    drop(w);
    age(&p, 60);
    set_dir_mtime(&dir, before);
    app.pipeline_scan(&ws);
    assert_eq!(outs(&ws, "i1"), ["o/i1/a.png"]);
}

/// p: 150 working items; q (after p): one watched cell, its state file `q_state` (None: none).
fn big_p_and_q(ws: &str, root: &Path, q_state: Option<&str>) {
    let ids: Vec<String> = (0..150).map(|i| format!("i{i:03}")).collect();
    let items: Vec<(&str, &str)> = ids.iter().map(|i| (i.as_str(), "working")).collect();
    pipe(ws, json!({}), &items);
    pipeline::update(Path::new(ws), &json!({"pipeline": "q", "stages": [{"id": "a", "output_dir": "small/{item}"}],
        "items": [{"id": "x"}], "updates": [{"item": "x", "stage": "a", "status": "working"}]})).unwrap();
    std::fs::create_dir_all(Path::new(ws).join("small/x")).unwrap();
    if let Some(text) = q_state {
        let path = state_path(&root.join("data"), ws, "q");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    put(ws, "o/i120/a.png");
}

/// rereview-w4-s2 MED-A: a pipeline after the one that ran out doesn't move the cursor to
/// itself: the first pipeline's cells past the budget are reached.
#[tokio::test]
async fn a_later_pipeline_doesnt_steal_the_cursor() {
    let (root, app, ws) = setup();
    big_p_and_q(&ws, &root, None);
    for _ in 0..6 {
        app.pipeline_scan(&ws);
    }
    assert_eq!(outs(&ws, "i120"), ["o/i120/a.png"]);
}

/// rereview-w4-s2 MED-B: a pipeline the watch skips (its state file can't be read) after the
/// one that ran out doesn't lose the scan's budget, so the cursor survives the prune.
#[tokio::test]
async fn a_skipped_pipeline_doesnt_lose_the_scans_budget() {
    let (root, app, ws) = setup();
    big_p_and_q(&ws, &root, Some("{ broken"));
    for _ in 0..6 {
        app.pipeline_scan(&ws);
    }
    assert_eq!(outs(&ws, "i120"), ["o/i120/a.png"]);
}
