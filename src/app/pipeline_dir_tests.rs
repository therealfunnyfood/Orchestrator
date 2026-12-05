//! `checked_dir` and `shell_safe` (docs/pipeline-wave4-plan.md S0.4): every refusal and the
//! happy path. Nothing here shows on screen; the only child process (`mklink /J`) runs with
//! no window.

use super::*;
use crate::local_setup::tests::junction;
use serde_json::json;

fn tmp(tag: &str) -> crate::pipeline::tests::Tmp {
    crate::pipeline::tests::tmp(&format!("pdir-{tag}"))
}

/// Pipeline `p`: stage `s` writing to `out`, items `ep-1`, `con`, `lpt1`, optional root.
fn man(root: Option<&str>, out: Option<&str>) -> Manifest {
    serde_json::from_value(json!({
        "schema": crate::pipeline::SCHEMA, "id": "p", "title": "P", "root": root,
        "stages": [{"id": "s", "label": "S", "output_dir": out}],
        "items": [{"id": "ep-1", "title": "One"}, {"id": "con", "title": "Two"}, {"id": "lpt1", "title": "Three"}],
    })).unwrap()
}

fn none() -> Dirs {
    (vec![], vec![])
}

fn ws_str(ws: &Path) -> String {
    ws.to_string_lossy().to_string()
}

/// A folder made through the `\\?\` form, so names Win32 would map to a device can exist.
fn mkdir_raw(p: &Path) {
    let canon = p.parent().unwrap().canonicalize().unwrap();
    std::fs::create_dir_all(canon.join(p.file_name().unwrap())).unwrap();
}

fn check(ws: &Path, m: &Manifest, item: &str, dirs: &Dirs) -> Result<PathBuf, String> {
    checked_dir(&ws_str(ws), m, item, "s", dirs)
}

#[test]
fn plain_dir_is_returned_canonical_without_the_verbatim_prefix() {
    let ws = tmp("ok");
    std::fs::create_dir_all(ws.join("items/ep-1/out")).unwrap();
    let got = check(&ws, &man(None, Some("items/{item}/out")), "ep-1", &none()).unwrap();
    let s = got.to_string_lossy().to_string();
    assert!(!s.starts_with(r"\\?\"), "{s}");
    assert_eq!(s.to_lowercase(), format!("{}\\items\\ep-1\\out", ws.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\")).to_lowercase());
    // Under a root too, and the base itself ("." ).
    std::fs::create_dir_all(ws.join("studio/x")).unwrap();
    assert!(check(&ws, &man(Some("studio"), Some("x")), "ep-1", &none()).is_ok());
    assert!(check(&ws, &man(Some("studio"), Some(".")), "ep-1", &none()).is_ok());
    // The returned path passes the shell check.
    assert_eq!(shell_safe(&got).unwrap(), s);
}

#[test]
fn junction_inside_the_workspace_is_refused() {
    let ws = tmp("junc");
    std::fs::create_dir_all(ws.join("real/out")).unwrap();
    junction(&ws.join("jx"), &ws.join("real"));
    // Lands inside the base, so only the per-component reparse check catches it.
    let e = check(&ws, &man(None, Some("jx/out")), "ep-1", &none()).unwrap_err();
    assert!(e.contains("link or junction"), "{e}");
    // The junction itself as the folder.
    assert!(check(&ws, &man(None, Some("jx")), "ep-1", &none()).is_err());
}

#[test]
fn junction_leaving_the_workspace_is_refused() {
    let ws = tmp("junc-out");
    let other = tmp("junc-other");
    std::fs::create_dir_all(other.join("out")).unwrap();
    junction(&ws.join("jx"), &other);
    assert!(check(&ws, &man(None, Some("jx/out")), "ep-1", &none()).is_err());
}

#[test]
fn root_junction_leaving_the_workspace_is_refused() {
    // The part walk covers the root's parts (review-w4-s0 MED-1), so it refuses first.
    let ws = tmp("root-out");
    let other = tmp("root-other");
    std::fs::create_dir_all(other.join("out")).unwrap();
    junction(&ws.join("studio"), &other);
    let e = check(&ws, &man(Some("studio"), Some("out")), "ep-1", &none()).unwrap_err();
    assert!(e.contains("link or junction"), "{e}");
}

#[test]
fn contained_refuses_a_base_or_folder_outside_after_links_resolve() {
    // The canonical check behind the walk, on its own (a link made between the two).
    let ws = tmp("cont");
    let other = tmp("cont-other");
    std::fs::create_dir_all(ws.join("in/out")).unwrap();
    std::fs::create_dir_all(other.join("out")).unwrap();
    junction(&ws.join("studio"), &other);
    junction(&ws.join("in").join("jx"), &other);
    assert!(contained(&ws, &ws.join("in"), &ws.join("in").join("out")).is_some());
    assert!(contained(&ws, &ws, &ws).is_some());
    // The base leaves the workspace.
    assert!(contained(&ws, &ws.join("studio"), &ws.join("studio").join("out")).is_none());
    // The folder leaves the base.
    assert!(contained(&ws, &ws.join("in"), &ws.join("in").join("jx").join("out")).is_none());
    // A sibling whose name starts with the base's is not inside it.
    std::fs::create_dir_all(ws.join("inner")).unwrap();
    assert!(contained(&ws, &ws.join("in"), &ws.join("inner")).is_none());
}

#[test]
fn root_junction_inside_the_workspace_is_refused() {
    // review-w4-s0 MED-1: a `root` that is a junction to another folder of the workspace
    // (here its `.orchestrator/pipelines`) must be refused like any other part.
    let ws = tmp("root-in");
    std::fs::create_dir_all(ws.join(".orchestrator/pipelines")).unwrap();
    junction(&ws.join("studio"), &ws.join(".orchestrator").join("pipelines"));
    for out in [".", "./"] {
        let e = check(&ws, &man(Some("studio"), Some(out)), "ep-1", &none()).unwrap_err();
        assert!(e.contains("link or junction"), "{out}: {e}");
    }
    // A junction deeper in a multi-part root too.
    std::fs::create_dir_all(ws.join("real/out")).unwrap();
    std::fs::create_dir_all(ws.join("a")).unwrap();
    junction(&ws.join("a").join("b"), &ws.join("real"));
    let e = check(&ws, &man(Some("a/b"), Some("out")), "ep-1", &none()).unwrap_err();
    assert!(e.contains("link or junction"), "{e}");
}

#[test]
fn symlinked_dir_is_refused() {
    let ws = tmp("sym");
    std::fs::create_dir_all(ws.join("real")).unwrap();
    // Creating a symlink needs developer mode or admin; skip the case when it can't be made.
    if std::os::windows::fs::symlink_dir(ws.join("real"), ws.join("link")).is_ok() {
        let e = check(&ws, &man(None, Some("link")), "ep-1", &none()).unwrap_err();
        assert!(e.contains("link or junction"), "{e}");
    }
}

#[test]
fn dot_dot_and_streams_are_refused() {
    let ws = tmp("dots");
    std::fs::create_dir_all(ws.join("a")).unwrap();
    // `..` only after `{item}` is substituted, and an item id that isn't one.
    assert!(check(&ws, &man(None, Some("a/{item}")), "..", &none()).is_err());
    assert!(check(&ws, &man(None, Some("a/..{item}/../..")), "ep-1", &none()).is_err());
    assert!(check(&ws, &man(None, Some("{item}/../..")), "ep-1", &none()).is_err());
    // ADS and drive forms.
    assert!(check(&ws, &man(None, Some("a:x")), "ep-1", &none()).is_err());
    assert!(check(&ws, &man(None, Some("C:/Windows")), "ep-1", &none()).is_err());
    assert!(check(&ws, &man(None, Some(r"\\?\C:\Windows")), "ep-1", &none()).is_err());
    // An item the pipeline doesn't have, a stage without output_dir.
    assert!(check(&ws, &man(None, Some("a")), "ep-9", &none()).is_err());
    assert!(check(&ws, &man(None, None), "ep-1", &none()).is_err());
}

#[test]
fn device_names_are_refused() {
    let ws = tmp("dev");
    std::fs::create_dir_all(ws.join("items")).unwrap();
    // The folders exist (made via `\\?\`), so only the name check refuses them.
    mkdir_raw(&ws.join("items").join("con"));
    mkdir_raw(&ws.join("items").join("LPT1.txt"));
    mkdir_raw(&ws.join("items").join("lpt1.txt"));
    for (out, item) in [("items/{item}", "con"), ("items/LPT1.txt", "ep-1"), ("items/{item}.txt", "lpt1")] {
        let e = check(&ws, &man(None, Some(out)), item, &none()).unwrap_err();
        assert!(e.contains("plain relative path"), "{out} {item}: {e}");
    }
}

#[test]
fn app_data_dirs_are_refused() {
    let ws = tmp("appdata");
    std::fs::create_dir_all(ws.join("data/sub")).unwrap();
    std::fs::create_dir_all(ws.join("media")).unwrap();
    let dirs: Dirs = (vec![ws.join("data")], vec![ws.join("media")]);
    for out in ["data", "data/sub", "media"] {
        let e = check(&ws, &man(None, Some(out)), "ep-1", &dirs).unwrap_err();
        assert!(e.contains("app's own"), "{out}: {e}");
    }
    // A sibling folder is fine.
    std::fs::create_dir_all(ws.join("database")).unwrap();
    assert!(check(&ws, &man(None, Some("database")), "ep-1", &dirs).is_ok());
}

#[test]
fn a_file_or_a_missing_folder_is_refused() {
    let ws = tmp("file");
    std::fs::write(ws.join("f.txt"), b"x").unwrap();
    let e = check(&ws, &man(None, Some("f.txt")), "ep-1", &none()).unwrap_err();
    assert!(e.contains("isn't a folder"), "{e}");
    let e = check(&ws, &man(None, Some("nope/{item}")), "ep-1", &none()).unwrap_err();
    assert!(e.contains("doesn't exist"), "{e}");
}

#[test]
fn verbatim_forms_are_stripped_or_refused() {
    assert_eq!(plain_dir(Path::new(r"\\?\C:\x\y")).unwrap(), PathBuf::from(r"C:\x\y"));
    assert!(plain_dir(Path::new(r"\\?\UNC\h\s")).is_err());
    assert!(plain_dir(Path::new(r"\\?\unc\h\s")).is_err());
}

#[test]
fn shell_safe_refuses_explorer_separators_and_switches() {
    assert_eq!(shell_safe(Path::new(r"C:\work\out dir")).unwrap(), r"C:\work\out dir");
    for bad in [r"C:\a,b", r"C:\a;b", "C:\\a\"b", "C:\\a\u{7}b", r"C:\x\/select", "/select,C:\\x",
                r"\\?\UNC\h\s", r"\\?\C:\x", r"\\server\share\x", r"\\.\pipe\x", r"x\y", r"-x", r"C:x"] {
        assert!(shell_safe(Path::new(bad)).is_err(), "{bad:?} passed");
    }
}
