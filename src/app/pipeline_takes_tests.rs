//! Previous takes (`pipeline_takes.rs`): Slice 2's tests (docs/pipeline-wave3-plan.md).
//! Junctions are made with one hidden `mklink /J` child process each, inside the test's
//! scratch folder; nothing shows on screen.

use super::*;
use crate::pipeline::tests::{tmp, Tmp};
use crate::store::OrchRow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use crate::local_setup::tests::junction;

thread_local! {
    /// Test seam: overwrite each copy right after it's written (a disk that changed it).
    static TAMPER: Cell<bool> = const { Cell::new(false) };
    /// Test seam: called with "take" when `pipeline_take` starts and "tidy" when
    /// `pipeline_takes_tidy` does, on the calling thread.
    static PROBE: RefCell<Option<Box<dyn Fn(&App, &str)>>> = const { RefCell::new(None) };
    /// Test seam: called once by the tidy between its scan and its eviction.
    static BEFORE_EVICT: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

pub(super) fn tamper(file: &Path) {
    if TAMPER.get() {
        std::fs::write(file, b"changed on disk").unwrap();
    }
}

pub(super) fn before_evict() {
    BEFORE_EVICT.with_borrow(|f| {
        if let Some(f) = f {
            f()
        }
    });
}

pub(super) fn probe(app: &App, at: &str) {
    PROBE.with_borrow(|p| {
        if let Some(f) = p {
            f(app, at)
        }
    });
}

/// A test app (its workspace paused, nothing runs) with its orchestrator; the data dir is
/// beside the workspace. Bind the scratch root first (deleted last, even on a panic).
fn setup() -> (Tmp, Arc<App>, String) {
    let root = tmp("ptake");
    let (data, ws) = (root.join("data"), root.join("ws"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws],
        "projects": {ws.clone(): {"kind": "business", "paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    app.store.lock().unwrap().orchestrators.insert(super::super::orch_key(&ws), OrchRow { workspace: ws.clone(), ..Default::default() });
    (root, app, ws)
}

fn put(ws: &str, rel: &str, bytes: &[u8]) {
    let p = Path::new(ws).join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// Pipeline `p`: stage `a` gated by the user, items `items`, each waiting for review with
/// `outputs`.
fn manifest_items(ws: &str, items: &[&str], outputs: &[&str]) {
    let its: Vec<Value> = items.iter().map(|i| json!({"id": i, "stages": {"a": {"status": "review", "outputs": outputs}}})).collect();
    let m = json!({"schema": "content-pipeline/1", "id": "p", "roles": [{"id": "writer", "label": "Writer"}],
        "stages": [{"id": "a", "role": "writer", "gate": "user"}], "items": its});
    put(ws, ".orchestrator/pipelines/p.json", m.to_string().as_bytes());
}

fn manifest(ws: &str, outputs: &[&str]) {
    manifest_items(ws, &["i"], outputs)
}

fn loaded(ws: &str) -> Manifest {
    pipeline::load(Path::new(ws), "p").unwrap().manifest.unwrap()
}

fn decide(app: &Arc<App>, ws: &str, verdict: &str, note: &str) -> Result<Value, String> {
    let p = pipeline::load(Path::new(ws), "p").unwrap();
    let fp = app.pipeline_board(ws, "p", &p)["cells"]["i/a"]["fingerprint"].as_str().unwrap_or("").to_string();
    app.pipeline_decide(&crate::test_seal(), &json!({"pipeline": "p", "item": "i", "stage": "a", "verdict": verdict, "fingerprint": fp, "note": note}))
}

fn state(app: &App, ws: &str) -> Value {
    app.pipeline_board(ws, "p", &pipeline::load(Path::new(ws), "p").unwrap())["cells"]["i/a"]["state"].clone()
}

fn base(app: &App) -> PathBuf {
    app.paths.data_dir.join(DIR)
}

fn cell_dir(app: &App, ws: &str, item: &str) -> PathBuf {
    base(app).join(folder_name(ws, "p", item, "a"))
}

/// The names in the takes folder (none if it doesn't exist).
fn entries(app: &App) -> Vec<String> {
    std::fs::read_dir(base(app)).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default()
}

fn takes(app: &App, ws: &str) -> Value {
    app.pipeline_extras(ws, "p", &loaded(ws))["takes"].clone()
}

async fn get(app: &App, ws: &str, item: &str, stage: &str, path: &str) -> (u16, Vec<u8>) {
    let r = app.serve_take(ws, "p", item, stage, path);
    let code = r.status().as_u16();
    (code, axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap().to_vec())
}

/// `pipeline_take` of `p/item/a` as the redo calls it: each output with the hash
/// decide_checked takes (the bytes on disk now).
fn take_now(app: &App, ws: &str, item: &str, outs: &[&str]) {
    take_root(app, ws, item, None, outs)
}

fn take_root(app: &App, ws: &str, item: &str, root: Option<&str>, outs: &[&str]) {
    let outs: Vec<String> = outs.iter().map(|s| s.to_string()).collect();
    let hashes = pd::outputs(Path::new(ws), root, &outs, &v1_media::served_dirs(app), false).hashes;
    app.pipeline_take(ws, "p", item, "a", root, &outs.iter().zip(&hashes).collect::<Vec<_>>());
}

fn meta(app: &App, ws: &str) -> Value {
    serde_json::from_slice(&std::fs::read(cell_dir(app, ws, "i").join(META)).unwrap()).unwrap()
}

/// Set a folder's last-write time `secs` back (as if written then).
fn age(dir: &Path, secs: u64) {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
    let f = std::fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs)).unwrap();
}

/// A take folder for `pid/item/a` of `ws` written by hand: one `len`-byte file, `at` as given,
/// aged two minutes unless `fresh`.
fn fake_take(app: &App, ws: &str, pid: &str, item: &str, at: f64, len: u64, fresh: bool) -> PathBuf {
    let dir = base(app).join(folder_name(ws, pid, item, "a"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::File::create(dir.join("0.png")).unwrap().set_len(len).unwrap();
    let t = json!({"workspace": ws, "pipeline": pid, "item": item, "stage": "a", "paths": ["out/x.png"], "exts": ["png"], "sha256": ["0"], "at": at});
    std::fs::write(dir.join(META), t.to_string()).unwrap();
    if !fresh {
        age(&dir, 120);
    }
    dir
}

/// A redo keeps a take, `extras.takes` lists it, and it holds the bytes from before the redo
/// even though the agent rewrites the outputs right after the call.
#[tokio::test]
async fn a_redo_keeps_the_bytes_from_before_and_extras_lists_it() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    manifest(&ws, &["out/a.txt"]);
    assert_eq!(takes(&app, &ws), json!({}), "no take before a redo");
    decide(&app, &ws, "redo", "tighter").unwrap();
    assert_eq!(state(&app, &ws), "redo");
    put(&ws, "out/a.txt", b"take 2, longer");
    let t = takes(&app, &ws);
    assert_eq!(t["i/a"]["paths"], json!(["out/a.txt"]), "{t}");
    assert!(t["i/a"]["at"].as_f64().unwrap() > 0.0);
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, (200, b"take 1".to_vec()));
    // The next redo replaces the cell's take.
    decide(&app, &ws, "redo", "again").unwrap();
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, (200, b"take 2, longer".to_vec()));
    assert_eq!(entries(&app), vec![folder_name(&ws, "p", "i", "a")], "one folder per cell, no leftovers");
}

/// A stage with an image, audio and text keeps the image and the text and lists the audio as
/// not kept; the take isn't held to the stage's decision fingerprint (which covers the audio).
#[tokio::test]
async fn a_mixed_stage_keeps_image_and_text_and_lists_audio_as_not_kept() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.png", b"\x89PNG fake image");
    put(&ws, "out/a.mp3", b"ID3 fake audio");
    put(&ws, "out/a.txt", b"words");
    manifest(&ws, &["out/a.png", "out/a.mp3", "out/a.txt"]);
    decide(&app, &ws, "redo", "brighter").unwrap();
    let t = takes(&app, &ws);
    assert_eq!(t["i/a"]["paths"], json!(["out/a.png", "out/a.txt"]), "{t}");
    assert_eq!(t["i/a"]["not_kept"], json!(["out/a.mp3"]));
    assert_eq!(get(&app, &ws, "i", "a", "out/a.png").await, (200, b"\x89PNG fake image".to_vec()));
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, (200, b"words".to_vec()));
    assert_eq!(get(&app, &ws, "i", "a", "out/a.mp3").await.0, 404, "audio isn't kept");
    let r = app.serve_take(&ws, "p", "i", "a", "out/a.png");
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(app.serve_take(&ws, "p", "i", "a", "out/a.txt").headers()["content-type"], "text/plain; charset=utf-8");
}

/// A stage with only audio/video keeps no take; approve keeps none either.
#[tokio::test]
async fn audio_only_and_approve_keep_no_take() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.mp3", b"ID3");
    manifest(&ws, &["out/a.mp3"]);
    decide(&app, &ws, "redo", "louder").unwrap();
    assert!(entries(&app).is_empty(), "{:?}", entries(&app));
    put(&ws, "out/a.txt", b"fine");
    manifest(&ws, &["out/a.txt"]);
    decide(&app, &ws, "approve", "").unwrap();
    assert_eq!(state(&app, &ws), "approved");
    assert!(entries(&app).is_empty(), "approve keeps no take: {:?}", entries(&app));
    assert_eq!(takes(&app, &ws), json!({}));
}

/// The copy is held to the SHA-256 of the bytes read off the source handle: `take.json`
/// records exactly that hash, and a copy that reads back different is dropped (no take, no
/// half take, no leftover) while the redo still goes on.
#[tokio::test]
async fn a_copy_that_differs_from_the_source_hash_is_dropped() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.png", b"\x89PNG one");
    put(&ws, "out/a.txt", b"source words");
    manifest(&ws, &["out/a.png", "out/a.txt"]);
    TAMPER.set(true);
    let r = decide(&app, &ws, "redo", "again");
    TAMPER.set(false);
    r.unwrap();
    assert_eq!(state(&app, &ws), "redo", "the redo is recorded");
    assert!(entries(&app).is_empty(), "no take and nothing left: {:?}", entries(&app));
    assert_eq!(takes(&app, &ws), json!({}));
    put(&ws, "out/a.txt", b"other words!");
    decide(&app, &ws, "redo", "once more").unwrap();
    let m = meta(&app, &ws);
    let want = [sha256_hex_bytes(b"\x89PNG one"), sha256_hex_bytes(b"other words!")];
    assert_eq!(m["sha256"], json!(want), "the hashes of the source bytes");
    assert_eq!(m["exts"], json!(["png", "txt"]));
}

/// A take over 50 MB is not kept and the redo is still recorded.
#[tokio::test]
async fn a_take_over_50_mb_is_not_kept_and_the_redo_goes_on() {
    let (_root, app, ws) = setup();
    let big = vec![7u8; 20 * 1024 * 1024];
    for n in ["a", "b", "c"] {
        put(&ws, &format!("out/{n}.png"), &big);
    }
    manifest(&ws, &["out/a.png", "out/b.png", "out/c.png"]);
    decide(&app, &ws, "redo", "smaller").unwrap();
    assert_eq!(state(&app, &ws), "redo");
    assert!(entries(&app).is_empty(), "{:?}", entries(&app));
    // Two of them (40 MB) are kept.
    manifest(&ws, &["out/a.png", "out/b.png"]);
    decide(&app, &ws, "redo", "two").unwrap();
    assert_eq!(takes(&app, &ws)["i/a"]["paths"], json!(["out/a.png", "out/b.png"]));
}

/// An output that is a hard link, behind a junction or outside the workspace is not copied,
/// and then nothing of that stage is (no half take).
#[test]
fn linked_or_outside_outputs_are_not_copied() {
    let (root, app, ws) = setup();
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("x.txt"), "secret").unwrap();
    put(&ws, "out/ok.txt", b"fine");
    std::fs::hard_link(outside.join("x.txt"), Path::new(&ws).join("out/h.txt")).unwrap();
    junction(&Path::new(&ws).join("jout"), &outside);
    let take = |outs: &[&str], root: Option<&str>| {
        take_root(&app, &ws, "i", root, outs);
        let kept = entries(&app);
        let _ = std::fs::remove_dir_all(base(&app));
        kept
    };
    assert_eq!(take(&["out/ok.txt"], None).len(), 1, "the control is kept");
    assert!(take(&["out/ok.txt", "out/h.txt"], None).is_empty(), "a hard link");
    assert!(take(&["out/ok.txt", "jout/x.txt"], None).is_empty(), "behind a junction");
    assert!(take(&["out/ok.txt", "../outside/x.txt"], None).is_empty(), "outside the workspace");
    assert!(take(&["x.txt"], Some("../outside")).is_empty(), "a root outside the workspace");
}

/// `serve_take` refuses a path not in `take.json`, `..`, another cell, a takes folder
/// replaced by a junction, a takes file hard-linked or edited after writing: the same 404.
#[tokio::test]
async fn serve_take_refuses_everything_but_the_checked_copy() {
    let (root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    put(&ws, "out/b.txt", b"other");
    manifest_items(&ws, &["i", "j"], &["out/a.txt"]);
    decide(&app, &ws, "redo", "x").unwrap();
    let ok = (200, b"take 1".to_vec());
    let no = (404, b"no such file".to_vec());
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, ok);
    assert_eq!(get(&app, &ws, "i", "a", "out/b.txt").await, no, "not in take.json");
    assert_eq!(get(&app, &ws, "i", "a", "0.txt").await, no, "the stored name");
    assert_eq!(get(&app, &ws, "i", "a", "take.json").await, no);
    assert_eq!(get(&app, &ws, "i", "a", "out/../out/a.txt").await, no, "..");
    assert_eq!(get(&app, &ws, "i", "a", "../../../out/a.txt").await, no, "..");
    assert_eq!(get(&app, &ws, "j", "a", "out/a.txt").await, no, "another cell");
    assert_eq!(get(&app, &ws, "i/../j", "a", "out/a.txt").await, no, "a bad id");
    assert_eq!(get(&app, &ws, "..", "a", "out/a.txt").await, no, "a bad id");
    // The takes file edited after writing (same length), then put back.
    let dir = cell_dir(&app, &ws, "i");
    std::fs::write(dir.join("0.txt"), "take X").unwrap();
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, no, "edited on disk");
    std::fs::write(dir.join("0.txt"), "take 1").unwrap();
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, ok, "restored");
    // A hard link with the same bytes.
    let twin = root.join("twin.txt");
    std::fs::write(&twin, "take 1").unwrap();
    std::fs::remove_file(dir.join("0.txt")).unwrap();
    std::fs::hard_link(&twin, dir.join("0.txt")).unwrap();
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, no, "a hard link");
    std::fs::remove_file(dir.join("0.txt")).unwrap();
    std::fs::write(dir.join("0.txt"), "take 1").unwrap();
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, ok);
    // The cell's folder replaced by a junction to an identical copy elsewhere.
    let copy = root.join("copy");
    std::fs::create_dir_all(&copy).unwrap();
    for f in ["0.txt", META] {
        std::fs::copy(dir.join(f), copy.join(f)).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
    junction(&dir, &copy);
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, no, "a junction");
    assert_eq!(takes(&app, &ws), json!({}), "not listed either");
}

/// A file is opened for a take only inside the takes folder (its final path, after links).
#[test]
fn open_inside_refuses_a_file_outside_the_base() {
    let root = tmp("ptake-in");
    let (inside, outside) = (root.join("takes"), root.join("elsewhere"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(inside.join("0.txt"), "a").unwrap();
    std::fs::write(outside.join("0.txt"), "a").unwrap();
    let k = base_key(&inside).unwrap();
    assert!(open_inside(&k, &inside.join("0.txt")).is_some());
    assert!(open_inside(&k, &outside.join("0.txt")).is_none());
    assert!(open_inside(&k, &inside.join("..").join("elsewhere").join("0.txt")).is_none());
}

/// Two workspaces with the same pipeline id never see each other's take.
#[tokio::test]
async fn two_workspaces_with_the_same_pipeline_keep_their_own_takes() {
    let (root, app, ws) = setup();
    let ws2 = root.join("ws2").to_string_lossy().to_string();
    for (w, text) in [(&ws, "first"), (&ws2, "second")] {
        put(w, "out/a.txt", text.as_bytes());
        manifest(w, &["out/a.txt"]);
        take_now(&app, w, "i", &["out/a.txt"]);
    }
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, (200, b"first".to_vec()));
    assert_eq!(get(&app, &ws2, "i", "a", "out/a.txt").await, (200, b"second".to_vec()));
    assert_eq!(entries(&app).len(), 2);
    std::fs::remove_dir_all(cell_dir(&app, &ws2, "i")).unwrap();
    assert_eq!(get(&app, &ws2, "i", "a", "out/a.txt").await.0, 404);
    assert_eq!(takes(&app, &ws2), json!({}));
    assert_eq!(takes(&app, &ws)["i/a"]["paths"], json!(["out/a.txt"]));
}

/// The redo runs in order: take, note sent, decision recorded, tidy started (last).
#[tokio::test]
async fn the_redo_copies_first_then_sends_then_records_then_tidies() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    manifest(&ws, &["out/a.txt"]);
    let seen: Rc<RefCell<Vec<(String, bool, bool, bool)>>> = Rc::default();
    let s = seen.clone();
    let ws_c = ws.clone();
    PROBE.set(Some(Box::new(move |app: &App, at: &str| {
        let key = super::super::orch_key(&ws_c);
        let sent = app.queues.lock().unwrap().get(&key).is_some_and(|q| !q.is_empty()) || app.inbox.lock().unwrap().get(&key).is_some_and(|v| !v.is_empty());
        let recorded = app.store.lock().unwrap().pipeline_decisions.contains_key(&pd::decision_key(&ws_c, "p", "i", "a"));
        let taken = app.paths.data_dir.join(DIR).join(folder_name(&ws_c, "p", "i", "a")).join(META).exists();
        s.borrow_mut().push((at.to_string(), taken, sent, recorded));
    })));
    let r = decide(&app, &ws, "redo", "tighter");
    PROBE.set(None);
    r.unwrap();
    let want = vec![("take".to_string(), false, false, false), ("tidy".to_string(), true, true, true)];
    assert_eq!(*seen.borrow(), want);
}

/// A takes folder over 1 GB doesn't hold up the redo: the take step evicts nothing (the big
/// take is still there when the tidy starts, after `decide_record`); the background tidy then
/// evicts it and keeps the new take.
#[tokio::test]
async fn a_full_takes_folder_is_tidied_after_the_redo_not_on_its_path() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    manifest_items(&ws, &["i", "j"], &["out/a.txt"]);
    let big = fake_take(&app, &ws, "p", "j", now() - 10.0, FOLDER_MAX + 1, false);
    let seen: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let (s, b) = (seen.clone(), big.clone());
    PROBE.set(Some(Box::new(move |_: &App, at: &str| s.borrow_mut().push((at.to_string(), b.exists())))));
    let started = std::time::Instant::now();
    let r = decide(&app, &ws, "redo", "x");
    PROBE.set(None);
    r.unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    assert_eq!(*seen.borrow(), vec![("take".to_string(), true), ("tidy".to_string(), true)], "no eviction before the tidy");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while big.exists() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!big.exists(), "the tidy evicts the oldest past 1 GB");
    assert!(cell_dir(&app, &ws, "i").join(META).exists(), "and keeps the new take");
}

/// The tidy evicts the oldest takes past the cap and prunes takes older than 90 days.
#[test]
fn the_tidy_evicts_oldest_past_the_cap_and_prunes_old_takes() {
    let (_root, app, ws) = setup();
    manifest_items(&ws, &["i", "j", "k", "l"], &["out/a.txt"]);
    let t = now();
    let ancient = fake_take(&app, &ws, "p", "l", t - 91.0 * 86400.0, 10, false);
    let oldest = fake_take(&app, &ws, "p", "i", t - 30.0, 100, false);
    let mid = fake_take(&app, &ws, "p", "j", t - 20.0, 100, false);
    let new = fake_take(&app, &ws, "p", "k", t - 10.0, 100, false);
    let size = |d: &Path| dir_size(d);
    let cap = size(&mid) + size(&new);
    tidy(&base(&app), cap, t);
    assert!(!ancient.exists(), "older than 90 days");
    assert!(!oldest.exists(), "the oldest goes past the cap");
    assert!(mid.exists() && new.exists());
    tidy(&base(&app), cap, t);
    assert!(mid.exists() && new.exists(), "at the cap nothing more goes");
}

/// `take.json` says whose take it is, so the tidy prunes takes of a deleted pipeline (or an
/// item gone from it) and keeps the live ones.
#[test]
fn the_tidy_prunes_takes_of_deleted_pipelines_by_take_json() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    manifest(&ws, &["out/a.txt"]);
    take_now(&app, &ws, "i", &["out/a.txt"]);
    let live = cell_dir(&app, &ws, "i");
    let m = meta(&app, &ws);
    assert_eq!((m["workspace"].as_str(), m["pipeline"].as_str(), m["item"].as_str(), m["stage"].as_str()), (Some(ws.as_str()), Some("p"), Some("i"), Some("a")));
    age(&live, 120);
    let deleted = fake_take(&app, &ws, "gone", "i", now(), 10, false);
    let dropped_item = fake_take(&app, &ws, "p", "zz", now(), 10, false);
    tidy(&base(&app), FOLDER_MAX, now());
    assert!(!deleted.exists(), "a deleted pipeline's take");
    assert!(!dropped_item.exists(), "an item no longer in the file");
    assert!(live.exists(), "a live take stays");
}

/// The tidy skips a take folder written in the last minute (a take being written), and
/// prunes it once it is older.
#[test]
fn the_tidy_skips_folders_written_in_the_last_minute() {
    let (_root, app, ws) = setup();
    manifest(&ws, &["out/a.txt"]);
    let fresh = fake_take(&app, &ws, "gone", "i", now(), 10, true);
    let half = base(&app).join("abc.tmp-1");
    std::fs::create_dir_all(&half).unwrap();
    tidy(&base(&app), FOLDER_MAX, now());
    assert!(fresh.exists() && half.exists(), "written in the last minute");
    age(&fresh, 120);
    age(&half, 120);
    tidy(&base(&app), FOLDER_MAX, now());
    assert!(!fresh.exists() && !half.exists(), "pruned once older");
}

/// The compare UI is display only: no innerHTML, no decision op, GET of the take route only.
#[test]
fn the_compare_ui_is_display_only() {
    let js = include_str!("../../ui/pipe_compare.js");
    for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "ipcCall", "method:", "pipeSend", "pipePick"] {
        assert!(!js.contains(bad), "pipe_compare.js uses {bad}");
    }
    assert!(js.contains("PIPE_HOOKS.cell.push") && js.contains("pipeCompareUrl(\"take\""));
}

/// A cell folder's name binds its take.json: a leftover `<name>.old-…` / `<name>.tmp-…`
/// folder holding a valid take.json is pruned by the tidy once it is older than a minute.
#[test]
fn the_tidy_prunes_leftover_folders_even_with_a_valid_take_json() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    manifest(&ws, &["out/a.txt"]);
    take_now(&app, &ws, "i", &["out/a.txt"]);
    let live = cell_dir(&app, &ws, "i");
    let name = folder_name(&ws, "p", "i", "a");
    let mut leftovers = vec![];
    for suffix in [".old-x", ".tmp-y"] {
        let d = base(&app).join(format!("{name}{suffix}"));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["0.txt", META] {
            std::fs::copy(live.join(f), d.join(f)).unwrap();
        }
        age(&d, 120);
        leftovers.push(d);
    }
    age(&live, 120);
    tidy(&base(&app), FOLDER_MAX, now());
    for d in &leftovers {
        assert!(!d.exists(), "{} kept", d.display());
    }
    assert!(live.exists(), "the cell's own take stays");
}

/// A cell folder holding another cell's take.json (copied or renamed there) lists nothing
/// and serves the same 404, for either cell.
#[tokio::test]
async fn a_folder_holding_another_cells_take_lists_nothing_and_serves_404() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take of j");
    manifest_items(&ws, &["i", "j"], &["out/a.txt"]);
    take_now(&app, &ws, "j", &["out/a.txt"]);
    std::fs::rename(cell_dir(&app, &ws, "j"), cell_dir(&app, &ws, "i")).unwrap();
    assert_eq!(takes(&app, &ws), json!({}));
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, (404, b"no such file".to_vec()));
    assert_eq!(get(&app, &ws, "j", "a", "out/a.txt").await.0, 404);
}

/// Eviction rechecks each folder just before deleting it: one a redo rewrote after the scan
/// (fresh again) is not evicted.
#[test]
fn eviction_skips_a_folder_rewritten_after_the_scan() {
    let (_root, app, ws) = setup();
    manifest_items(&ws, &["i", "j"], &["out/a.txt"]);
    let t = now();
    let oldest = fake_take(&app, &ws, "p", "i", t - 30.0, 100, false);
    let newer = fake_take(&app, &ws, "p", "j", t - 20.0, 100, false);
    let o = oldest.clone();
    BEFORE_EVICT.set(Some(Box::new(move || std::fs::write(o.join("1.txt"), "rewritten by a redo").unwrap())));
    tidy(&base(&app), dir_size(&newer), t);
    BEFORE_EVICT.set(None);
    assert!(oldest.join(META).exists(), "a folder written since the scan stays");
}

/// When a redo keeps no new take (a copy mismatch, or nothing kept), the older take is
/// dropped: it would be two redos old, not the "previous take".
#[tokio::test]
async fn a_redo_that_keeps_no_take_drops_the_older_one() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take 1");
    manifest(&ws, &["out/a.txt"]);
    decide(&app, &ws, "redo", "one").unwrap();
    assert_eq!(takes(&app, &ws)["i/a"]["paths"], json!(["out/a.txt"]));
    put(&ws, "out/a.txt", b"take 2");
    TAMPER.set(true);
    let r = decide(&app, &ws, "redo", "two");
    TAMPER.set(false);
    r.unwrap();
    assert_eq!(takes(&app, &ws), json!({}), "the take from two redos ago isn't offered");
    assert!(entries(&app).is_empty(), "{:?}", entries(&app));
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await.0, 404);
    // Same when the stage now has nothing kept (audio only).
    put(&ws, "out/a.txt", b"take 3");
    decide(&app, &ws, "redo", "three").unwrap();
    assert_eq!(entries(&app).len(), 1);
    put(&ws, "out/a.mp3", b"ID3");
    manifest(&ws, &["out/a.mp3"]);
    decide(&app, &ws, "redo", "four").unwrap();
    assert!(entries(&app).is_empty(), "{:?}", entries(&app));
}

/// Each copy must be the bytes decide_checked hashed (the ones the user redid): a file
/// changed between that check and the copy keeps no take; the redo still goes on.
#[tokio::test]
async fn a_file_changed_after_the_decision_check_keeps_no_take() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.png", b"\x89PNG seen");
    put(&ws, "out/a.txt", b"seen by the user");
    manifest(&ws, &["out/a.png", "out/a.txt"]);
    let w = ws.clone();
    PROBE.set(Some(Box::new(move |_: &App, at: &str| {
        if at == "take" {
            put(&w, "out/a.txt", b"rewritten in between");
        }
    })));
    let r = decide(&app, &ws, "redo", "x");
    PROBE.set(None);
    r.unwrap();
    let verdict = app.store.lock().unwrap().pipeline_decisions.get(&pd::decision_key(&ws, "p", "i", "a")).map(|d| d.verdict.clone());
    assert_eq!(verdict.as_deref(), Some("redo"), "the redo is recorded");
    assert!(entries(&app).is_empty(), "{:?}", entries(&app));
    // The control: unchanged files are kept.
    decide(&app, &ws, "redo", "y").unwrap();
    assert_eq!(takes(&app, &ws)["i/a"]["paths"], json!(["out/a.png", "out/a.txt"]));
}

/// A redo that keeps no take never deletes through a junction planted at the cell's folder:
/// the take it points to keeps its take.json.
#[test]
fn dropping_an_old_take_never_follows_a_junction_at_the_cell_folder() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"take of j");
    manifest_items(&ws, &["i", "j"], &["out/a.txt"]);
    take_now(&app, &ws, "j", &["out/a.txt"]);
    let other = cell_dir(&app, &ws, "j");
    junction(&cell_dir(&app, &ws, "i"), &other);
    TAMPER.set(true);
    take_now(&app, &ws, "i", &["out/a.txt"]);
    TAMPER.set(false);
    assert!(other.join(META).exists(), "the other take's take.json was removed through the junction");
    assert!(other.join("0.txt").exists());
}

/// P20: Redo on a failed check with 2 outputs and an evidence file keeps a take of the 2
/// outputs (the evidence is in the fingerprint only, so the hashes stay one per output).
#[tokio::test]
async fn a_redo_on_a_failed_check_keeps_its_outputs() {
    let (_root, app, ws) = setup();
    put(&ws, "out/a.txt", b"draft 1");
    put(&ws, "out/b.txt", b"art 1");
    put(&ws, "out/report.md", b"trademark taken");
    let m = json!({"schema": "content-pipeline/1", "id": "p", "roles": [{"id": "writer", "label": "Writer"}],
        "stages": [{"id": "a", "role": "writer", "gate": "check"}],
        "items": [{"id": "i", "stages": {"a": {"status": "review", "outputs": ["out/a.txt", "out/b.txt"],
            "check": {"result": "fail", "evidence": "out/report.md"}}}}]});
    put(&ws, ".orchestrator/pipelines/p.json", m.to_string().as_bytes());
    let st = loaded(&ws).items[0].stages["a"].clone();
    let o = pd::review_outputs(Path::new(&ws), None, &st, true, &v1_media::served_dirs(&app), false);
    assert_eq!(o.hashes.len(), st.outputs.len(), "hashes stay output-aligned");
    decide(&app, &ws, "redo", "the name is taken").unwrap();
    assert_eq!(state(&app, &ws), "redo");
    put(&ws, "out/a.txt", b"draft 2");
    put(&ws, "out/b.txt", b"art 2");
    let t = takes(&app, &ws);
    assert_eq!(t["i/a"]["paths"], json!(["out/a.txt", "out/b.txt"]), "{t}");
    assert_eq!(get(&app, &ws, "i", "a", "out/a.txt").await, (200, b"draft 1".to_vec()));
    assert_eq!(get(&app, &ws, "i", "a", "out/b.txt").await, (200, b"art 1".to_vec()));
}
