use super::*;
use crate::policy::pathrule::tests::{junction, Root};
use crate::policy::pathrule::Os;

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A root whose CLAUDE.md imports `line`, with a home folder and an outside file next to it.
fn refused(tag: &str, line: &str) -> String {
    let r = Root::new(tag);
    write(&r.0.join("outside.md"), "secret outside text");
    write(&r.0.join("home").join("x.md"), "home text");
    write(&r.ws().join("CLAUDE.md"), &format!("# rules\n{line}\n"));
    let e = scan(&r.scope(), Some(&r.0.join("home")), &Os).err().unwrap_or_else(|| panic!("{tag}: {line} was let through"));
    assert!(e.contains("CLAUDE.md:2"), "{tag}: the refusal names the file and line: {e}");
    e
}

/// I20: every import that leaves the root, or can't be checked, refuses the session.
#[test]
fn outside_import_refuses_shared_session() {
    refused("dotdot", "@../outside.md");
    refused("home", "@~/x.md");
    let r = Root::new("abs");
    write(&r.0.join("outside.md"), "x");
    write(&r.ws().join("CLAUDE.md"), &format!("see\n@{}\n", r.0.join("outside.md").display()));
    assert!(scan(&r.scope(), None, &Os).is_err(), "an absolute path outside");
    refused("unc", r"@\\host\share\x.md");
    refused("unc-fwd", "@//host/share/x.md");
    refused("device", r"@\\.\C:\x.md");
    refused("device2", r"@\\?\C:\x.md");
    refused("unresolvable", "@C:x.md");
    refused("stream", "@notes.md:secret");
    // A junction inside the root that points outside.
    let r = Root::new("junction");
    std::fs::create_dir_all(r.0.join("out")).unwrap();
    write(&r.0.join("out").join("x.md"), "outside");
    junction(&r.ws().join("link"), &r.0.join("out"));
    write(&r.ws().join("CLAUDE.md"), "x\n@link/x.md\n");
    assert!(scan(&r.scope(), None, &Os).unwrap_err().contains("CLAUDE.md:2"), "through a junction");
    // The root CLAUDE.md itself a junction'd folder file: `.claude` pointing outside.
    let r = Root::new("topjunction");
    write(&r.0.join("out").join("CLAUDE.md"), "outside rules");
    junction(&r.ws().join(".claude"), &r.0.join("out"));
    assert!(scan(&r.scope(), None, &Os).is_err(), ".claude/CLAUDE.md through a junction");
    // A symlink file pointing outside (only where this account may make one; the junction
    // cases above cover links either way).
    let r = Root::new("symlink");
    write(&r.0.join("outside.md"), "x");
    if std::os::windows::fs::symlink_file(r.0.join("outside.md"), r.ws().join("l.md")).is_ok() {
        write(&r.ws().join("CLAUDE.md"), "x\n@l.md\n");
        assert!(scan(&r.scope(), None, &Os).is_err(), "through a symlink");
    }
    // An in-root chain that ends outside (two hops), and one in a rules file.
    let r = Root::new("chain");
    write(&r.0.join("outside.md"), "x");
    write(&r.ws().join("CLAUDE.md"), "@docs/a.md\n");
    write(&r.ws().join("docs").join("a.md"), "@b.md\n");
    write(&r.ws().join("docs").join("b.md"), "ok\n@../../outside.md\n");
    let e = scan(&r.scope(), None, &Os).unwrap_err();
    assert!(e.contains("b.md:2"), "{e}");
    let r = Root::new("rules");
    write(&r.0.join("outside.md"), "x");
    write(&r.ws().join(".claude").join("rules").join("r.md"), "@../../../outside.md\n");
    // Not walked (review LOW d): a shared session loads no rules file, so nothing of it, or of
    // what it imports, reaches the context.
    let c = scan(&r.scope(), None, &Os).unwrap();
    assert!(c.context.is_empty() && c.files.is_empty(), "{c:?}");
    let r = Root::new("local");
    write(&r.0.join("outside.md"), "x");
    write(&r.ws().join("CLAUDE.local.md"), "@../outside.md\n");
    assert!(scan(&r.scope(), None, &Os).is_err(), "CLAUDE.local.md");
}

/// In-root imports load: their text is in the context, in order, and every file is in the
/// closure; code spans, fences, quoted paths and e-mail addresses aren't imports.
#[test]
fn in_root_import_allowed() {
    let r = Root::new("inroot");
    write(&r.ws().join("CLAUDE.md"), "rules-top\n@docs/notes.md and mail a@b.c\n`@../x.md`\n```\n@../y.md\n```\n\"@../z.md\"\n@missing.md\n");
    write(&r.ws().join("docs").join("notes.md"), "notes-text\n@deep/two.md\n");
    write(&r.ws().join("docs").join("deep").join("two.md"), "two-text\n@../notes.md\n");
    let c = scan(&r.scope(), None, &Os).unwrap();
    assert!(c.context.contains("rules-top") && c.context.contains("notes-text") && c.context.contains("two-text"), "{}", c.context);
    assert!(c.context.find("rules-top") < c.context.find("notes-text"));
    assert_eq!(c.files.len(), 4, "three read, plus missing.md (closure only): {:?}", c.files);
    assert!(!c.context.contains("--- missing.md"), "a missing file has no text to load");
    // No CLAUDE.md at all: nothing to load, nothing refused.
    let r = Root::new("none");
    let c = scan(&r.scope(), None, &Os).unwrap();
    assert!(c.context.is_empty() && c.files.is_empty());
}

/// The CLI stops after four hops, and so does the scan: a fifth-hop outside import isn't read.
#[test]
fn import_depth_matches_the_cli() {
    let r = Root::new("depth");
    write(&r.ws().join("CLAUDE.md"), "@h1.md\n");
    for i in 1..=4 {
        let next = if i < 4 { format!("@h{}.md\n", i + 1) } else { "@../../never-read.md\n".into() };
        write(&r.ws().join(format!("h{i}.md")), &next);
    }
    let c = scan(&r.scope(), None, &Os).unwrap();
    assert_eq!(c.files.len(), 5);
    write(&r.ws().join("h3.md"), "@../outside.md\n");
    assert!(scan(&r.scope(), None, &Os).is_err(), "within four hops it is read");
}

#[test]
fn tokens_skip_code_and_quotes() {
    let t = tokens("@a.md x @b\\ c.md\n`@no` y@no\n~~~\n@no\n~~~\n'@no' @z");
    assert_eq!(t, vec![(1, "a.md".to_string()), (1, "b c.md".to_string()), (6, "z".to_string())]);
}
