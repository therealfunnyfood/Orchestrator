use super::*;
use crate::pipeline::parse;
use serde_json::json;

/// A scratch workspace with an `out` folder, deleted on drop (even when the test panics).
fn tmp() -> crate::pipeline::tests::Tmp {
    let d = crate::pipeline::tests::tmp("pdec");
    std::fs::create_dir_all(d.join("out")).unwrap();
    d
}

fn no_dirs() -> Dirs {
    (vec![], vec![])
}

/// Two stages: `a` (gate as given) and `b`, which needs `a`; item `i` has `a` in `status`.
fn manifest(gate_a: &str, extra_state: serde_json::Value) -> Manifest {
    let mut st = json!({"status": "review", "outputs": ["out/a.txt"]});
    for (k, v) in extra_state.as_object().into_iter().flatten() {
        st[k] = v.clone();
    }
    let v = json!({"schema": "content-pipeline/1", "id": "p",
        "stages": [{"id": "a", "gate": gate_a}, {"id": "b", "gate": "auto", "needs": ["a"]}],
        "items": [{"id": "i", "stages": {"a": st}}]});
    let p = parse(&v.to_string());
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    p.manifest.unwrap()
}

fn with_stages(stages: serde_json::Value) -> Manifest {
    parse(&json!({"schema": "content-pipeline/1", "id": "p", "stages": stages, "items": []}).to_string()).manifest.unwrap()
}

fn approved(ws: &Path, file_id: &str, fp: &str) -> BTreeMap<String, Decision> {
    let d = Decision { verdict: "approved".into(), fingerprint: fp.into(), source: "window".into(), ..Default::default() };
    BTreeMap::from([(decision_key(&ws.to_string_lossy(), file_id, "i", "a"), d)])
}

fn cell_a(ws: &Path, m: &Manifest, f: &Floors, ds: &BTreeMap<String, Decision>) -> Cell {
    cells(ws, "p", m, f, ds, &no_dirs(), false).into_iter().find(|c| c.stage == "a").unwrap()
}

/// MED-1: the gate floor, not the file, decides. A hand edit to "auto", a delete and recreate
/// (the floor is the app's, keyed by workspace and pipeline file id) and stripping `needs`
/// all leave the stage gated by the user, with its dependency.
#[test]
fn the_gate_floor_survives_an_edit_a_recreate_and_stripped_needs() {
    let mut f = Floors::new();
    assert!(ratchet(&mut f, &manifest("user", json!({})), false));
    assert_eq!(effective(&f, &manifest("user", json!({})), "a").gate, "user");
    // A hand edit loosens the file: the floor holds.
    let loose = manifest("auto", json!({}));
    ratchet(&mut f, &loose, false);
    assert_eq!(effective(&f, &loose, "a").gate, "user");
    // Delete and recreate: a fresh file with "check" and no needs; the same floors map.
    let recreated = with_stages(json!([{"id": "a", "gate": "check"}, {"id": "b", "gate": "auto", "needs": []}]));
    ratchet(&mut f, &recreated, false);
    assert_eq!(effective(&f, &recreated, "a").gate, "user");
    assert_eq!(effective(&f, &recreated, "b").needs, vec!["a".to_string()], "the needs floor survives `needs: []`");
    // Without the floor the file would win (what the floor guards against).
    let mut first = Floors::new();
    ratchet(&mut first, &recreated, false);
    assert_eq!(effective(&first, &recreated, "a").gate, "check");
    // A stage with no floor entry at all is the user's (re-review LOW-4).
    assert_eq!(effective(&Floors::new(), &recreated, "a").gate, "user");
}

/// In a pipeline the app knows, a stage id it hasn't seen starts at "user" whatever the file
/// says: renaming a user-gated stage `a` to `a2` with gate "check" (or "auto") keeps the
/// user's review (review MED-1 a). A brand-new pipeline may start a stage at "check".
#[test]
fn a_new_or_renamed_stage_in_a_known_pipeline_is_the_users() {
    let mut f = Floors::new();
    ratchet(&mut f, &with_stages(json!([{"id": "a", "gate": "user"}])), false);
    for g in ["check", "auto"] {
        let renamed = with_stages(json!([{"id": "a2", "gate": g}]));
        assert_eq!(effective(&f, &renamed, "a2").gate, "user", "{g}: before the floor has seen it");
        let mut f2 = f.clone();
        ratchet(&mut f2, &renamed, false);
        assert_eq!(effective(&f2, &renamed, "a2").gate, "user", "{g}: after");
    }
    // A pipeline the app has never seen: the file's "check" counts, "auto" doesn't.
    let fresh = with_stages(json!([{"id": "c", "gate": "check"}, {"id": "d", "gate": "auto"}]));
    let mut g = Floors::new();
    ratchet(&mut g, &fresh, false);
    assert_eq!((effective(&g, &fresh, "c").gate.as_str(), effective(&g, &fresh, "d").gate.as_str()), ("check", "user"));
    // A file the app hasn't seen in a workspace that has floors (a renamed p.json): all "user".
    let mut h = Floors::new();
    ratchet(&mut h, &fresh, true);
    assert_eq!(effective(&h, &fresh, "c").gate, "user");
    // A floor only tightens.
    let tighter = with_stages(json!([{"id": "c", "gate": "user"}]));
    ratchet(&mut g, &tighter, false);
    assert_eq!(effective(&g, &fresh, "c").gate, "user");
}

/// Decisions are looked up by the pipeline's FILE id, never the `id` written inside it
/// (review MED-1 b).
#[test]
fn decisions_are_keyed_by_the_file_id() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let mut m = manifest("user", json!({}));
    let f = Floors::new();
    let fp = cell_a(&ws, &m, &f, &BTreeMap::new()).fingerprint;
    m.id = "renamed-inside".into();
    assert_eq!(cell_a(&ws, &m, &f, &approved(&ws, "p", &fp)).state, "approved", "file id p");
    assert_eq!(cell_a(&ws, &m, &f, &approved(&ws, "renamed-inside", &fp)).state, "awaiting", "never the id inside");
}

/// A decision counts only for the outputs it was made on: a changed file voids it and the
/// stage waits for review again.
#[test]
fn a_changed_output_voids_the_decision() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let m = manifest("user", json!({}));
    let mut f = Floors::new();
    ratchet(&mut f, &m, false);
    let fp = cell_a(&ws, &m, &f, &BTreeMap::new()).fingerprint;
    let ds = approved(&ws, "p", &fp);
    assert_eq!(cell_a(&ws, &m, &f, &ds).state, "approved");
    assert!(cells(&ws, "p", &m, &f, &ds, &no_dirs(), false).iter().all(|c| c.blocked_by.is_empty()), "b may start once a is approved");
    std::fs::write(ws.join("out/a.txt"), "v2, longer").unwrap();
    let c = cell_a(&ws, &m, &f, &ds);
    assert_ne!(c.fingerprint, fp);
    assert_eq!((c.state, c.decision), ("awaiting", None), "stale decision is void");
    let b = cells(&ws, "p", &m, &f, &ds, &no_dirs(), false).into_iter().find(|c| c.stage == "b").unwrap();
    assert_eq!(b.blocked_by, vec!["a".to_string()]);
    // The listed paths count too.
    std::fs::write(ws.join("out/b.txt"), "b").unwrap();
    assert_ne!(outputs(&ws, None, &["out/a.txt".into(), "out/b.txt".into()], &no_dirs(), true).fingerprint, c.fingerprint);
}

/// Review MED-3: the fingerprint binds the bytes. A same-size rewrite with the modified and
/// created times put back voids the approval, even after the board has cached the hash.
#[test]
fn a_same_size_rewrite_with_its_times_restored_voids_the_approval() {
    use std::os::windows::fs::FileTimesExt;
    let ws = tmp();
    let file = ws.join("out/a.txt");
    std::fs::write(&file, "take one").unwrap();
    let m = manifest("user", json!({}));
    let f = Floors::new();
    let before = cell_a(&ws, &m, &f, &BTreeMap::new());
    assert!(before.problem.is_none(), "{:?}", before.problem);
    let ds = approved(&ws, "p", &before.fingerprint);
    assert_eq!(cell_a(&ws, &m, &f, &ds).state, "approved", "cached now");
    let md = std::fs::metadata(&file).unwrap();
    let (modified, created) = (md.modified().unwrap(), md.created().unwrap());
    std::fs::write(&file, "take two").unwrap();
    let w = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    w.set_times(std::fs::FileTimes::new().set_modified(modified).set_created(created)).unwrap();
    drop(w);
    let md2 = std::fs::metadata(&file).unwrap();
    assert_eq!((md2.len(), md2.modified().unwrap(), md2.created().unwrap()), (md.len(), modified, created), "size and times restored");
    let after = cell_a(&ws, &m, &f, &ds);
    assert_ne!(after.fingerprint, before.fingerprint);
    assert_eq!(after.state, "awaiting");
}

/// Review MED-3: an output that isn't one plain file (a second hard link, a folder, a
/// symlink when the system lets us make one, a missing file) can't be approved.
#[test]
fn link_folder_and_missing_outputs_are_refused() {
    let ws = tmp();
    let other = tmp();
    std::fs::write(other.join("secret.txt"), "elsewhere").unwrap();
    std::fs::hard_link(other.join("secret.txt"), ws.join("out/a.txt")).unwrap();
    let m = manifest("user", json!({}));
    let f = Floors::new();
    let c = cell_a(&ws, &m, &f, &BTreeMap::new());
    assert!(c.problem.as_deref().is_some_and(|p| p.contains("out/a.txt")), "hard link: {:?}", c.problem);
    assert_eq!(c.state, "awaiting");
    // Even a decision someone stored on these outputs doesn't approve them.
    assert_eq!(cell_a(&ws, &m, &f, &approved(&ws, "p", &c.fingerprint)).state, "awaiting");
    std::fs::remove_file(ws.join("out/a.txt")).unwrap();
    std::fs::create_dir(ws.join("out/a.txt")).unwrap();
    assert!(cell_a(&ws, &m, &f, &BTreeMap::new()).problem.is_some(), "folder");
    std::fs::remove_dir(ws.join("out/a.txt")).unwrap();
    assert!(cell_a(&ws, &m, &f, &BTreeMap::new()).problem.is_some(), "missing");
    if std::os::windows::fs::symlink_file(other.join("secret.txt"), ws.join("out/a.txt")).is_ok() {
        assert!(cell_a(&ws, &m, &f, &BTreeMap::new()).problem.is_some(), "symlink");
    }
}

/// An agent writing "approved" (or any decision word) into the file approves nothing.
#[test]
fn an_approved_field_in_the_manifest_is_ignored() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let m = manifest("user", json!({"approved": true, "verdict": "approved", "decision": {"by": "user"}}));
    let f = Floors::new();
    assert_eq!(cell_a(&ws, &m, &f, &BTreeMap::new()).state, "awaiting");
    let b = board_json(&ws, "p", &m, &f, &BTreeMap::new(), &no_dirs());
    assert_eq!(b["cells"]["i/a"]["state"], "awaiting");
}

#[test]
fn only_ready_cells_await_review() {
    let st = |s: &str| StageState { status: s.into(), ..Default::default() };
    assert_eq!(state(Some(&st("done")), None), "awaiting");
    assert_eq!(state(Some(&st("working")), None), "");
    let redo = Decision { verdict: "redo".into(), fingerprint: "x".into(), ..Default::default() };
    assert_eq!(state(Some(&st("review")), Some(&redo)), "redo");
}

/// The floors map with the user's own gate set on stage `a`.
fn user_gate(m: &Manifest, g: &str) -> Floors {
    let mut f = Floors::new();
    ratchet(&mut f, m, false);
    f.get_mut("a").unwrap().user = Some(g.into());
    f
}

/// P18: the user's gate setting is the gate, looser or stricter than the file (decision:
/// the user wins both ways); without it the floor rules as before.
#[test]
fn the_users_gate_beats_a_stricter_and_a_looser_file() {
    let strict = manifest("user", json!({}));
    assert_eq!(effective(&user_gate(&strict, "auto"), &strict, "a").gate, "auto", "looser than the file");
    let loose = manifest("check", json!({}));
    assert_eq!(effective(&user_gate(&loose, "user"), &loose, "a").gate, "user", "stricter than the file");
    let mut back = user_gate(&loose, "user");
    back.get_mut("a").unwrap().user = None;
    assert_eq!(effective(&back, &loose, "a").gate, "check", "cleared: the floor again");
    assert_eq!(effective(&user_gate(&loose, "bogus"), &loose, "a").gate, "user", "an unknown setting is the user's (fail closed)");
    // The needs floor still applies under the user's gate.
    let b = effective(&user_gate(&strict, "auto"), &strict, "b");
    assert_eq!(b.needs, vec!["a".to_string()]);
}

/// P18: only `pipeline_set_gate` writes `user`; raising the floor from the file never does.
#[test]
fn ratchet_never_touches_the_users_gate() {
    let file_user = manifest("user", json!({}));
    let mut f = user_gate(&file_user, "auto");
    ratchet(&mut f, &file_user, true);
    assert_eq!(f["a"].user.as_deref(), Some("auto"));
    assert_eq!(effective(&f, &file_user, "a").gate, "auto");
    let file_auto = manifest("auto", json!({}));
    let mut f = user_gate(&manifest("check", json!({})), "check");
    ratchet(&mut f, &file_auto, true);
    assert_eq!(f["a"].user.as_deref(), Some("check"));
    assert_eq!(effective(&f, &file_auto, "a").gate, "check");
}

/// A `user` key on a stage in the file is not the user's setting.
#[test]
fn a_user_key_in_the_manifest_is_not_the_users_gate() {
    let m = with_stages(json!([{"id": "a", "gate": "user", "user": "auto"}]));
    let mut f = Floors::new();
    ratchet(&mut f, &m, false);
    assert_eq!(f["a"].user, None);
    assert_eq!(effective(&f, &m, "a").gate, "user");
}

/// P16: a stage with no choices keeps today's fingerprint (0.7.3 approvals stay valid).
#[test]
fn a_stage_without_choices_keeps_its_fingerprint() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let m = manifest("user", json!({}));
    let st = &m.items[0].stages["a"];
    assert_eq!(stage_outputs(&ws, None, st, &no_dirs(), false), outputs(&ws, None, &st.outputs, &no_dirs(), false));
}

/// P16: the choices (ids, labels, order) and each choice file's bytes are in the
/// fingerprint, so a pick (or an old approval) on them is void when any of them changes.
#[test]
fn choices_and_their_files_are_in_the_fingerprint() {
    let ws = tmp();
    for (f, t) in [("a", "v1"), ("c1", "one"), ("c2", "two")] {
        std::fs::write(ws.join(format!("out/{f}.txt")), t).unwrap();
    }
    let with = |choices: serde_json::Value| manifest("user", json!({"choices": choices}));
    let base = json!([{"id": "x", "label": "X", "path": "out/c1.txt"}, {"id": "y", "path": "out/c2.txt"}]);
    let fp = |m: &Manifest| stage_outputs(&ws, None, &m.items[0].stages["a"], &no_dirs(), false);
    let m0 = with(base.clone());
    let f0 = fp(&m0);
    assert!(f0.problem.is_none(), "{:?}", f0.problem);
    assert_eq!(f0.hashes.len(), 3, "outputs then each choice file");
    assert_ne!(f0.fingerprint, outputs(&ws, None, &m0.items[0].stages["a"].outputs, &no_dirs(), false).fingerprint, "an approval from before choices is void");
    // An old approval on that stage: void once (fail closed).
    let old = approved(&ws, "p", &outputs(&ws, None, &m0.items[0].stages["a"].outputs, &no_dirs(), false).fingerprint);
    assert_eq!(cell_a(&ws, &m0, &Floors::new(), &old).state, "awaiting");
    std::fs::write(ws.join("out/c2.txt"), "TWO").unwrap();
    assert_ne!(fp(&m0).fingerprint, f0.fingerprint, "a choice file changed");
    std::fs::write(ws.join("out/c2.txt"), "two").unwrap();
    assert_eq!(fp(&m0).fingerprint, f0.fingerprint);
    for other in [
        json!([{"id": "y", "path": "out/c2.txt"}, {"id": "x", "label": "X", "path": "out/c1.txt"}]),
        json!([{"id": "x", "label": "X2", "path": "out/c1.txt"}, {"id": "y", "path": "out/c2.txt"}]),
        json!([{"id": "x", "label": "X", "path": "out/c1.txt"}, {"id": "z", "path": "out/c2.txt"}]),
        json!([{"id": "x", "label": "X", "path": "out/c1.txt"}, {"id": "y"}]),
    ] {
        assert_ne!(fp(&with(other.clone())).fingerprint, f0.fingerprint, "{other}");
    }
    assert!(fp(&with(json!([{"id": "x", "path": "out/missing.txt"}]))).problem.is_some(), "a missing choice file can't be picked");
}

/// P16: a pick on these very outputs counts as approving the stage; the board shows its id.
#[test]
fn a_pick_counts_as_approving_and_the_board_shows_its_id() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let m = manifest("user", json!({"choices": [{"id": "x"}, {"id": "y"}]}));
    let f = stage_outputs(&ws, None, &m.items[0].stages["a"], &no_dirs(), false).fingerprint;
    let d = Decision { verdict: "picked".into(), pick: "y".into(), fingerprint: f.clone(), source: "window".into(), ..Default::default() };
    let ds = BTreeMap::from([(decision_key(&ws.to_string_lossy(), "p", "i", "a"), d)]);
    let floors = Floors::new();
    assert_eq!(cell_a(&ws, &m, &floors, &ds).state, "approved");
    let b = board_json(&ws, "p", &m, &floors, &ds, &no_dirs());
    assert_eq!(b["cells"]["i/a"]["pick"], "y");
    assert_eq!(b["cells"]["i/b"]["blocked_by"], json!([]), "the next stage isn't blocked: {b}");
    let none = board_json(&ws, "p", &m, &floors, &BTreeMap::new(), &no_dirs());
    assert_eq!(none["cells"]["i/b"]["blocked_by"], json!(["a"]), "without the pick it is");
}

/// An agent writing a "pick" (or "user") into the file picks nothing.
#[test]
fn a_pick_field_in_the_manifest_is_ignored() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let m = manifest("user", json!({"choices": [{"id": "x"}], "pick": "x", "picked": "x"}));
    assert_eq!(cell_a(&ws, &m, &Floors::new(), &BTreeMap::new()).state, "awaiting");
}
