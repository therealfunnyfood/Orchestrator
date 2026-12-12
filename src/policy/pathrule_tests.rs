use super::*;
use serde_json::json;

/// A resolver that fails the test if anything reaches it: the text checks must refuse first.
pub(crate) struct Panics;
impl Resolve for Panics {
    fn final_path(&self, p: &Path) -> Result<PathBuf, String> {
        panic!("resolved {} before the text checks refused it", p.display())
    }
}

/// A scratch shared root (removed on drop) with `ws` inside it.
pub(crate) struct Root(pub PathBuf);
impl Root {
    pub fn new(tag: &str) -> Root {
        let d = std::env::temp_dir().join(format!("orch-s2box-{tag}-{}", rand::random::<u32>()));
        std::fs::create_dir_all(d.join("ws").join("src")).unwrap();
        Root(d)
    }
    pub fn ws(&self) -> PathBuf {
        self.0.join("ws")
    }
    pub fn scope(&self) -> Scope {
        Scope { root: self.ws(), read_deny: vec![] }
    }
    pub fn at(&self, rel: &str) -> String {
        self.ws().join(rel).to_string_lossy().into_owned()
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn no_window() -> u32 {
    0x0800_0000
}

#[test]
fn network_device_and_other_drive_paths_are_refused_before_resolving() {
    let scope = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    for p in [
        "\\\\host\\share\\x", "//host/share", "//host/share/x", "\\\\?\\UNC\\host\\x", "\\\\.\\pipe\\x", "\\\\?\\C:\\shared\\ws\\a",
        "\\??\\C:\\shared\\ws\\a", "D:\\shared\\ws\\a", "d:/x", "C:x", "C:shared\\ws\\a", "\\shared\\ws\\a", "/shared/ws/a",
        "..\\outside", "a\\..\\..\\outside", "C:\\shared\\ws-evil\\a.txt", "C:\\shared\\wsx", "C:\\shared", " a.txt", "",
    ] {
        for access in [Access::Read, Access::Write] {
            assert!(shared_path_with(&scope, p, access, &Panics).is_err(), "{p:?} {access:?}");
        }
    }
}

#[test]
fn windows_aliases_are_refused_before_resolving() {
    let scope = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    // Reads: dot names are readable, so only the alias checks stand between these and the
    // (panicking) resolver.
    for p in [
        "GIT~1\\config", "GIT~1\\hooks\\pre-commit", "HEAD.", "x\\HEAD \\y", "src.\\a", ".git::$DATA", ".git:x", "a.txt:secret", "CON",
        "con.txt", "NUL.txt", "sub\\AUX", "COM1.log", "LPT9", "CONIN$", "COM\u{b9}", "PROGRA~2\\x",
    ] {
        let e = shared_path_with(&scope, p, Access::Read, &Panics).unwrap_err();
        assert!(e.contains("short name") || e.contains("dot or space") || e.contains("data stream") || e.contains("device"), "{p}: {e}");
        assert!(shared_path_with(&scope, &format!("C:\\shared\\ws\\{p}"), Access::Write, &Panics).is_err(), "{p}");
    }
}

#[test]
fn writes_the_hook_must_refuse_are_refused_on_the_real_disk() {
    let r = Root::new("wdeny");
    std::fs::create_dir_all(r.ws().join("a").join("b")).unwrap();
    std::fs::write(r.ws().join("a").join("b").join(".git"), "gitdir: ../../x").unwrap();
    std::fs::create_dir_all(r.ws().join(".GiT").join("hooks")).unwrap();
    std::fs::create_dir_all(r.ws().join("x")).unwrap();
    let s = r.scope();
    for rel in [
        "a/b/.git", "a/.gitattributes", ".gitmodules", ".vscode/tasks.json", ".envrc", ".claude/settings.json", ".mcp.json", "x/HEAD",
        "x/head", "HEAD", "HEAD.", "GIT~1/config", "GIT~1/hooks/pre-commit", ".git::$DATA", ".git:x", ".GiT/hooks/x", "NUL.txt",
        "deep/er/.bashrc", "proj.code-workspace", "p.sublime-project", ".idea/workspace.xml",
    ] {
        assert!(shared_path(&s, &r.at(rel), Access::Write).is_err(), "write {rel} must be refused");
    }
    for rel in ["src/main.rs", "new/dir/file.txt", ".gitignore", "a/.gitkeep", ".editorconfig", "HEADER.md"] {
        assert!(shared_path(&s, &r.at(rel), Access::Write).is_ok(), "write {rel} should pass");
    }
    // Reads of dot names are fine; the deny patterns are not, in any letter case.
    assert!(shared_path(&s, &r.at("a/b/.git"), Access::Read).is_ok());
    assert!(shared_path(&s, &r.at(".ENV"), Access::Read).is_err());
}

#[test]
fn every_deny_pattern_refuses_reads_in_any_case_at_any_depth() {
    let r = Root::new("rdeny");
    let s = r.scope();
    let samples = [
        ".env", ".ENV", "a/.env.local", "k.pem", "x/y/server.KEY", "c.p12", "c.PFX", "id_rsa", "id_ed25519.pub", "db.kdbx", ".npmrc", ".netrc",
        ".git-credentials", "Credentials.json", "secrets.yaml", "app.keystore", "service-account-prod.json", "secrets.d/x",
    ];
    for rel in samples {
        assert!(shared_path(&s, &r.at(rel), Access::Read).is_err(), "read {rel} must be refused");
        assert!(shared_path(&s, &r.at(rel), Access::Write).is_err(), "write {rel} must be refused");
    }
    // Each listed pattern has a sample above (a removed pattern fails this test).
    for p in DENY_PATTERNS {
        assert!(samples.iter().any(|x| x.split('/').any(|n| glob_match(p, n))), "no sample for {p}");
    }
    for ok in ["env.md", "src/key.rs", "secretsfile", "my.envy", "pem.txt"] {
        assert!(shared_path(&s, &r.at(ok), Access::Read).is_ok(), "{ok}");
    }
}

#[test]
fn a_junction_out_of_the_root_is_refused_and_dotdot_is_folded() {
    use std::os::windows::process::CommandExt;
    let r = Root::new("junction");
    let outside = r.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let link = r.ws().join("link");
    let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&outside).creation_flags(no_window())
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
    assert!(ok.success(), "mklink /J failed");
    let s = r.scope();
    for access in [Access::Read, Access::Write] {
        assert!(shared_path(&s, &r.at("link/x.txt"), access).is_err(), "{access:?} through a junction");
        assert!(shared_path(&s, &r.at("link"), access).is_err(), "{access:?} the junction itself");
    }
    assert!(shared_path(&s, &r.at("src/../../outside/x.txt"), Access::Read).is_err());
    let inside = shared_path(&s, &r.at("src/../src/a.rs"), Access::Write).unwrap();
    assert!(inside.ends_with("ws\\src\\a.rs"), "{}", inside.display());
    assert!(shared_path(&s, "src/a.rs", Access::Write).is_ok(), "relative to the root");
}

#[test]
fn read_deny_folders_under_the_root_are_refused() {
    let r = Root::new("rfolders");
    std::fs::create_dir_all(r.ws().join("other")).unwrap();
    let s = Scope { root: r.ws(), read_deny: vec![r.ws().join("other"), r.ws().join("appdata")] };
    assert!(shared_path(&s, &r.at("other/notes.md"), Access::Read).is_err());
    assert!(shared_path(&s, &r.at("OTHER/notes.md"), Access::Read).is_err());
    assert!(shared_path(&s, &r.at("appdata/vault.json"), Access::Read).is_err());
    assert!(shared_path(&s, &r.at("others/notes.md"), Access::Read).is_ok());
    let home = home_deny(Some(Path::new("C:\\home")), None);
    for d in [".ssh", ".aws", ".azure", ".config\\gh", ".docker", ".kube", ".npmrc", ".netrc", ".git-credentials", ".claude", ".claude.json"] {
        assert!(home.contains(&PathBuf::from("C:\\home").join(d)), "{d}");
    }
}

#[test]
fn search_patterns_stay_inside_and_off_secret_names() {
    let r = Root::new("glob");
    let s = r.scope();
    let base = r.ws();
    for ok in ["**/*.rs", "src/*.rs", "*", &format!("{}/src/**/*.md", r.ws().to_string_lossy().replace('\\', "/"))] {
        assert!(shared_pattern_with(&s, &base, ok, &Os).is_ok(), "{ok}");
    }
    for bad in ["**/.env*", "**/*.key", "../**", "src/../../x/*", "C:/Windows/**", "//host/x/*", "GIT~1/*", "**/{a,b}", "**/.ENV"] {
        assert!(shared_pattern_with(&s, &base, bad, &Os).is_err(), "{bad}");
    }
}

#[test]
fn every_path_like_argument_must_be_registered() {
    let spawn = json!({"type": "object", "properties": {"name": {"type": "string"}, "cwd": {"type": "string"}}});
    assert!(unregistered_path_args("spawn_thread", &spawn).is_empty());
    let split = json!({"properties": {"subtasks": {"type": "array", "items": {"type": "object", "properties": {"files": {"type": "array", "items": {"type": "string"}}}}}}});
    assert!(unregistered_path_args("task_split", &split).is_empty());
    let q = json!({"properties": {"attachments": {"type": "array", "items": {"type": "string"}}, "title": {"type": "string"}}});
    assert!(unregistered_path_args("queue_item", &q).is_empty());
    // A new path argument nobody registered fails.
    let added = json!({"properties": {"cwd": {"type": "string"}, "output_dir": {"type": "string"}, "folder": {"type": "string"}}});
    assert_eq!(unregistered_path_args("spawn_thread", &added), vec!["folder".to_string(), "output_dir".to_string()]);
    assert_eq!(unregistered_path_args("tell_user", &json!({"properties": {"file": {"type": "string"}}})), vec!["file".to_string()]);
    // A path-like name holding a number (a task id) isn't a path; the same name as a string is.
    assert!(unregistered_path_args("spawn_thread", &json!({"properties": {"task_file": {"type": "integer"}}})).is_empty());
    assert_eq!(unregistered_path_args("spawn_thread", &json!({"properties": {"task_file": {"type": "string"}}})), vec!["task_file".to_string()]);
}

/// A junction `link` -> `target`, made without a window.
pub(crate) fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).creation_flags(no_window())
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
    assert!(ok.success(), "mklink /J failed");
}

/// MED-1 (review-share-s2box): a sibling whose name only matches the root under a 1-to-n
/// Unicode case map (`Straße` / `STRASSE`) is another folder on NTFS, never the root.
#[test]
fn a_unicode_case_sibling_of_the_root_is_not_the_root() {
    let r = Root::new("unicode");
    let (root, sib) = (r.0.join("Stra\u{df}e"), r.0.join("STRASSE"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&sib).unwrap();
    std::fs::write(sib.join("x.txt"), "x").unwrap();
    let s = Scope { root: root.clone(), read_deny: vec![] };
    for access in [Access::Read, Access::Write] {
        let p = sib.join("x.txt").to_string_lossy().into_owned();
        assert!(shared_path(&s, &p, access).is_err(), "{access:?}: the sibling passed as the root");
    }
    // ASCII case still folds (NTFS folds it), and the real root's own files pass.
    let upper = root.to_string_lossy().to_uppercase().replace("STRASSE", "STRA\u{df}E");
    assert!(shared_path(&s, &format!(r"{upper}\a.txt"), Access::Write).is_ok());
}

/// Review LOW-5 / O1: a read-deny folder reached through a junction inside the root is caught
/// by the resolved compare (the text never names it).
#[test]
fn a_read_deny_folder_reached_through_a_junction_is_refused() {
    let r = Root::new("rdjunction");
    let other = r.ws().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("notes.md"), "x").unwrap();
    junction(&r.ws().join("alias"), &other);
    let s = Scope { root: r.ws(), read_deny: vec![other.clone()] };
    assert!(shared_path(&s, &r.at("alias/notes.md"), Access::Read).is_err());
    assert!(shared_path(&s, &r.at("src/a.rs"), Access::Read).is_ok());
}

/// Review LOW-1: a read-deny entry the rule can't read as a drive path refuses (fail closed),
/// never skipped.
#[test]
fn an_unreadable_read_deny_entry_refuses() {
    let r = Root::new("rdodd");
    let s = Scope { root: r.ws(), read_deny: vec![PathBuf::from(r"\\host\share\cfg")] };
    assert!(shared_path(&s, &r.at("src/a.rs"), Access::Read).is_err());
}

/// Review LOW-2: another workspace that contains the shared root isn't read-denied (it would
/// refuse everything); one inside the root, or beside it, still is.
#[test]
fn other_roots_drop_ancestors_of_the_shared_root() {
    let root = Path::new(r"C:\proj\Sub");
    let others = vec![PathBuf::from(r"C:\PROJ"), PathBuf::from(r"C:\proj\sub"), PathBuf::from(r"C:\proj\sub\inner"), PathBuf::from(r"C:\proj\sibling"), PathBuf::from(r"D:\x")];
    assert_eq!(other_roots(root, others), vec![PathBuf::from(r"C:\proj\sub\inner"), PathBuf::from(r"C:\proj\sibling"), PathBuf::from(r"D:\x")]);
}

/// MED-1: each compare on its own. The typed compare folds ASCII only and never a 1-to-n
/// case map; the resolved compare is exact (both sides come from the OS as stored).
#[test]
fn the_name_compares_never_fold_beyond_one_char() {
    assert!(same_typed("Stra\u{df}e", "STRA\u{df}E") && same_typed("Work", "wORK"));
    assert!(!same_typed("Stra\u{df}e", "STRASSE") && !same_typed("\u{fb01}le", "FILE") && !same_typed("\u{e4}", "\u{c4}"));
    assert!(same_resolved("Work", "Work") && !same_resolved("Work", "WORK") && !same_resolved("Stra\u{df}e", "STRASSE"));
    // Deny folders compare as widely as possible (only refuses more).
    assert!(same_deny("Stra\u{df}e", "STRASSE") && same_deny(".SSH", ".ssh"));
}

/// Re-review LOW-A: the exact resolved-root compare. A junction inside `Straße` to the sibling
/// `STRASSE` resolves to the sibling, which a case-folding compare would take for the root.
#[test]
fn a_junction_from_the_root_to_its_unicode_case_sibling_is_refused() {
    let r = Root::new("unijunction");
    let (root, sib) = (r.0.join("Stra\u{df}e"), r.0.join("STRASSE"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&sib).unwrap();
    std::fs::write(sib.join("x.txt"), "x").unwrap();
    junction(&root.join("j"), &sib);
    let s = Scope { root: root.clone(), read_deny: vec![] };
    let p = root.join("j").join("x.txt").to_string_lossy().into_owned();
    assert!(shared_path(&s, &p, Access::Read).is_err(), "the junction reached the sibling");
}

/// Re-review LOW-C: another workspace off a drive (a network path) still refuses every path
/// (fail closed), with a message that says why and what to do.
#[test]
fn a_network_workspace_elsewhere_refuses_with_a_clear_reason() {
    let r = Root::new("uncother");
    let s = Scope { root: r.ws(), read_deny: other_roots(&r.ws(), vec![PathBuf::from(r"\\server\share\ws2")]) };
    let e = shared_path(&s, &r.at("src/a.rs"), Access::Read).unwrap_err();
    assert!(e.contains("not on a drive") && e.contains("end the share"), "{e}");
}

/// Step (a0)'s network/device check refuses on its own, with its own reason (the later
/// root-relative check would refuse these too, for another reason; `?` forms are refused
/// earlier as wildcard characters).
#[test]
fn unc_and_device_prefixes_are_refused_as_network_paths() {
    let scope = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    for p in ["\\\\host\\share\\x", "//host/share", "//host/share/x", "\\\\.\\pipe\\x", "\\\\.\\C:\\shared\\ws\\a"] {
        let e = shared_path_with(&scope, p, Access::Read, &Panics).unwrap_err();
        assert!(e.contains("network, device or verbatim"), "{p}: {e}");
    }
}

/// The import resolver (I20) B1's import scan reuses: in-root imports resolve, every form that
/// leaves the root (relative climb, `~`, absolute, a junction, an alias, a secret name) or
/// can't be read is refused.
#[test]
fn import_resolver_stays_in_root() {
    let r = Root::new("imports");
    std::fs::create_dir_all(r.ws().join("docs")).unwrap();
    std::fs::write(r.ws().join("docs").join("notes.md"), "x").unwrap();
    let outside = r.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    junction(&r.ws().join("j"), &outside);
    let s = r.scope();
    let from = r.ws();
    let ok = resolve_import(&s, &from, "docs/notes.md", None, &Os).unwrap();
    assert!(ok.ends_with("ws\\docs\\notes.md"), "{}", ok.display());
    assert!(resolve_import(&s, &r.ws().join("docs"), "./notes.md", None, &Os).is_ok());
    assert!(resolve_import(&s, &r.ws().join("docs"), "../src", None, &Os).is_ok());
    assert!(resolve_import(&s, &from, &r.at("docs/notes.md"), None, &Os).is_ok(), "absolute, inside");
    // `~` against a home that holds the root resolves inside; anything else under it doesn't.
    assert!(resolve_import(&s, &from, "~/ws/docs/notes.md", Some(&r.0), &Os).is_ok());
    for (tok, home) in [("~/outside/x.md", Some(r.0.as_path())), ("~/x.md", None), ("~", Some(r.0.as_path()))] {
        assert!(resolve_import(&s, &from, tok, home, &Os).is_err(), "{tok}");
    }
    for tok in [
        "../x.md", "docs/../../x.md", "j/x.md", "C:/Windows/win.ini", "\\\\host\\share\\x.md", "/x.md", "GIT~1/x.md", "x.md:s", "NUL.md",
        ".env", "a/.ENV.local", "", "docs/x?.md",
    ] {
        assert!(resolve_import(&s, &from, tok, Some(&r.0), &Os).is_err(), "{tok:?}");
    }
    // A `from` folder outside the root resolves outside: refused.
    assert!(resolve_import(&s, &outside, "x.md", None, &Os).is_err());
    // The text gate runs before the OS is asked.
    for tok in ["../x.md", "//host/x", "CON", "~/x.md"] {
        assert!(resolve_import(&s, &from, tok, None, &Panics).is_err(), "{tok}");
    }
}

/// Review HIGH-1: a junction whose target is gone must not pass as an in-root path. The
/// resolver walks up on NotFound; a link it walks past (the leaf or a folder above it) refuses.
#[test]
fn a_dangling_junction_is_refused() {
    let r = Root::new("dangjunc");
    let gone = r.0.join("outside").join("gone");
    std::fs::create_dir_all(&gone).unwrap();
    junction(&r.ws().join("j"), &gone);
    std::fs::remove_dir(&gone).unwrap();
    let s = r.scope();
    for access in [Access::Read, Access::Write] {
        for rel in ["j", "j/evil.txt", "j/deeper/evil.txt"] {
            assert!(shared_path(&s, &r.at(rel), access).is_err(), "{access:?} {rel} through a dangling junction");
        }
    }
    // A plain missing file in the root still passes (a new file).
    assert!(shared_path(&s, &r.at("src/new.rs"), Access::Write).is_ok());
    // So does a file in new folders nested below the root (every missing part walked past).
    assert!(shared_path(&s, &r.at("src/newdir/deeper/x.rs"), Access::Write).is_ok());
}

/// Review HIGH-1: a file symlink whose target is missing (outside the root) must not pass. Needs
/// the symlink privilege (or Developer Mode); without it the link can't exist, so the test
/// prints a SKIPPED line and returns. The same resolver path (a dangling link walked past on
/// NotFound) is covered without any privilege by `a_dangling_junction_is_refused`.
#[test]
fn a_dangling_file_symlink_is_refused() {
    let r = Root::new("danglink");
    std::fs::create_dir_all(r.0.join("outside")).unwrap();
    let link = r.ws().join("sl.txt");
    if let Err(e) = std::os::windows::fs::symlink_file(r.0.join("outside").join("evil.txt"), &link) {
        assert_eq!(e.raw_os_error(), Some(1314), "symlink failed for another reason than privilege: {e}");
        eprintln!("SKIPPED a_dangling_file_symlink_is_refused: no symlink privilege ({e})");
        return;
    }
    let s = r.scope();
    for access in [Access::Read, Access::Write] {
        assert!(shared_path(&s, &r.at("sl.txt"), access).is_err(), "{access:?} a dangling symlink");
    }
}

/// Review MED-2: the deny names are checked again on the resolved path. A junction with a plain
/// name inside the root that leads to `.git` is refused for writing (reading is fine).
#[test]
fn a_junction_to_dot_git_is_write_refused() {
    let r = Root::new("resgit");
    std::fs::create_dir_all(r.ws().join(".git")).unwrap();
    junction(&r.ws().join("g"), &r.ws().join(".git"));
    let s = r.scope();
    assert!(shared_path(&s, &r.at("g/config"), Access::Write).is_err(), "write into .git through a junction");
    assert!(shared_path(&s, &r.at("g/config"), Access::Read).is_ok());
}

/// Review MED-2: a junction with a plain name inside the root that leads to `secrets.d` is
/// refused for reading.
#[test]
fn a_junction_to_a_secret_folder_is_read_refused() {
    let r = Root::new("ressec");
    std::fs::create_dir_all(r.ws().join("secrets.d")).unwrap();
    std::fs::write(r.ws().join("secrets.d").join("x"), "x").unwrap();
    junction(&r.ws().join("s"), &r.ws().join("secrets.d"));
    let s = r.scope();
    assert!(shared_path(&s, &r.at("s/x"), Access::Read).is_err(), "read secrets.d through a junction");
}

/// Review LOW: COM0 and LPT0 are device names too, as are the superscript forms.
#[test]
fn com0_lpt0_and_superscript_devices_are_refused() {
    let scope = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    for p in ["COM0", "lpt0.txt", "sub\\Com0.log", "LPT0", "COM\u{b2}", "lpt\u{b3}.txt", "LPT\u{b9}"] {
        let e = shared_path_with(&scope, p, Access::Read, &Panics).unwrap_err();
        assert!(e.contains("device"), "{p}: {e}");
    }
}
