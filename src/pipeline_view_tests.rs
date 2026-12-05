//! The phone's view of a cell (docs/pipeline-wave5-plan.md S0): per-file codes, the
//! evidence hash and code, `view_cell`, `view_fp`, `cell_etag` and `shown_decision`.

use super::*;
use serde_json::json;

fn no_dirs() -> Dirs {
    (vec![], vec![])
}

fn ws() -> crate::pipeline::tests::Tmp {
    let d = crate::pipeline::tests::tmp("pview");
    std::fs::create_dir_all(d.join("out")).unwrap();
    d
}

fn stage(v: serde_json::Value) -> StageState {
    serde_json::from_value(v).unwrap()
}

fn sha(b: &[u8]) -> String {
    crate::phone::sha256_hex_bytes(b)
}

/// Each arm of `outputs` sets its own code, parallel to `hashes`: a plain file `ok`, a
/// missing one `unavailable`, one over HASH_MAX `too_big`, one that can't be read (locked
/// by another handle) `unreadable`.
#[test]
fn outputs_sets_a_code_for_each_arm() {
    let ws = ws();
    std::fs::write(ws.join("out/ok.txt"), "v1").unwrap();
    std::fs::File::create(ws.join("out/big.bin")).unwrap().set_len(HASH_MAX + 1).unwrap();
    std::fs::write(ws.join("out/locked.txt"), "locked").unwrap();
    let lock = std::fs::OpenOptions::new().read(true).write(true).open(ws.join("out/locked.txt")).unwrap();
    lock.lock().unwrap();
    let list: Vec<String> = ["out/ok.txt", "out/missing.txt", "out/big.bin", "out/locked.txt"].map(String::from).to_vec();
    let o = outputs(&ws, None, &list, &no_dirs(), false);
    drop(lock);
    assert_eq!(o.codes, ["ok", "unavailable", "too_big", "unreadable"]);
    assert_eq!(o.hashes, [sha(b"v1"), String::new(), String::new(), String::new()]);
    assert!(o.codes.iter().all(|c| CODES.contains(c)));
    assert_eq!(o.evidence, None, "outputs alone carry no evidence");
}

/// The codes are new; the fingerprint's bytes are not: `outputs:<n>\n` then each listed
/// path, NUL, `sha256:<hex>` or why it has none, `\n` (every stored decision stays valid).
#[test]
fn codes_leave_the_fingerprint_bytes_unchanged() {
    use sha2::{Digest, Sha256};
    let ws = ws();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let list: Vec<String> = ["out/a.txt", "out/gone.txt"].map(String::from).to_vec();
    let mut h = Sha256::new();
    h.update(b"outputs:2\n");
    h.update(format!("out/a.txt\0sha256:{}\n", sha(b"v1")).as_bytes());
    h.update(b"out/gone.txt\0refused\n");
    let want: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(outputs(&ws, None, &list, &no_dirs(), false).fingerprint, want);
}

/// `review_outputs` keeps a check's evidence file's hash and code (it hashes it already);
/// a user gate, or a check with no evidence listed, has none.
#[test]
fn review_outputs_carries_the_evidence_hash_and_code() {
    let ws = ws();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    std::fs::write(ws.join("out/ev.txt"), "evidence").unwrap();
    let st = stage(json!({"status": "review", "outputs": ["out/a.txt"], "check": {"result": "fail", "evidence": "out/ev.txt"}}));
    assert_eq!(review_outputs(&ws, None, &st, true, &no_dirs(), false).evidence, Some((sha(b"evidence"), "ok")));
    assert_eq!(review_outputs(&ws, None, &st, false, &no_dirs(), false).evidence, None);
    let gone = stage(json!({"status": "review", "outputs": ["out/a.txt"], "check": {"result": "fail", "evidence": "out/nope.txt"}}));
    assert_eq!(review_outputs(&ws, None, &gone, true, &no_dirs(), false).evidence, Some((String::new(), "unavailable")));
    let none = stage(json!({"status": "review", "outputs": ["out/a.txt"], "check": {"result": "fail"}}));
    assert_eq!(review_outputs(&ws, None, &none, true, &no_dirs(), false).evidence, None);
}

/// A board cell keeps the outputs it was computed from (`view_cell` builds on them).
#[test]
fn a_cell_keeps_its_outputs() {
    let ws = ws();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let v = json!({"schema": "content-pipeline/1", "id": "p", "stages": [{"id": "a", "gate": "user"}],
        "items": [{"id": "i", "stages": {"a": {"status": "review", "outputs": ["out/a.txt", "out/b.txt"]}}}]});
    let m = crate::pipeline::parse(&v.to_string()).manifest.unwrap();
    let c = cells(&ws, "p", &m, &Floors::new(), &BTreeMap::new(), &no_dirs(), false).remove(0);
    assert_eq!(c.out, review_outputs(&ws, None, &m.items[0].stages["a"], false, &no_dirs(), false));
    assert_eq!(c.out.codes, ["ok", "unavailable"]);
    assert_eq!(c.fingerprint, c.out.fingerprint);
}

/// A hand-built `Outputs` (nothing on disk): names are the last path component through the
/// scrubber, labels too, and every hash and code is exactly `out`'s, in `hashes` order
/// (outputs, then each choice's file); one past the end is "" and `unavailable`.
#[test]
fn view_cell_takes_hashes_and_codes_only_from_out() {
    let st = stage(json!({"status": "review", "outputs": ["renders/day 1/a.png", "C:\\Users\\x\\b.txt", "d:c.txt"],
        "choices": [{"id": "c1", "label": "Warm", "path": "takes/c1.png"}, {"id": "c2", "label": "No file"}, {"id": "c3", "label": "Cold", "path": "takes\\c3.png"}],
        "check": {"result": "warn", "evidence": "logs/run/ev.txt"}}));
    let out = Outputs {
        fingerprint: "f".into(),
        hashes: ["h0", "h1", "", "hc1", "hc3"].map(String::from).to_vec(),
        codes: vec!["ok", "too_big", "unavailable", "ok", "unreadable"],
        evidence: Some(("hev".into(), "ok")),
        ..Default::default()
    };
    let scrub = |s: &str| format!("<{s}>");
    let v = view_cell(&out, &st, true, &scrub);
    let f = |slot: &str, name: &str, sha256: &str, code: &'static str| ViewFile { slot: slot.into(), name: name.into(), sha256: sha256.into(), code };
    assert_eq!(v.files, [f("o0", "<a.png>", "h0", "ok"), f("o1", "<b.txt>", "h1", "too_big"), f("o2", "<c.txt>", "", "unavailable")]);
    assert_eq!(v.choices, [
        ViewChoice { id: "c1".into(), label: "<Warm>".into(), file: Some(f("cc1", "<c1.png>", "hc1", "ok")) },
        ViewChoice { id: "c2".into(), label: "<No file>".into(), file: None },
        ViewChoice { id: "c3".into(), label: "<Cold>".into(), file: Some(f("cc3", "<c3.png>", "hc3", "unreadable")) },
    ]);
    assert_eq!(v.check, Some(ViewCheck { result_word: "warn", evidence: Some(f("e", "<ev.txt>", "hev", "ok")) }));
    assert!(!v.approvable());
    // A user gate has no check part, whatever the file says.
    assert_eq!(view_cell(&out, &st, false, &scrub).check, None);
    // Fewer hashes than files (fail closed): "" and unavailable, never a guess.
    let short = Outputs { hashes: vec!["h0".into()], codes: vec!["ok"], ..Default::default() };
    let v = view_cell(&short, &st, true, &scrub);
    assert_eq!(v.files[1], f("o1", "<b.txt>", "", "unavailable"));
    assert_eq!(v.choices[0].file, Some(f("cc1", "<c1.png>", "", "unavailable")));
    assert_eq!(v.check.unwrap().evidence, Some(f("e", "<ev.txt>", "", "unavailable")));
}

/// Approvable: every output and choice file `ok` (a choice without a file doesn't count).
#[test]
fn approvable_needs_every_output_and_choice_file_ok() {
    let st = stage(json!({"status": "review", "outputs": ["a.png"], "choices": [{"id": "c1", "path": "c1.png"}, {"id": "c2"}]}));
    let ok = Outputs { hashes: vec!["h".into(), "h".into()], codes: vec!["ok", "ok"], ..Default::default() };
    assert!(view_cell(&ok, &st, false, &|s| s.to_string()).approvable());
    for codes in [vec!["unavailable", "ok"], vec!["ok", "too_big"]] {
        let o = Outputs { codes, ..ok.clone() };
        assert!(!view_cell(&o, &st, false, &|s| s.to_string()).approvable());
    }
}

/// Only `pass`, `fail` and `warn` exactly are sent; no check is `none`; anything else `other`.
#[test]
fn result_words() {
    let w = |c: serde_json::Value| result_word(&stage(json!({"status": "review", "check": c})));
    assert_eq!([w(json!({"result": "pass"})), w(json!({"result": "fail"})), w(json!({"result": "warn"}))], ["pass", "fail", "warn"]);
    assert_eq!([w(json!({"result": "PASS"})), w(json!({"result": "pass "})), w(json!({"result": "looks fine"}))], ["other"; 3]);
    assert_eq!(result_word(&stage(json!({"status": "review"}))), "none");
}

fn file(slot: &str, name: &str, sha256: &str, code: &'static str) -> ViewFile {
    ViewFile { slot: slot.into(), name: name.into(), sha256: sha256.into(), code }
}

fn base_view() -> ViewCell {
    ViewCell {
        files: vec![file("o0", "a.png", "aa", "ok"), file("o1", "b.png", "", "unavailable")],
        choices: vec![
            ViewChoice { id: "c1".into(), label: "Warm".into(), file: Some(file("cc1", "c1.png", "cc", "ok")) },
            ViewChoice { id: "c2".into(), label: "Cold".into(), file: None },
        ],
        check: Some(ViewCheck { result_word: "fail", evidence: Some(file("e", "ev.txt", "ee", "ok")) }),
    }
}

/// `view_fp` changes with each file's slot, name, sha256 and code, each choice field (its
/// file's too), the result word and the evidence file's fields, each on its own; it is
/// stable otherwise, and the length prefixes keep field boundaries apart.
#[test]
fn view_fp_changes_with_each_field() {
    let base = view_fp(&base_view());
    assert_eq!(view_fp(&base_view()), base);
    assert_eq!(base.len(), 64);
    type Edit = fn(&mut ViewCell);
    let edits: Vec<(&str, Edit)> = vec![
        ("file slot", |v| v.files[0].slot = "o9".into()),
        ("file name", |v| v.files[0].name = "z.png".into()),
        ("file sha256", |v| v.files[0].sha256 = "ab".into()),
        ("file code", |v| v.files[0].code = "unreadable"),
        ("second file code", |v| v.files[1].code = "too_big"),
        ("a file less", |v| { v.files.pop(); }),
        ("choice id", |v| v.choices[0].id = "c9".into()),
        ("choice label", |v| v.choices[0].label = "Warmer".into()),
        ("choice file slot", |v| v.choices[0].file.as_mut().unwrap().slot = "cc9".into()),
        ("choice file name", |v| v.choices[0].file.as_mut().unwrap().name = "other.png".into()),
        ("choice file sha256", |v| v.choices[0].file.as_mut().unwrap().sha256 = "cd".into()),
        ("choice file code", |v| v.choices[0].file.as_mut().unwrap().code = "too_big"),
        ("choice file dropped", |v| v.choices[0].file = None),
        ("a choice less", |v| { v.choices.pop(); }),
        ("result word", |v| v.check.as_mut().unwrap().result_word = "warn"),
        ("no check", |v| v.check = None),
        ("evidence slot", |v| v.check.as_mut().unwrap().evidence.as_mut().unwrap().slot = "x".into()),
        ("evidence name", |v| v.check.as_mut().unwrap().evidence.as_mut().unwrap().name = "log.txt".into()),
        ("evidence sha256", |v| v.check.as_mut().unwrap().evidence.as_mut().unwrap().sha256 = "ef".into()),
        ("evidence code", |v| v.check.as_mut().unwrap().evidence.as_mut().unwrap().code = "unavailable"),
        ("no evidence", |v| v.check.as_mut().unwrap().evidence = None),
        // Bytes moved across a boundary: "a.png" + "aa" vs "a.pnga" + "a".
        ("boundary", |v| { v.files[0].name = "a.pnga".into(); v.files[0].sha256 = "a".into(); }),
    ];
    let mut seen = BTreeSet::from([base.clone()]);
    for (what, edit) in edits {
        let mut v = base_view();
        edit(&mut v);
        let fp = view_fp(&v);
        assert_ne!(fp, base, "{what} doesn't change view_fp");
        assert!(seen.insert(fp), "{what} collides with another edit");
    }
}

fn decided(verdict: &str, at: f64) -> Decision {
    Decision { verdict: verdict.into(), at, fingerprint: "f".into(), source: "window".into(), ..Default::default() }
}

/// `cell_etag` changes with each input on its own (ids, status, kind, state, the view,
/// the verdict and the time in whole ms) and is stable otherwise: a time within the same
/// millisecond and a decision's note, source or fingerprint don't change it.
#[test]
fn cell_etag_changes_with_each_input() {
    let v = base_view();
    let d = decided("approved", 1_795_887_000.5);
    let ids = ["p", "i", "s"];
    let base = cell_etag(ids, &v, "review", "user", "approved", Some(&d));
    assert_eq!(base.len(), 64);
    assert_eq!(cell_etag(ids, &v, "review", "user", "approved", Some(&d)), base);
    let same_ms = Decision { at: 1_795_887_000.500_4, note: "a note".into(), source: "client:X".into(), fingerprint: "g".into(), ..d.clone() };
    assert_eq!(cell_etag(ids, &v, "review", "user", "approved", Some(&same_ms)), base);
    let mut v2 = base_view();
    v2.files[0].code = "unreadable";
    let later = decided("approved", 1_795_887_000.501);
    let redo = decided("redo", 1_795_887_000.5);
    let changed = [
        ("pid", cell_etag(["q", "i", "s"], &v, "review", "user", "approved", Some(&d))),
        ("item", cell_etag(["p", "j", "s"], &v, "review", "user", "approved", Some(&d))),
        ("stage", cell_etag(["p", "i", "t"], &v, "review", "user", "approved", Some(&d))),
        ("status", cell_etag(ids, &v, "done", "user", "approved", Some(&d))),
        ("kind", cell_etag(ids, &v, "review", "check", "approved", Some(&d))),
        ("state", cell_etag(ids, &v, "review", "user", "awaiting", Some(&d))),
        ("view_fp", cell_etag(ids, &v2, "review", "user", "approved", Some(&d))),
        ("verdict", cell_etag(ids, &v, "review", "user", "approved", Some(&redo))),
        ("at_ms", cell_etag(ids, &v, "review", "user", "approved", Some(&later))),
        ("undecided", cell_etag(ids, &v, "review", "user", "approved", None)),
    ];
    let mut seen = BTreeSet::from([base.clone()]);
    for (what, e) in changed {
        assert!(seen.insert(e), "{what} doesn't change the etag (or collides)");
    }
}

#[test]
fn at_ms_is_whole_milliseconds_rounded_down() {
    assert_eq!(at_ms(1_795_887_000.5), 1_795_887_000_500);
    assert_eq!(at_ms(1_795_887_000.123_4), 1_795_887_000_123);
    assert_eq!(at_ms(1.9999), 1999);
    assert_eq!(at_ms(0.0), 0);
}

/// The plan-review nit: the decision a cell shows (and its etag hashes) is filtered like
/// `cells` does. A stale stored decision (other fingerprint) or an approval on outputs that
/// can't be approved is never shown, so it can't make a valid phone etag differ.
#[test]
fn shown_decision_drops_a_stale_one_and_an_unapprovable_approval() {
    let now = Outputs { fingerprint: "f".into(), ..Default::default() };
    let bad = Outputs { problem: Some("out/a.txt: missing".into()), ..now.clone() };
    let fresh = decided("approved", 1.0);
    let stale = Decision { fingerprint: "old".into(), ..fresh.clone() };
    let redo = decided("redo", 1.0);
    let picked = decided("picked", 1.0);
    assert_eq!(shown_decision(Some(&fresh), &now), Some(&fresh));
    assert_eq!(shown_decision(Some(&stale), &now), None);
    assert_eq!(shown_decision(Some(&fresh), &bad), None);
    assert_eq!(shown_decision(Some(&picked), &bad), None);
    assert_eq!(shown_decision(Some(&redo), &bad), Some(&redo), "a redo stands on outputs that can't be approved");
    assert_eq!(shown_decision(None, &now), None);
    // So the etag over a stale stored decision is the undecided one.
    let v = base_view();
    assert_eq!(cell_etag(["p", "i", "s"], &v, "review", "user", "awaiting", shown_decision(Some(&stale), &now)),
        cell_etag(["p", "i", "s"], &v, "review", "user", "awaiting", None));
}

/// `cells` uses the same filter: a stale stored approval shows as awaiting, no decision.
#[test]
fn cells_show_no_stale_decision() {
    let ws = ws();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let v = json!({"schema": "content-pipeline/1", "id": "p", "stages": [{"id": "a", "gate": "user"}],
        "items": [{"id": "i", "stages": {"a": {"status": "review", "outputs": ["out/a.txt"]}}}]});
    let m = crate::pipeline::parse(&v.to_string()).manifest.unwrap();
    let key = decision_key(&ws.to_string_lossy(), "p", "i", "a");
    let ds = BTreeMap::from([(key, Decision { fingerprint: "old".into(), ..decided("approved", 1.0) })]);
    let c = cells(&ws, "p", &m, &Floors::new(), &ds, &no_dirs(), false).remove(0);
    assert_eq!((c.state, c.decision), ("awaiting", None));
}

/// The test-only cache poke replaces a cached hash and keeps its stamp; nothing cached: false.
#[test]
fn cache_put_replaces_a_cached_hash_under_the_same_stamp() {
    let ws = ws();
    std::fs::write(ws.join("out/a.txt"), "v1").unwrap();
    let list = vec!["out/a.txt".to_string()];
    let c = crate::pipeline_preview::open_plain(&ws, None, "out/a.txt", &[], &[]).unwrap();
    assert!(!cache_put(&c.key, "poison"), "nothing cached yet");
    assert_eq!(outputs(&ws, None, &list, &no_dirs(), true).hashes, [sha(b"v1")]);
    assert!(cache_put(&c.key, "poison"));
    assert_eq!(outputs(&ws, None, &list, &no_dirs(), true).hashes, ["poison"], "the cached read sees the poke");
    assert_eq!(outputs(&ws, None, &list, &no_dirs(), false).hashes, [sha(b"v1")], "an uncached read never does");
}
