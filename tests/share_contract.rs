//! The shared-workspace contract (docs/plan-shared-workspaces-v2.md §4 S0): the share UI, the
//! op table and the generated fixture agree, both ways.
//!
//! - Every `ipcCall("share_…")` in any `ui/**/*.js` is a row in `src/share/ops.rs` `SHARE_OPS`,
//!   and every row is called by the share UI.
//! - `tests/fixtures/share_replies.json` has exactly the `SHARE_OPS` names. Its replies come
//!   from the real handlers (`share::ops` test `fixture_matches_real_handlers`; regenerate with
//!   `UPDATE_FIXTURES=1 cargo test fixture_matches_real_handlers`).
//! - UI tests load the share UI with `fixture_run::run` against that fixture only.
//!
//! The crate is a binary, so this reads the sources rather than importing them.

mod ui_node;
#[path = "ui_node/fixture_run.rs"]
mod fixture_run;

use std::collections::BTreeSet;
use std::path::Path;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The op names in a `SHARE_OPS` table's source (`ShareOp { name: "share_…", … }` rows).
fn table_ops(ops_rs: &str) -> Result<BTreeSet<String>, String> {
    let at = ops_rs.find("pub const SHARE_OPS").ok_or("no SHARE_OPS table")?;
    let table = &ops_rs[at..];
    let table = &table[..table.find("];").ok_or("SHARE_OPS isn't closed with ];")?];
    let mut ops = BTreeSet::new();
    for row in table.split("ShareOp {").skip(1) {
        let name = row.split_once("name:").and_then(|(_, r)| r.trim_start().strip_prefix('"')).and_then(|r| r.split_once('"')).map(|(n, _)| n);
        let name = name.ok_or_else(|| format!("a SHARE_OPS row without a literal name: {}", row.trim()))?;
        if !name.starts_with("share_") {
            return Err(format!("{name}: every share op is named share_… (handle_ipc routes on the prefix)"));
        }
        if !ops.insert(name.to_string()) {
            return Err(format!("{name} is listed twice in SHARE_OPS"));
        }
    }
    Ok(ops)
}

/// The share ops a UI file calls: `ipcCall("share_…"` or `ipcCall('share_…'`. An `ipcCall`
/// whose op isn't a string literal can't be checked, so it is an error in a share file; other
/// UI files may only have the definition `function ipcCall(op, …)` (app.js). A backtick
/// template counts as a literal.
fn ui_calls(file: &str, js: &str) -> Result<BTreeSet<String>, String> {
    let mut ops = BTreeSet::new();
    for (i, _) in js.match_indices("ipcCall(") {
        let rest = js[i + "ipcCall(".len()..].trim_start();
        let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else {
            // app.js's own definition is the one non-literal use that is fine outside share/.
            if file.starts_with("share/") || !js[..i].ends_with("function ") || !rest.starts_with("op") {
                return Err(format!("{file}: an ipcCall without a literal op name: {}", &rest[..rest.len().min(40)]));
            }
            continue;
        };
        let name = &rest[1..1 + rest[1..].find(q).ok_or_else(|| format!("{file}: unterminated op name"))?];
        if name.starts_with("share_") {
            ops.insert(name.to_string());
        }
    }
    Ok(ops)
}

/// `left` and `right` hold the same names; otherwise say which side lacks what.
fn both_ways(what: &str, left_name: &str, left: &BTreeSet<String>, right_name: &str, right: &BTreeSet<String>) -> Result<(), String> {
    let only_left: Vec<&String> = left.difference(right).collect();
    let only_right: Vec<&String> = right.difference(left).collect();
    if only_left.is_empty() && only_right.is_empty() {
        return Ok(());
    }
    Err(format!("{what}: in {left_name} but not {right_name}: {only_left:?}; in {right_name} but not {left_name}: {only_right:?}"))
}

/// Every `*.js` under `ui/`, at any depth: (path relative to ui/, source). Sorted.
fn all_ui() -> Vec<(String, String)> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for p in rd.map(|e| e.unwrap().path()) {
            if p.is_dir() {
                walk(&p, base, out);
            } else if p.extension().is_some_and(|x| x == "js") {
                let name = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                out.push((name, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let base = root().join("ui");
    let mut files = Vec::new();
    walk(&base, &base, &mut files);
    files.sort();
    files
}

/// The `ui/share/*.js` files (None before the first share UI lands).
fn share_ui() -> Vec<(String, String)> {
    all_ui().into_iter().filter(|(f, _)| f.starts_with("share/")).collect()
}

fn fixture_text() -> String {
    std::fs::read_to_string(root().join("tests").join("fixtures").join("share_replies.json")).expect("tests/fixtures/share_replies.json (generate it with UPDATE_FIXTURES=1)")
}

fn fixture_ops(fixture: &str) -> Result<BTreeSet<String>, String> {
    let v: serde_json::Value = serde_json::from_str(fixture).map_err(|e| format!("fixture isn't JSON: {e}"))?;
    let obj = v.as_object().ok_or("the fixture is an object of op → {request, reply}")?;
    for (op, e) in obj {
        if e.get("request").is_none() || e["reply"].get("ok").and_then(|o| o.as_bool()).is_none() {
            return Err(format!("{op}: a fixture entry is {{request, reply: {{ok, …}}}}"));
        }
    }
    Ok(obj.keys().cloned().collect())
}

/// The whole contract over the given sources.
fn contract(ops_rs: &str, ui: &[(String, String)], fixture: &str) -> Result<(), String> {
    let table = table_ops(ops_rs)?;
    let mut called = BTreeSet::new();
    for (file, js) in ui {
        called.extend(ui_calls(file, js)?);
    }
    both_ways("share ops", "ui/**/*.js ipcCall", &called, "SHARE_OPS", &table)?;
    both_ways("share fixture", "tests/fixtures/share_replies.json", &fixture_ops(fixture)?, "SHARE_OPS", &table)
}

#[test]
fn share_ui_ops_table_and_fixture_agree() {
    let ops_rs = std::fs::read_to_string(root().join("src").join("share").join("ops.rs")).unwrap();
    contract(&ops_rs, &all_ui(), &fixture_text()).unwrap();
}

/// Every share UI file loads under the node runner against the generated fixture.
#[test]
fn share_ui_loads_against_the_fixture() {
    let ui = share_ui();
    let sources: Vec<&str> = ui.iter().map(|(_, s)| s.as_str()).collect();
    let out = fixture_run::run("", &sources, &fixture_text(), "console.log(Object.keys(FIXTURE).length)");
    let n: usize = out.trim().parse().unwrap();
    assert_eq!(n, table_ops(&std::fs::read_to_string(root().join("src").join("share").join("ops.rs")).unwrap()).unwrap().len());
}

const DUMMY_OPS: &str = r#"
pub const SHARE_OPS: &[ShareOp] = &[
    ShareOp { name: "share_list", handler: list },
    ShareOp { name: "share_join", handler: join },
];
"#;

const DUMMY_FIXTURE: &str = r#"{
  "share_join": {"request": {}, "reply": {"ok": false, "error": "expired"}},
  "share_list": {"request": {}, "reply": {"ok": true, "result": []}}
}"#;

fn ui(js: &str) -> Vec<(String, String)> {
    vec![("a.js".to_string(), js.to_string())]
}

/// The harness on dummy sources: a UI call with no handler row, a row no UI calls, a fixture
/// that misses or adds an op, a hand-edited fixture shape and a non-literal call all fail.
#[test]
fn share_contract_self_test() {
    let good = r#"await ipcCall("share_list"); await ipcCall('share_join', { code }); ipcCall("settings_user", {});"#;
    contract(DUMMY_OPS, &ui(good), DUMMY_FIXTURE).unwrap();
    // A share call sitting only in a non-share file (app.js) is still seen.
    let app = vec![("app.js".to_string(), r#"ipcCall("share_list"); ipcCall("share_join"); ipcCall("share_sneaky")"#.to_string())];
    let e = contract(DUMMY_OPS, &app, DUMMY_FIXTURE).unwrap_err();
    assert!(e.contains("[\"share_sneaky\"]"), "{e}");
    // A backtick call, and a non-literal call, outside share/ are not skipped.
    let tick = vec![("app.js".to_string(), "function ipcCall(op) {} ipcCall(`share_sneaky`)".to_string())];
    assert!(contract(DUMMY_OPS, &tick, DUMMY_FIXTURE).unwrap_err().contains("[\"share_sneaky\"]"));
    assert!(ui_calls("app.js", "ipcCall(op)").is_err());
    // A UI call with no SHARE_OPS row (a missing handler).
    let e = contract(DUMMY_OPS, &ui(&format!("{good} ipcCall(\"share_leave\")")), DUMMY_FIXTURE).unwrap_err();
    assert!(e.contains("in ui/**/*.js ipcCall but not SHARE_OPS: [\"share_leave\"]"), "{e}");
    // A share call outside ui/share (app.js, any ui/*.js) is scanned too, and so is a real
    // app.js's own non-literal `ipcCall(op, …)` skipped.
    let both = vec![("app.js".to_string(), "function ipcCall(op) {} ipcCall(\"share_leave\")".to_string()), ("share/a.js".to_string(), good.to_string())];
    let e = contract(DUMMY_OPS, &both, DUMMY_FIXTURE).unwrap_err();
    assert!(e.contains("not SHARE_OPS: [\"share_leave\"]"), "{e}");
    assert!(ui_calls("share/a.js", "function ipcCall(op) {}").is_err());
    assert!(all_ui().iter().any(|(f, _)| f == "app.js"), "all_ui() must include ui/app.js");
    // A row no UI calls.
    let e = contract(DUMMY_OPS, &ui(r#"ipcCall("share_list")"#), DUMMY_FIXTURE).unwrap_err();
    assert!(e.contains("in SHARE_OPS but not ui/**/*.js ipcCall: [\"share_join\"]"), "{e}");
    // The fixture lacks an op / has one the table doesn't.
    let e = contract(DUMMY_OPS, &ui(good), r#"{"share_list": {"request": {}, "reply": {"ok": true, "result": []}}}"#).unwrap_err();
    assert!(e.contains("share fixture") && e.contains("share_join"), "{e}");
    let extra = DUMMY_FIXTURE.replace("{\n", "{\n  \"share_gone\": {\"request\": {}, \"reply\": {\"ok\": true}},\n");
    assert!(contract(DUMMY_OPS, &ui(good), &extra).unwrap_err().contains("share_gone"));
    // A hand-written entry without a reply, and a fixture that isn't JSON.
    assert!(contract(DUMMY_OPS, &ui(good), &DUMMY_FIXTURE.replace(r#""reply": {"ok": false, "error": "expired"}"#, r#""result": 1"#)).is_err());
    assert!(contract(DUMMY_OPS, &ui(good), "{").is_err());
    // An op name that isn't a literal can't be checked.
    let shared = vec![("share/a.js".to_string(), format!("{good} ipcCall(op)"))];
    assert!(contract(DUMMY_OPS, &shared, DUMMY_FIXTURE).unwrap_err().contains("without a literal op name"));
    // ...but app.js's own `function ipcCall(op, …)` is fine outside ui/share.
    contract(DUMMY_OPS, &ui(&format!("{good} function ipcCall(op) {{}}")), DUMMY_FIXTURE).unwrap();
    // Table rows: twice, a non-share_ name, a non-literal name.
    assert!(table_ops(&DUMMY_OPS.replace("share_join", "share_list")).unwrap_err().contains("twice"));
    assert!(table_ops(&DUMMY_OPS.replace("share_join", "join")).unwrap_err().contains("share_…"));
    assert!(table_ops(&DUMMY_OPS.replace("\"share_join\"", "JOIN")).unwrap_err().contains("without a literal name"));
    assert_eq!(table_ops("pub const SHARE_OPS: &[ShareOp] = &[];").unwrap(), BTreeSet::new());
}
