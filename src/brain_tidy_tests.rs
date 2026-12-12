use super::*;
use crate::brain::{Kind, Scope};
use std::path::PathBuf;

struct Tmp(PathBuf);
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
    scan(&Input { notes, other, today: "2026-12-11", budget_tokens: budget })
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
    let bad = |v: Value| parse_items(&v).unwrap_err();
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
    assert!(parse_items(&json!([{"op": "edit", "notes": ["a.md"], "new_body": "fine", "reason": "r"}])).is_ok());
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
fn junction(link: &std::path::Path, target: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
        .creation_flags(0x0800_0000)
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().unwrap().success();
    assert!(ok, "mklink /J failed");
}

/// A scratch folder outside the Brain, removed when the test ends (even if it fails). A
/// junction pointing into it is removed as a link by the owning `Tmp`, never followed.
#[cfg(windows)]
struct Out(std::path::PathBuf);

#[cfg(windows)]
impl Out {
    fn new(name: &str) -> Out {
        let d = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Out(d)
    }
}

#[cfg(windows)]
impl Drop for Out {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
#[test]
fn archive_refuses_a_junction_at_the_source_folder_or_the_archive_folder() {
    // The note's folder is a junction: the source path is refused.
    let (t, b) = brain("junc-src");
    let rel = put(&b, "Moves", "x");
    let out = Out::new("orch-tidy-out");
    std::fs::rename(t.0.join(".orchestrator").join("brain").join("facts"), out.0.join("facts-real")).unwrap();
    junction(&t.0.join(".orchestrator").join("brain").join("facts"), &out.0.join("facts-real"));
    assert!(b.archive(&rel).is_err());
    assert!(out.0.join("facts-real/moves.md").is_file(), "nothing moved through the link");
    std::fs::remove_dir(t.0.join(".orchestrator").join("brain").join("facts")).unwrap();

    // archive/ is a junction: nothing is moved out of the Brain through it.
    let (t, b) = brain("junc-dst");
    let rel = put(&b, "Moves", "x");
    let out = Out::new("orch-tidy-out2");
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
