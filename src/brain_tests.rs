use super::*;
use std::path::{Path, PathBuf};

/// A scratch folder that is removed when the test ends (a junction inside it is removed as
/// a link, never followed).
struct Tmp(PathBuf);

impl std::ops::Deref for Tmp {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("orch-brain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn ws_brain(name: &str) -> (Tmp, Brain) {
    let ws = scratch(name);
    let b = Brain::open(&Scope::Workspace(ws.to_path_buf())).unwrap();
    (ws, b)
}

fn note(title: &str, body: &str) -> Note {
    Note { title: title.into(), body: body.into(), ..Default::default() }
}

/// A junction (needs no admin rights on Windows) stands in for a symlink.
#[cfg(windows)]
pub(crate) fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
        .creation_flags(0x0800_0000)
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().unwrap().success();
    assert!(ok, "mklink /J failed: {link:?} -> {target:?}");
}

#[test]
fn brain_frontmatter_round_trip() {
    let n = Note {
        title: "Why \"quotes\": and colons".into(), kind: Kind::HowTo, tags: vec!["a b".into(), "c".into()],
        created: "2026-01-02".into(), updated: "2026-03-04".into(), source: "chat: \"x\"".into(),
        confidence: Confidence::Inferred, visibility: Visibility::Shared, pinned: true, expires: Some("2027-01-01".into()),
        supersedes: vec!["Old one".into()], body: "line one\n---\nline [[two]]\n".into(),
    };
    assert_eq!(parse(&render(&n), "how-to/x.md"), n);
    // An editor-made note without frontmatter: title from the file, kind from the folder.
    let p = parse("just text\n", "gotchas/some-name.md");
    assert_eq!((p.title.as_str(), p.kind, p.body.as_str()), ("some-name", Kind::Gotcha, "just text\n"));
}

#[test]
fn brain_slug_rules() {
    assert_eq!(slug("Hello, World! 2"), "hello-world-2");
    assert_eq!(slug("  --  "), "note");
    assert_eq!(slug("CON"), "con-note");
    let long = slug(&"ab ".repeat(100));
    assert!(long.len() <= 80 && !long.ends_with('-'));
    assert!(slug("Ünï").chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
}

#[test]
fn brain_write_read_and_central() {
    let (ws, b) = ws_brain("wr");
    let rel = b.write(&Note { kind: Kind::Decision, ..note("Use SQLite", "We chose SQLite.\nmore") }).unwrap();
    assert_eq!(rel, "decisions/use-sqlite.md");
    assert_eq!(b.read("Use SQLite").unwrap().body, "We chose SQLite.\nmore");
    assert_eq!(b.read(&rel).unwrap().kind, Kind::Decision);
    assert!(b.read("nothing here").is_err());
    assert!(std::fs::read_to_string(ws.join(".orchestrator/brain/log.md")).unwrap().contains("wrote decisions/use-sqlite.md"));
    assert!(std::fs::read_to_string(ws.join(".orchestrator/.gitignore")).unwrap() == "*\n");
    let data = scratch("central");
    let c = Brain::open(&Scope::Central(data.to_path_buf())).unwrap();
    c.write(&note("About me", "likes short answers")).unwrap();
    assert!(data.join("brain/facts/about-me.md").exists());
}

#[test]
fn brain_write_refuses_broken_links_and_long_bodies() {
    let (_ws, b) = ws_brain("links");
    assert_eq!(b.write(&note("A", "see [[Missing]]")), Err(WriteError::BrokenLink("Missing".into())));
    b.write(&note("Target", "x")).unwrap();
    b.write(&note("A", "see [[Target|t]] and [[A]]")).unwrap();
    let big = "x".repeat(NOTE_MAX_CHARS + 1);
    assert_eq!(b.write(&note("Big", &big)), Err(WriteError::TooLong(NOTE_MAX_CHARS + 1)));
    assert!(b.read("Big").is_err());
}

#[test]
fn brain_search_title_beats_body() {
    let (_ws, b) = ws_brain("bm25");
    b.write(&note("Deploy checklist", "steps for shipping")).unwrap();
    b.write(&note("Misc", "we talk about the deploy once here")).unwrap();
    b.write(&note("Other", "unrelated words")).unwrap();
    let hits = b.search("deploy", 5);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].title, "Deploy checklist");
    assert!(b.search("zzzz", 5).is_empty());
}

#[test]
fn brain_search_rebuilds_after_external_edit() {
    let (ws, b) = ws_brain("stamp");
    b.write(&note("Alpha", "first")).unwrap();
    assert!(b.search("zebra", 5).is_empty());
    // An editor adds a note and changes another behind the app's back.
    let dir = ws.join(".orchestrator/brain/facts");
    std::fs::write(dir.join("beta.md"), "the zebra note").unwrap();
    assert_eq!(b.search("zebra", 5)[0].rel, "facts/beta.md");
    std::fs::write(dir.join("beta.md"), "now a quagga note, longer").unwrap();
    assert!(b.search("zebra", 5).is_empty());
    assert_eq!(b.search("quagga", 5).len(), 1);
}

#[test]
fn brain_index_regenerated_on_write() {
    let (ws, b) = ws_brain("index");
    b.write(&Note { kind: Kind::Rule, ..note("Be brief", "Keep answers short.") }).unwrap();
    let idx = std::fs::read_to_string(ws.join(".orchestrator/brain/INDEX.md")).unwrap();
    assert!(idx.contains("## rules") && idx.contains("[[Be brief]] — Keep answers short."));
    b.write(&note("Second", "x")).unwrap();
    assert!(std::fs::read_to_string(ws.join(".orchestrator/brain/INDEX.md")).unwrap().contains("[[Second]]"));
    let brain_md = std::fs::read_to_string(ws.join(".orchestrator/brain/BRAIN.md")).unwrap();
    assert!(brain_md.starts_with("# Brain"));
}

#[test]
fn brain_set_pinned_shows_in_the_index_slice() {
    let (_ws, b) = ws_brain("pin");
    let rel = b.write(&note("Core one", &"w ".repeat(200))).unwrap();
    b.write(&note("Core two", &"v ".repeat(200))).unwrap();
    b.set_pinned(&rel, true).unwrap();
    b.set_pinned("facts/core-two.md", true).unwrap();
    assert!(b.index_slice_where(INDEX_TOKENS, &|_, _| true).contains("(pinned)"));
}

#[test]
fn brain_set_commit_on_and_off() {
    let ws = scratch("commit");
    let ig = ws.join(".orchestrator/.gitignore");
    set_commit(&ws, true).unwrap(); // no file yet
    assert_eq!(std::fs::read_to_string(&ig).unwrap(), OURS_GITIGNORE);
    set_commit(&ws, true).unwrap();
    set_commit(&ws, false).unwrap();
    assert_eq!(std::fs::read_to_string(&ig).unwrap(), "*\n");
    set_commit(&ws, true).unwrap();
    assert_eq!(std::fs::read_to_string(&ig).unwrap(), OURS_GITIGNORE);
}

#[test]
fn brain_set_commit_refuses_custom_content() {
    let ws = scratch("commit-custom");
    std::fs::create_dir_all(ws.join(".orchestrator")).unwrap();
    let ig = ws.join(".orchestrator/.gitignore");
    std::fs::write(&ig, "*\nmine/\n").unwrap();
    assert!(set_commit(&ws, true).is_err());
    assert!(set_commit(&ws, false).is_err());
    assert_eq!(std::fs::read_to_string(&ig).unwrap(), "*\nmine/\n");
}

#[cfg(windows)]
#[test]
fn brain_set_commit_refuses_links() {
    let ws = scratch("commit-link");
    let elsewhere = scratch("commit-link-target");
    junction(&ws.join(".orchestrator"), &elsewhere);
    assert!(set_commit(&ws, true).is_err());
    assert!(std::fs::read_dir(&*elsewhere).unwrap().next().is_none(), "nothing written through the link");
}

#[test]
fn brain_obsidian_uri_encodes() {
    let root = scratch("uri").join("my vault ü");
    std::fs::create_dir_all(&root).unwrap();
    let u = obsidian_uri(&root, Some("facts/a b.md")).unwrap();
    assert!(u.starts_with("obsidian://open?path="));
    assert!(u.contains("my%20vault%20%C3%BC") && u.contains("a%20b.md") && !u.contains(' ') && !u.contains('\\'));
    let v = obsidian_uri(&root, None).unwrap();
    assert!(v.ends_with("%C3%BC"));
}

#[test]
fn brain_obsidian_uri_refuses_outside_paths() {
    let root = scratch("uri2");
    for bad in ["../x.md", "facts/../../x.md", "C:\\x.md", "\\\\srv\\s\\x.md", "/x.md"] {
        assert!(obsidian_uri(&root, Some(bad)).is_err(), "{bad}");
    }
}

#[test]
fn brain_guard_refuses_dot_dot() {
    let (_ws, b) = ws_brain("dots");
    for bad in ["../../x.md", "decisions/../../../x.md", "../x.md"] {
        assert!(b.read(bad).is_err(), "{bad}");
        assert!(guard(&b.root, bad).is_err(), "{bad}");
    }
    assert!(guard(&b.root, "decisions/ok.md").is_ok());
}

#[test]
fn brain_guard_refuses_streams_reserved_and_absolute() {
    let (_ws, b) = ws_brain("syntax");
    for bad in ["a.md:evil", "facts/a.md:evil", "facts/a.md:evil.md", "facts/a.md::$DATA.md", "CON.md", "facts/nul.md", "facts/COM1.md", "facts/lpt9.txt.md", "facts/dots..md.",
        "facts/space .md ", "C:\\x.md", "\\\\?\\C:\\x.md", "\\\\srv\\s\\x.md", "/abs.md", "", "facts/x.txt", "INDEX.md", "brain.md", "log.md",
        ".obsidian/app.md", "facts/.obsidian/x.md", "facts/a?.md"] {
        assert!(guard(&b.root, bad).is_err(), "{bad:?} should be refused");
    }
    // The path join itself must refuse them: a rooted path would replace the base.
    for bad in ["\\\\srv\\s\\x.md", "\\\\?\\C:\\x.md", "C:\\x.md", "/abs.md", "\\abs.md"] {
        assert!(crate::tasks::confined_under(&b.root, bad).is_err(), "{bad:?}");
    }
    assert!(guard(&b.root, "facts/index.md").is_ok(), "only the top-level app files are reserved");
}

#[cfg(windows)]
#[test]
fn brain_guard_refuses_junctions() {
    let (ws, b) = ws_brain("junction");
    let outside = scratch("junction-out");
    std::fs::write(outside.join("secret.md"), "outside").unwrap();
    std::fs::remove_dir_all(ws.join(".orchestrator/brain/facts")).unwrap();
    junction(&ws.join(".orchestrator").join("brain").join("facts"), &outside);
    assert!(b.read("facts/secret.md").is_err());
    assert!(guard(&b.root, "facts/secret.md").is_err());
    assert!(b.write(&note("New", "x")).is_err());
    assert!(!outside.join("new.md").exists(), "nothing written through the junction");
    assert!(b.search("outside", 5).is_empty(), "a linked folder is not indexed");
    assert!(b.list().is_empty());
    // The Brain folder itself as a junction is refused at open.
    let ws2 = scratch("junction2");
    std::fs::create_dir_all(ws2.join(".orchestrator")).unwrap();
    junction(&ws2.join(".orchestrator").join("brain"), &outside);
    assert!(Brain::open(&Scope::Workspace(ws2.to_path_buf())).is_err());
}

fn key(parts: &[&str]) -> String {
    parts.concat()
}

#[test]
fn brain_write_refuses_secret_in_body_title_and_pem() {
    let (ws, b) = ws_brain("secrets");
    let pem = key(&["-----BEGIN ", "RSA PRIVATE", " KEY-----\nabc\n"]);
    assert!(matches!(b.write(&note("k", &pem)), Err(WriteError::Secret(_))));
    let tok = key(&["sk-", "ant-api03-", "abcdefghijklmnopqrstuv"]);
    assert!(matches!(b.write(&note("Has key", &format!("use {tok} here"))), Err(WriteError::Secret(_))));
    assert!(matches!(b.write(&note(&format!("title {tok}"), "x")), Err(WriteError::Secret(_))));
    let pw = key(&["pass", "word = ", "hunter2hunter2hunter2"]);
    assert!(matches!(b.write(&note("pw", &pw)), Err(WriteError::Secret(_))));
    assert!(b.list().is_empty(), "nothing was saved");
    let log = std::fs::read_to_string(ws.join(".orchestrator/brain/log.md")).unwrap();
    assert!(log.contains("refused: looks like a secret") && !log.contains(&tok));
}

#[cfg(windows)]
#[test]
fn brain_write_refuses_saved_vault_value() {
    let dir = scratch("vault");
    let v = crate::vault::Vault::load(dir.join("vault.json"));
    let value = key(&["zq9-brainvault-", "value-7731-unique"]);
    v.set("ws", "BRAIN_TEST", &value, "approved").unwrap();
    let (_ws, b) = ws_brain("vaultval");
    assert_eq!(b.write(&note("n", &format!("the value is {value}"))), Err(WriteError::Secret("a saved secret")));
    assert!(b.write(&note("n2", "harmless")).is_ok());
    // A note edited outside the app is redacted on read.
    std::fs::write(b.root.join("facts/raw.md"), format!("leaked {value}")).unwrap();
    assert!(!b.read("facts/raw.md").unwrap().body.contains(&value));
    assert!(b.search("leaked", 3).iter().all(|h| !h.snippet.contains(&value)));
    v.remove("ws", "BRAIN_TEST");
}

#[test]
fn brain_secret_shapes_are_refused() {
    let cases = [
        ("API key", key(&["sk-", "proj-", "abcdefghijklmnopqrstuvwx"])),
        ("API key", key(&["AI", "za", &"B".repeat(35)])),
        ("GitHub token", key(&["gh", "p_", &"a1".repeat(18)])),
        ("GitHub token", key(&["github_", "pat_", &"A1".repeat(20)])),
        ("cloud key", key(&["AK", "IA", "ABCDEFGHIJKLMNOP"])),
        ("slack bot", key(&["xo", "xb-", "1234567890-abcdefghij"])),
        ("telegram bot", key(&["123456789", ":", &"Ab_".repeat(12)])),
        ("jwt", key(&["ey", "Jhbgcioijiuzi1nij9", ".", "eyJzdWIiOiIxMjM0NTY3ODkw", ".", "abcdefghijk"])),
        ("assign", key(&["api_", "key: \"", "abcdefghij0123456789\""])),
    ];
    for (what, s) in cases {
        let t = format!("note text {s} more");
        assert!(generic_secret(&t).is_some(), "{what} not detected");
        assert!(matches!(secret_like(&t), Some(_)), "{what}");
    }
    for ok in ["sk-short", "the token is stored in the vault", "password: hunter2", "ghp_ short", "plain prose about keys and tokens", "AKIA lower"] {
        assert!(secret_like(ok).is_none(), "{ok:?} is not a secret");
    }
}

#[test]
fn brain_visibility_round_trip_and_fail_closed() {
    let mut n = note("V", "b");
    assert_eq!(n.visibility, Visibility::Orchestrator, "default is the closed value");
    assert!(render(&n).contains("visibility: orchestrator\n"));
    n.visibility = Visibility::Shared;
    assert!(render(&n).contains("visibility: shared\n"));
    assert_eq!(parse(&render(&n), "facts/v.md").visibility, Visibility::Shared);
    let with = |line: &str| parse(&format!("---\ntitle: \"V\"\n{line}---\nb"), "facts/v.md").visibility;
    assert_eq!(with("visibility: shared\n"), Visibility::Shared);
    assert_eq!(with("visibility: orchestrator\n"), Visibility::Orchestrator);
    assert_eq!(with(""), Visibility::Orchestrator, "missing key");
    assert_eq!(with("visibility: everyone\n"), Visibility::Orchestrator, "garbage");
    assert_eq!(with("visibility:\n"), Visibility::Orchestrator, "empty");
    assert_eq!(parse("no frontmatter", "facts/v.md").visibility, Visibility::Orchestrator);
    // Survives a write and read through the vault.
    let (_ws, b) = ws_brain("vis");
    b.write(&Note { visibility: Visibility::Shared, ..note("Shared one", "x") }).unwrap();
    assert_eq!(b.read("Shared one").unwrap().visibility, Visibility::Shared);
}

#[test]
fn brain_write_refuses_frontmatter_injection_in_dates() {
    let (_ws, b) = ws_brain("inject");
    let inj = "2027-01-01\npinned: true\nvisibility: shared";
    assert!(matches!(b.write(&Note { expires: Some(inj.into()), ..note("E", "x") }), Err(WriteError::BadField(_))));
    assert!(matches!(b.write(&Note { created: inj.into(), ..note("C", "x") }), Err(WriteError::BadField(_))));
    for bad in ["tomorrow", "2027-13-01", "2027-1-1", "", "2027-01-01 ", "2027-01-32"] {
        assert!(matches!(b.write(&Note { expires: Some(bad.into()), ..note("E", "x") }), Err(WriteError::BadField(_))), "{bad:?}");
    }
    assert!(b.list().is_empty(), "nothing saved");
    let rel = b.write(&Note { expires: Some("2027-01-01".into()), created: "2026-02-03".into(), ..note("Ok", "x") }).unwrap();
    let n = b.read(&rel).unwrap();
    assert_eq!((n.expires.as_deref(), n.created.as_str(), n.pinned), (Some("2027-01-01"), "2026-02-03", false));
    // A hand-edited file with a junk date doesn't carry it forward.
    assert_eq!(parse("---\ntitle: x\nexpires: soon\ncreated: ??\n---\n", "facts/x.md").expires, None);
}

#[test]
fn brain_reserved_names_extended() {
    for bad in ["CONIN$.md", "conout$.md", "facts/COM\u{b9}.md", "facts/COM\u{b2}.md", "LPT\u{b3}.md", "facts/CON .md", "facts/aux .txt.md", "facts/nul  .md"] {
        assert!(is_reserved(bad.rsplit('/').next().unwrap()), "{bad}");
    }
    assert!(!is_reserved("console.md") && !is_reserved("com10.md"));
}

#[test]
fn brain_worker_visible_is_fail_closed() {
    let with = |line: &str| parse(&format!("---\ntitle: \"V\"\n{line}---\nb"), "facts/v.md");
    assert!(worker_visible(&with("visibility: shared\n")));
    assert!(worker_visible(&with("visibility:  SHARED \n")), "trimmed, any case");
    assert!(!worker_visible(&with("visibility: orchestrator\n")));
    assert!(!worker_visible(&with("")), "missing");
    assert!(!worker_visible(&with("visibility: everyone\n")), "garbage");
    assert!(!worker_visible(&parse("no frontmatter", "facts/v.md")));
}

#[test]
fn brain_read_and_search_redact_titles() {
    let dir = scratch("titlevault");
    let v = crate::vault::Vault::load(dir.join("vault.json"));
    let value = key(&["zq9-brain-title-", "value-4417-unique"]);
    v.set("ws", "BRAIN_TITLE_TEST", &value, "approved").unwrap();
    let (_ws, b) = ws_brain("titleredact");
    std::fs::write(b.root.join("facts/raw.md"), format!("---\ntitle: \"leak {value}\"\ntype: fact\n---\nbody about tangerines")).unwrap();
    assert!(!b.read("facts/raw.md").unwrap().title.contains(&value), "read() title");
    let hits = b.search("tangerines", 3);
    assert!(!hits.is_empty() && hits.iter().all(|h| !h.title.contains(&value)), "search hit title");
    v.remove("ws", "BRAIN_TITLE_TEST");
}

#[test]
fn brain_obsidian_uri_none_refuses_a_linked_parent_folder() {
    let ws = scratch("uriparent");
    let real = scratch("uriparent-real");
    std::fs::create_dir_all(real.join("brain")).unwrap();
    junction(&ws.join(".orchestrator"), &real);
    let root = ws.join(".orchestrator").join("brain");
    assert!(obsidian_uri(&root, None).is_err(), "None must refuse a linked parent folder");
    assert!(obsidian_uri(&root, Some("facts/a.md")).is_err(), "Some must refuse a linked parent folder");
}

#[test]
fn brain_read_and_search_redact_tags_source_supersedes_and_rel() {
    let dir = scratch("fieldvault");
    let v = crate::vault::Vault::load(dir.join("vault.json"));
    let value = key(&["zq9-brain-field-", "value-5528-unique"]);
    v.set("ws", "BRAIN_FIELD_TEST", &value, "approved").unwrap();
    let (_ws, b) = ws_brain("fieldredact");
    let rel = format!("facts/leak-{value}.md");
    std::fs::write(b.root.join(&rel), format!("---\ntitle: \"t\"\ntype: fact\ntags: [\"a-{value}\"]\nsource: \"s-{value}\"\nsupersedes: [\"x-{value}\"]\n---\nbody about kumquats")).unwrap();
    let n = b.read(&rel).unwrap();
    assert!(!n.tags.concat().contains(&value), "tags");
    assert!(!n.source.contains(&value), "source");
    assert!(!n.supersedes.concat().contains(&value), "supersedes");
    let hits = b.search("kumquats", 3);
    assert!(!hits.is_empty() && hits.iter().all(|h| !h.rel.contains(&value)), "hit rel");
    v.remove("ws", "BRAIN_FIELD_TEST");
}

#[test]
fn brain_write_type_change_removes_only_the_same_writers_old_copy() {
    let (_ws, b) = ws_brain("typemove");
    let by = |title: &str, kind: Kind, src: &str, pinned: bool| Note { kind, source: src.into(), pinned, ..note(title, "body") };
    b.write(&by("Mine", Kind::Decision, "thread:a", false)).unwrap();
    b.write(&by("Mine", Kind::Fact, "thread:a", false)).unwrap();
    assert!(!b.root.join("decisions/mine.md").exists());
    assert_eq!(b.list().iter().filter(|(_, n)| n.title == "Mine").count(), 1);
    // Another writer's note, a pinned note of a thread, and a source-less note stay.
    b.write(&by("Theirs", Kind::Decision, "orchestrator", false)).unwrap();
    b.write(&by("Theirs", Kind::Fact, "thread:a", false)).unwrap();
    assert!(b.root.join("decisions/theirs.md").exists(), "another writer's note was removed");
    b.write(&by("Pin", Kind::Rule, "thread:a", true)).unwrap();
    b.write(&by("Pin", Kind::Fact, "thread:a", false)).unwrap();
    assert!(b.root.join("rules/pin.md").exists(), "a pinned note was removed by a thread");
    b.write(&by("Anon", Kind::Decision, "", false)).unwrap();
    b.write(&by("Anon", Kind::Fact, "", false)).unwrap();
    assert!(b.root.join("decisions/anon.md").exists(), "an unsourced note was removed");
}

#[test]
fn brain_obsidian_uri_some_refuses_a_linked_folder_below_the_root() {
    let (ws, b) = ws_brain("urisub");
    let outside = scratch("urisub-out");
    std::fs::remove_dir_all(ws.join(".orchestrator/brain/facts")).unwrap();
    junction(&ws.join(".orchestrator").join("brain").join("facts"), &outside);
    assert!(obsidian_uri(b.root(), Some("facts/a.md")).is_err(), "facts/ is a junction");
}

/// The Brain log writes through the scrubber (scrub plan K3): a vault secret in a log line is
/// tagged, never written.
#[test]
fn brain_log_redacts() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let value = format!("brn-{:016x}", rand::random::<u64>());
    crate::vault::tests::add_secret("BRAIN_LEAK", &value);
    let (_ws, b) = ws_brain("logleak");
    b.log(&format!("moved {value} to x"));
    let text = std::fs::read_to_string(b.root().join("log.md")).unwrap();
    assert_eq!(crate::vault::tests::leak(&text, &value), None, "{text}");
    assert!(text.starts_with("- ") && text.ends_with(" moved [secret:BRAIN_LEAK] to x\n"), "{text}");
}
