use super::*;
use crate::brain::{Kind, Scope};
use std::path::PathBuf;
#[cfg(windows)]
use crate::brain::tests::junction;

struct Tmp(PathBuf);
impl Tmp {
    /// A scratch folder outside any Brain; a junction pointing into it is removed as a link, never followed.
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn brain(name: &str) -> (Tmp, Brain) {
    let d = std::env::temp_dir().join(format!("orch-tidy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let b = Brain::open(&Scope::Workspace(d.clone())).unwrap();
    (Tmp(d), b)
}

fn put(b: &Brain, title: &str, body: &str) -> String {
    b.write(&Note { title: title.into(), kind: Kind::Fact, body: body.into(), source: "test".into(), ..Default::default() }).unwrap()
}

fn note(title: &str, body: &str) -> Note {
    Note { title: title.into(), body: body.into(), updated: "2026-12-01".into(), ..Default::default() }
}

fn item(op: &str, notes: &[&str], body: Option<&str>) -> Item {
    Item { op: op.into(), notes: notes.iter().map(|s| s.to_string()).collect(), new_body: body.map(str::to_string), parts: vec![], reason: "because".into() }
}

fn checks(found: &[Finding]) -> Vec<&'static str> {
    found.iter().map(|f| f.check).collect()
}

fn scan_of(notes: &[(String, Note)], other: &[(String, Note)], budget: usize) -> Vec<Finding> {
    scan(&Input { notes, other, today: "2026-12-11", budget_tokens: budget, central: false })
}

#[test]
fn the_checks_find_what_they_name() {
    let mut old = note("Old thing", "x");
    old.updated = "2026-01-01".into();
    let mut gone = note("Gone", "y");
    gone.expires = Some("2026-12-01".into());
    let mut pinned = note("Pinned big", &"word ".repeat(100));
    pinned.pinned = true;
    let notes = vec![
        ("facts/old-thing.md".to_string(), old),
        ("facts/gone.md".to_string(), gone),
        ("facts/linker.md".to_string(), note("Linker", "see [[Missing one]] and [[Pinned big]]")),
        ("facts/pinned-big.md".to_string(), pinned),
        ("facts/build-lock.md".to_string(), note("Build needs the lock", "a")),
        ("facts/build-lock-2.md".to_string(), note("Build needs the lock!", "b")),
    ];
    let other = vec![("facts/x.md".to_string(), note("old thing", "other brain"))];
    let f = scan_of(&notes, &other, 10);
    let on = |c: &str| f.iter().filter(|x| x.check == c).flat_map(|x| x.notes.clone()).collect::<Vec<_>>();
    assert_eq!(on("expired"), ["facts/gone.md"]);
    assert_eq!(on("stale"), ["facts/old-thing.md"]);
    assert!(on("orphan").contains(&"facts/linker.md".to_string()) && !on("orphan").contains(&"facts/pinned-big.md".to_string()), "{:?}", on("orphan"));
    assert_eq!(on("broken_link"), ["facts/linker.md"]);
    assert_eq!(on("near_duplicate"), ["facts/build-lock.md", "facts/build-lock-2.md"]);
    assert_eq!(on("cross_scope_duplicate"), ["facts/old-thing.md"]);
    assert_eq!(on("over_budget"), ["facts/pinned-big.md"]);
}

#[test]
fn a_tidy_brain_has_no_findings_and_a_pinned_note_is_never_stale() {
    let mut p = note("Pinned old", "z");
    p.pinned = true;
    p.updated = "2020-01-01".into();
    let notes = vec![("facts/pinned-old.md".to_string(), p), ("facts/a.md".to_string(), note("Alpha rule", "see [[Pinned old]]"))];
    let f = scan_of(&notes, &[], 4500);
    assert_eq!(checks(&f), ["orphan"], "only Alpha (nothing links to it): {f:?}");
}

#[test]
fn the_item_hash_covers_op_notes_and_new_body_and_not_the_reason() {
    let a = item("edit", &["facts/a.md"], Some("new"));
    assert_eq!(a.hash(), item("edit", &["facts/a.md"], Some("new")).hash());
    let mut r = a.clone();
    r.reason = "something else".into();
    assert_eq!(a.hash(), r.hash());
    for other in [item("merge", &["facts/a.md"], Some("new")), item("edit", &["facts/b.md"], Some("new")), item("edit", &["facts/a.md"], Some("newer")), item("edit", &["facts/a.md"], None)] {
        assert_ne!(a.hash(), other.hash(), "{other:?}");
    }
    let mut s = a.clone();
    s.parts = vec![Part { title: "T".into(), body: "B".into() }];
    assert_ne!(a.hash(), s.hash(), "a split's parts are part of what is approved");
}

#[test]
fn proposals_with_the_wrong_shape_are_refused() {
    let bad = |v: Value| parse_items(&v, &OPS).unwrap_err();
    assert!(bad(json!([])).contains("non-empty"));
    assert!(bad(json!([{"op": "delete", "notes": ["a"], "reason": "r"}])).contains("op must be"));
    assert!(bad(json!([{"op": "merge", "notes": ["a.md"], "new_body": "x", "reason": "r"}])).contains("merge needs"));
    assert!(bad(json!([{"op": "edit", "notes": ["a.md"], "reason": "r"}])).contains("edit needs"));
    assert!(bad(json!([{"op": "archive", "notes": ["a.md"], "new_body": "x", "reason": "r"}])).contains("archive needs"));
    assert!(bad(json!([{"op": "split", "notes": ["a.md"], "new_body": "x", "reason": "r"}])).contains("split needs"));
    assert!(bad(json!([{"op": "unpin", "notes": ["a.md", "b.md"], "reason": "r"}])).contains("unpin needs"));
    assert!(bad(json!([{"op": "edit", "notes": ["a.md"], "new_body": "x"}])).contains("reason"));
    assert!(bad(json!([{"op": "edit", "notes": ["a.md", "a.md"], "new_body": "x", "reason": "r"}])).contains("twice"));
    let secret = format!("key {}{}{}", "sk", "-ant-api", "03-A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6");
    assert!(bad(json!([{"op": "edit", "notes": ["a.md"], "new_body": secret, "reason": "r"}])).contains("secret"));
    let long = "x".repeat(NOTE_MAX_CHARS + 1);
    assert!(bad(json!([{"op": "edit", "notes": ["a.md"], "new_body": long, "reason": "r"}])).contains("over"));
    assert!(parse_items(&json!([{"op": "edit", "notes": ["a.md"], "new_body": "fine", "reason": "r"}]), &OPS).is_ok());
}

#[test]
fn items_may_not_overlap_and_must_name_real_notes() {
    let (_t, b) = brain("check");
    let rel = put(&b, "Real", "body");
    let all = b.list();
    assert!(item("edit", &[&rel], Some("x")).check_against(&all).is_ok());
    assert!(item("edit", &["facts/nope.md"], Some("x")).check_against(&all).is_err());
    assert!(item("edit", &["../../x.md"], Some("x")).check_against(&all).is_err(), "a path outside the Brain names no note");
    assert!(item("unpin", &[&rel], None).check_against(&all).unwrap_err().contains("isn't pinned"));
    assert!(check_disjoint(&[item("edit", &["a"], Some("x")), item("archive", &["a"], None)]).is_err());
}

#[test]
fn edit_rewrites_through_the_brain_and_keeps_the_notes_fields() {
    let (_t, b) = brain("edit");
    let rel = put(&b, "Edit me", "old text");
    let it = item("edit", &[&rel], Some("new text"));
    let base = it.bases(&b.list());
    apply_item(&b, &it, &base).unwrap();
    let n = b.read(&rel).unwrap();
    assert_eq!((n.body.as_str(), n.source.as_str(), n.title.as_str()), ("new text", "test", "Edit me"));
}

#[test]
fn a_note_changed_since_the_proposal_is_not_overwritten() {
    let (_t, b) = brain("changed");
    let rel = put(&b, "Moves", "version one");
    let it = item("edit", &[&rel], Some("proposed"));
    let base = it.bases(&b.list());
    put(&b, "Moves", "version two, written by someone since");
    assert!(apply_item(&b, &it, &base).unwrap_err().contains("changed since"));
    assert_eq!(b.read(&rel).unwrap().body, "version two, written by someone since");
}

#[test]
fn the_brains_secret_guard_still_applies_to_an_applied_edit() {
    let (_t, b) = brain("secret");
    let rel = put(&b, "Safe", "fine");
    let secret = format!("{}{}", "ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    let it = Item { new_body: Some(format!("token {secret}")), ..item("edit", &[&rel], None) };
    // The shape check refuses it first; the guard is also checked at the write itself.
    assert!(apply_item(&b, &it, &it.bases(&b.list())).is_err());
    assert_eq!(b.read(&rel).unwrap().body, "fine");
}

#[test]
fn archive_moves_the_note_out_of_every_read_and_keeps_the_file() {
    let (t, b) = brain("archive");
    let rel = put(&b, "Retire me", "old");
    let keep = put(&b, "Stay", "no links here");
    let it = item("archive", &[&rel], None);
    apply_item(&b, &it, &it.bases(&b.list())).unwrap();
    assert!(b.read(&rel).is_err());
    assert_eq!(b.list().iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [keep]);
    assert!(t.0.join(".orchestrator/brain/archive/retire-me.md").is_file());
}

#[test]
fn archiving_a_note_that_another_note_links_to_is_refused() {
    let (_t, b) = brain("linked");
    let target = put(&b, "Target", "t");
    put(&b, "Pointer", "see [[Target]]");
    let it = item("archive", &[&target], None);
    assert!(apply_item(&b, &it, &it.bases(&b.list())).unwrap_err().contains("still links"));
    assert!(b.read(&target).is_ok());
}

#[test]
fn merge_keeps_the_first_note_with_the_new_text_and_archives_the_rest() {
    let (_t, b) = brain("merge");
    let a = put(&b, "First", "aaa");
    let c = put(&b, "Second", "bbb");
    let it = item("merge", &[&a, &c], Some("aaa and bbb"));
    apply_item(&b, &it, &it.bases(&b.list())).unwrap();
    assert_eq!(b.read(&a).unwrap().body, "aaa and bbb");
    assert!(b.read(&c).is_err());
}

#[test]
fn split_writes_the_parts_as_new_notes_and_refuses_a_clashing_title() {
    let (_t, b) = brain("split");
    let a = put(&b, "Big", "part one\npart two");
    put(&b, "Taken", "exists");
    let mut it = item("split", &[&a], Some("part one"));
    it.parts = vec![Part { title: "Taken".into(), body: "x".into() }];
    assert!(apply_item(&b, &it, &it.bases(&b.list())).unwrap_err().contains("title no existing note has"));
    assert_eq!(b.read(&a).unwrap().body, "part one\npart two", "nothing changed");
    it.parts = vec![Part { title: "Part two".into(), body: "part two".into() }];
    apply_item(&b, &it, &it.bases(&b.list())).unwrap();
    assert_eq!(b.read(&a).unwrap().body, "part one");
    assert_eq!(b.read("Part two").unwrap().body, "part two");
}

#[test]
fn unpin_unpins() {
    let (_t, b) = brain("unpin");
    let rel = put(&b, "Pinned", "p");
    b.set_pinned(&rel, true).unwrap();
    let it = item("unpin", &[&rel], None);
    apply_item(&b, &it, &it.bases(&b.list())).unwrap();
    assert!(!b.read(&rel).unwrap().pinned);
}

#[cfg(windows)]
#[test]
fn archive_refuses_a_junction_at_the_source_folder_or_the_archive_folder() {
    // The note's folder is a junction: the source path is refused.
    let (t, b) = brain("junc-src");
    let rel = put(&b, "Moves", "x");
    let out = Tmp::new("orch-tidy-out");
    std::fs::rename(t.0.join(".orchestrator").join("brain").join("facts"), out.0.join("facts-real")).unwrap();
    junction(&t.0.join(".orchestrator").join("brain").join("facts"), &out.0.join("facts-real"));
    assert!(b.archive(&rel).is_err());
    assert!(out.0.join("facts-real/moves.md").is_file(), "nothing moved through the link");
    std::fs::remove_dir(t.0.join(".orchestrator").join("brain").join("facts")).unwrap();

    // archive/ is a junction: nothing is moved out of the Brain through it.
    let (t, b) = brain("junc-dst");
    let rel = put(&b, "Moves", "x");
    let out = Tmp::new("orch-tidy-out2");
    std::fs::remove_dir_all(t.0.join(".orchestrator").join("brain").join("archive")).unwrap();
    junction(&t.0.join(".orchestrator").join("brain").join("archive"), &out.0);
    assert!(b.archive(&rel).is_err());
    assert!(b.read(&rel).is_ok(), "the note stayed");
    assert_eq!(std::fs::read_dir(&out.0).unwrap().count(), 0, "nothing landed outside the Brain");
    std::fs::remove_dir(t.0.join(".orchestrator").join("brain").join("archive")).unwrap();
}

#[cfg(windows)]
#[test]
fn the_diff_redacts_a_saved_secret_in_every_text() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("orch-tidy-vault-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let v = crate::vault::Vault::load(dir.join("vault.json"));
    let value = format!("{}{}", "zq9-tidyvault-", "value-4417-unique");
    v.set("ws", "TIDY_TEST", &value, "approved").unwrap();
    let stored = json!({"items": [{"hash": "h", "op": "split", "notes": ["facts/a.md"], "reason": format!("why {value}"), "new_body": format!("kept {value}"),
        "parts": [{"title": format!("T {value}"), "body": format!("part {value}")}], "base": ["b"], "old": [{"rel": "facts/a.md", "title": format!("A {value}"), "body": format!("old {value}")}]}]});
    let d = diff_json(&stored).to_string();
    let l = view_json(&stored).to_string();
    v.remove("ws", "TIDY_TEST");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!d.contains(&value) && !l.contains(&value), "{d} {l}");
    assert!(!d.contains("\"base\""), "the base hashes aren't shown");
}

// ---------------------------------------------------------------- compress (D18)

fn lesson(b: &Brain, title: &str, body: &str, pinned: bool) -> String {
    b.write(&Note { title: title.into(), kind: Kind::Gotcha, tags: vec!["lesson".into(), "lesson-project".into()], body: body.into(), pinned, source: "test".into(), ..Default::default() }).unwrap()
}

fn applied(b: &Brain, it: &Item) -> Result<(String, Applied), String> {
    apply_compress(b, it, &it.bases(&b.list()))
}

#[test]
fn compress_rejects_tighten_or_merge_dropping_rule_sentence() {
    let (_t, b) = brain("crule");
    let a = lesson(&b, "Kill safety", "Long story about an incident. Never kill a process by name. It was bad.", false);
    let c = lesson(&b, "Kill more", "You must check the PID first.", false);
    let all = b.list();
    let drop = item("tighten", &[&a], Some("Kill only your own processes."));
    assert!(drop.compress_check(&all).unwrap_err().contains("drops a rule sentence"), "tighten that drops the rule");
    let keep = item("tighten", &[&a], Some("- never kill a process by NAME"));
    keep.compress_check(&all).expect("the same rule sentence, case and spacing aside, is kept");
    let merge_drop = item("merge", &[&a, &c], Some("Never kill a process by name."));
    assert!(merge_drop.compress_check(&all).unwrap_err().contains("you must check the pid first"), "a merge that drops the second note's rule");
    item("merge", &[&a, &c], Some("Never kill a process by name. You must check the PID first.")).compress_check(&all).expect("both rules kept");
    let long = format!("never {}", "word ".repeat(100));
    assert!(item("tighten", &[&a], Some(&long)).compress_check(&all).unwrap_err().contains("cleanly"), "an unsplittable rule text is refused");
    assert!(applied(&b, &drop).is_err() && b.read(&a).unwrap().body.contains("Never kill"), "apply re-runs the check");
}

#[test]
fn compress_never_gists_or_archives_pinned_or_safety() {
    let (_t, b) = brain("csafe");
    let p = lesson(&b, "Pinned one", "plain text", true);
    let s = lesson(&b, "Safety one", "Don't push to main.", false);
    let t = lesson(&b, "Banned tools", "plain body", false);
    let ok = lesson(&b, "Plain one", "a long plain lesson about colours", false);
    let all = b.list();
    for r in [&p, &s, &t] {
        for op in ["gist", "archive"] {
            let it = item(op, &[r], (op == "gist").then_some("short"));
            assert!(it.compress_check(&all).unwrap_err().contains("never gisted or archived"), "{op} {r}");
        }
    }
    item("gist", &[&ok], Some("colours")).compress_check(&all).unwrap();
    item("archive", &[&ok], None).compress_check(&all).unwrap();
    let fact = put(&b, "Not a lesson", "x");
    assert!(item("archive", &[&fact], None).compress_check(&b.list()).unwrap_err().contains("isn't a lesson"));
}

#[test]
fn compress_apply_rechecks_note_changed_after_propose() {
    let (_t, b) = brain("crecheck");
    let a = lesson(&b, "Alpha", "plain alpha text", false);
    let c = lesson(&b, "Gamma", "plain gamma text", false);
    let ga = item("gist", &[&a], Some("alpha"));
    let gc = item("archive", &[&c], None);
    let (ba, bc) = (ga.bases(&b.list()), gc.bases(&b.list()));
    ga.compress_check(&b.list()).unwrap();
    gc.compress_check(&b.list()).unwrap();
    b.set_pinned(&a, true).unwrap();
    assert!(apply_compress(&b, &ga, &ba).unwrap_err().contains("pinned"), "pinned since the proposal: refused (the body is the same)");
    let mut n = b.read(&c).unwrap();
    n.body = "plain gamma text. Never delete it.".into();
    b.write(&n).unwrap();
    assert!(apply_compress(&b, &gc, &bc).is_err(), "given a rule sentence since: refused");
    assert!(b.read(&c).is_ok(), "nothing archived");
}

#[test]
fn compress_apply_rechecks_gist_format() {
    let (_t, b) = brain("cgist");
    let a = lesson(&b, "Alpha", "plain alpha text", false);
    for bad in ["", "two\nlines", "# heading", "--- front", &"x".repeat(GIST_MAX + 1), " padded"] {
        let it = item("gist", &[&a], Some(bad));
        assert!(applied(&b, &it).is_err(), "{bad:?} is refused at apply");
    }
    assert!(applied(&b, &item("gist", &[&a], Some(&"x".repeat(GIST_MAX)))).is_ok());
}

#[test]
fn compress_undo_of_merge_removes_merged_note() {
    let (_t, b) = brain("cundo");
    let a = lesson(&b, "Alpha", "alpha one", false);
    let c = lesson(&b, "Alpha two", "alpha two", false);
    let (_, ap) = applied(&b, &item("merge", &[&a, &c], Some("MERGED alpha"))).unwrap();
    assert_eq!(b.read(&a).unwrap().body, "MERGED alpha");
    assert!(b.read(&c).is_err());
    let back = Applied::from_json(&ap.to_json()).unwrap();
    assert_eq!(back, ap, "the undo record round-trips through the card");
    undo_compress(&b, &back).unwrap();
    assert_eq!((b.read(&a).unwrap().body, b.read(&c).unwrap().body), ("alpha one".to_string(), "alpha two".to_string()));
    let arch: Vec<String> = std::fs::read_dir(b.root().join("archive")).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    assert!(arch.iter().any(|t| t.contains("MERGED alpha")), "the merged note went to archive/, never deleted");
    assert!(b.list().iter().all(|(_, n)| n.body != "MERGED alpha"));
}

#[test]
fn compress_undo_refuses_a_note_changed_since() {
    let (_t, b) = brain("cundo2");
    let a = lesson(&b, "Alpha", "alpha one", false);
    let (_, ap) = applied(&b, &item("tighten", &[&a], Some("alpha"))).unwrap();
    let mut n = b.read(&a).unwrap();
    n.body = "edited by hand".into();
    b.write(&n).unwrap();
    assert!(undo_compress(&b, &ap).unwrap_err().contains("changed since"));
    assert_eq!(b.read(&a).unwrap().body, "edited by hand", "nothing undone");
}

#[test]
fn compress_propose_twice_refused() {
    let (_t, b) = brain("cprop");
    let a = lesson(&b, "Alpha", "plain alpha text", false);
    let all = b.list();
    let scope = format!("test-prop-{}", b.root().display());
    let items = json!([{"op": "gist", "notes": [a], "new_body": "alpha", "reason": "shorter"}]);
    assert!(compress_propose(&scope, &items, &all).unwrap_err().contains("no Compress lessons run"));
    let _run = compress_begin(&scope).unwrap();
    let bad = json!([{"op": "edit", "notes": [a], "new_body": "x", "reason": "r"}]);
    assert!(compress_propose(&scope, &bad, &all).is_err(), "edit isn't a compress op");
    assert_eq!(compress_propose(&scope, &items, &all).unwrap().len(), 1, "the first valid proposal goes in");
    assert!(compress_propose(&scope, &items, &all).unwrap_err().contains("already proposed"), "the run proposes once");
}

#[test]
fn compress_begin_one_run_per_scope() {
    let (a, b) = ("test-begin-a".to_string(), "test-begin-b".to_string());
    let g = compress_begin(&a).expect("first run");
    assert!(compress_begin(&a).is_none() && compress_running(&a), "a second run for the same Brain is refused");
    let h = compress_begin(&b).expect("another Brain runs on its own");
    drop(g);
    assert!(!compress_running(&a) && compress_begin(&a).is_some(), "the run ends with its guard");
    drop(h);
}

#[test]
fn pin_op_refuses_already_pinned() {
    let (_t, b) = brain("pinop");
    let a = lesson(&b, "Alpha", "Never alpha", true);
    let c = lesson(&b, "Gamma", "Never gamma", false);
    let it = item("pin", &[&a], None);
    assert!(it.check_against(&b.list()).unwrap_err().contains("already pinned"));
    assert!(apply_item(&b, &it, &it.bases(&b.list())).is_err());
    let it = item("pin", &[&c], None);
    apply_item(&b, &it, &it.bases(&b.list())).unwrap();
    assert!(b.read(&c).unwrap().pinned);
}
