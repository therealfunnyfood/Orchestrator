//! The `ui_node` runner's own tests, run once here (the test files that include it don't carry them).

mod ui_node;
#[path = "ui_node/fixture_run.rs"]
mod fixture_run;
use fixture_run::run;
use ui_node::node;

/// The runner itself: files run in order in one sandbox, `ipcCall` answers from the fixture
/// (ok and error replies) and rejects an op the fixture lacks.
#[test]
fn ui_node_runs_files_against_the_fixture() {
    let fixture = r#"{"share_a": {"request": {}, "reply": {"ok": true, "result": {"n": 2}}},
                      "share_b": {"request": {}, "reply": {"ok": false, "error": "nope"}}}"#;
    let out = run(
        "var seen = [];",
        &["function twice(x) { return x * 2; }", "seen.push(twice(1));"],
        fixture,
        r#"(async () => {
            const a = await ipcCall("share_a");
            const b = await ipcCall("share_b").catch((e) => e.message);
            const c = await ipcCall("share_c").catch((e) => e.message);
            const d = document.createElement("div"); d.append(document.createElement("span"));
            console.log(JSON.stringify([seen, a.n, b, c, d.children.length, calls.map((x) => x.op)]));
        })()"#,
    );
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v, serde_json::json!([[2], 2, "nope", "no generated fixture for share_c", 1, ["share_a", "share_b", "share_c"]]));
}

/// A failing script fails the test, with node's stderr.
#[test]
#[should_panic(expected = "node failed")]
fn ui_node_reports_a_failing_script() {
    node("throw new Error('boom')");
}
