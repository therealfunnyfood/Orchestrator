use super::*;
use crate::pipeline::parse;
use serde_json::json;

fn tmp() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("orch-pdec-{}", rand::random::<u64>()));
    std::fs::create_dir_all(d.join("out")).unwrap();
    d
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

/// MED-1: the gate floor, not the file, decides. A hand edit to "auto", a delete and recreate
/// (the floor is the app's, keyed by workspace and pipeline id) and stripping `needs` all
/// leave the stage gated by the user, with its dependency.
#[test]
fn the_gate_floor_survives_an_edit_a_recreate_and_stripped_needs() {
    let mut f = Floors::new();
    assert!(ratchet(&mut f, &manifest("user", json!({}))));
    assert_eq!(effective(&f, &manifest("user", json!({})), "a").gate, "user");
    // A hand edit loosens the file: the floor holds.
    let loose = manifest("auto", json!({}));
    ratchet(&mut f, &loose);
    assert_eq!(effective(&f, &loose, "a").gate, "user");
    // Delete and recreate: a fresh file with "check" and no needs; the same floors map.
    let recreated = with_stages(json!([{"id": "a", "gate": "check"}, {"id": "b", "gate": "auto", "needs": []}]));
    ratchet(&mut f, &recreated);
    assert_eq!(effective(&f, &recreated, "a").gate, "user");
    assert_eq!(effective(&f, &recreated, "b").needs, vec!["a".to_string()], "the needs floor survives `needs: []`");
    // Without the floor the file would win (what the floor guards against).
    assert_eq!(effective(&Floors::new(), &recreated, "a").gate, "check");
}

/// A stage id the app hasn't seen starts at "user" (or "check" if the file says so), never
/// "auto": renaming a gated stage to dodge its floor gets the user's gate again.
#[test]
fn a_new_or_renamed_stage_defaults_to_the_users_gate() {
    let mut f = Floors::new();
    ratchet(&mut f, &with_stages(json!([{"id": "a", "gate": "user"}])));
    let renamed = with_stages(json!([{"id": "a-2", "gate": "auto"}]));
    assert_eq!(effective(&f, &renamed, "a-2").gate, "user", "before the floor has seen it");
    ratchet(&mut f, &renamed);
    assert_eq!(effective(&f, &renamed, "a-2").gate, "user", "after");
    let checked = with_stages(json!([{"id": "c", "gate": "check"}]));
    ratchet(&mut f, &checked);
    assert_eq!(effective(&f, &checked, "c").gate, "check");
    // A floor only tightens.
    let tighter = with_stages(json!([{"id": "c", "gate": "user"}]));
    ratchet(&mut f, &tighter);
    assert_eq!(effective(&f, &checked, "c").gate, "user");
}

/// A decision counts only for the outputs it was made on: a changed file voids it and the
/// stage waits for review again.
#[test]
fn a_changed_output_voids_the_decision() {
    let ws = tmp();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let m = manifest("user", json!({}));
    let mut f = Floors::new();
    ratchet(&mut f, &m);
    let st = &m.items[0].stages["a"];
    let fp = fingerprint(&ws, None, &st.outputs);
    assert_eq!(state("user", Some(st), None, &fp), "awaiting");
    let d = Decision { verdict: "approved".into(), fingerprint: fp.clone(), source: "window".into(), ..Default::default() };
    let mut ds = BTreeMap::new();
    ds.insert(decision_key(&ws.to_string_lossy(), "p", "i", "a"), d);
    let cell = |ds: &BTreeMap<String, Decision>| cells(&ws, &m, &f, ds).into_iter().find(|c| c.stage == "a").unwrap();
    assert_eq!(cell(&ds).state, "approved");
    assert!(cells(&ws, &m, &f, &ds).iter().all(|c| c.blocked_by.is_empty()), "b may start once a is approved");
    std::fs::write(ws.join("out/a.txt"), "v2, longer").unwrap();
    let c = cell(&ds);
    assert_ne!(c.fingerprint, fp);
    assert_eq!(c.state, "awaiting", "stale decision is void");
    let b = cells(&ws, &m, &f, &ds).into_iter().find(|c| c.stage == "b").unwrap();
    assert_eq!(b.blocked_by, vec!["a".to_string()]);
    // The listed paths count too.
    assert_ne!(fingerprint(&ws, None, &["out/a.txt".into(), "out/b.txt".into()]), c.fingerprint);
    let _ = std::fs::remove_dir_all(&ws);
}

/// An agent writing "approved" (or any decision word) into the file approves nothing.
#[test]
fn an_approved_field_in_the_manifest_is_ignored() {
    let ws = tmp();
    let m = manifest("user", json!({"approved": true, "verdict": "approved", "decision": {"by": "user"}}));
    let f = Floors::new();
    let cs = cells(&ws, &m, &f, &BTreeMap::new());
    assert_eq!(cs.iter().find(|c| c.stage == "a").unwrap().state, "awaiting");
    let b = board_json(&ws, &m, &f, &BTreeMap::new());
    assert_eq!(b["cells"]["i/a"]["state"], "awaiting");
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn only_ready_user_gated_cells_await_review() {
    let st = |s: &str| StageState { status: s.into(), ..Default::default() };
    assert_eq!(state("user", Some(&st("done")), None, "x"), "awaiting");
    assert_eq!(state("user", Some(&st("working")), None, "x"), "");
    assert_eq!(state("check", Some(&st("review")), None, "x"), "");
    let redo = Decision { verdict: "redo".into(), fingerprint: "x".into(), ..Default::default() };
    assert_eq!(state("user", Some(&st("review")), Some(&redo), "x"), "redo");
    assert_eq!(state("user", Some(&st("review")), Some(&redo), "y"), "awaiting");
}
