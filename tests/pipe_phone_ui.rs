//! Wave-5 Slice 3 (docs/pipeline-wave5-plan.md): the phone chip on pipeline cells and the window wording.
//! Static checks on the shipped JS, plus the chip hook run for real under `node` (a stub DOM).

use std::process::Command;

const PHONE_JS: &str = include_str!("../ui/pipe_phone.js");
const APP_JS: &str = include_str!("../ui/app.js");

#[test]
fn pipe_phone_has_no_html_sinks_and_no_ipc() {
    for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "ipcCall(", "sendIpc(", "fetch(", "chrome.webview"] {
        assert!(!PHONE_JS.contains(bad), "pipe_phone.js must not use {bad}");
    }
    assert!(PHONE_JS.contains("PIPE_HOOKS.cell.push") && PHONE_JS.contains(".textContent"), "reads the real module");
}

/// Runs the cell hook in node with a stub DOM; returns the chip texts it appended.
fn chips(source: &str) -> Vec<String> {
    let js = serde_json::to_string(PHONE_JS).unwrap();
    let src = serde_json::to_string(source).unwrap();
    let harness = format!(
        r#"
const PIPE_HOOKS = {{ cell: [] }};
const S = {{ state: {{ clients: {{ clients: [{{ fingerprint: "AAAAA-BBBBB", name: "Kitchen phone" }}] }} }} }};
const document = {{ createElement: () => ({{ className: "", textContent: "" }}) }};
new Function("PIPE_HOOKS", "S", "document", {js})(PIPE_HOOKS, S, document);
const td = {{ kids: [], append(x) {{ this.kids.push(x); }} }};
const extras = {{ eta: {{ decisions: {{ "i1/s1": {{ verdict: "approved", source: {src} }} }} }} }};
for (const f of PIPE_HOOKS.cell) f(td, {{ item: {{ id: "i1" }}, stage: {{ id: "s1" }}, extras }});
console.log(JSON.stringify(td.kids.map((k) => k.textContent)));
"#
    );
    let out = Command::new("node").arg("-e").arg(harness).output().expect("node must be installed to run the UI tests");
    assert!(out.status.success(), "node failed: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn chip_names_the_client_that_decided() {
    assert_eq!(chips("client:AAAAA-BBBBB"), vec!["from Kitchen phone"]);
    assert_eq!(chips("client:ZZZZZ-ZZZZZ"), vec!["from a paired phone"], "unknown client");
}

#[test]
fn no_chip_for_window_or_legacy_decisions() {
    assert!(chips("window").is_empty());
    assert!(chips("").is_empty());
    assert!(chips("phone:AAAAA-BBBBB").is_empty(), "the chip is for client: sources only");
}

#[test]
fn phone_decisions_help_mentions_pipeline_stages() {
    let at = APP_JS.find("setting(\"Phone\", \"Phone decisions\"").expect("Phone decisions setting");
    let help = &APP_JS[at..at + 700];
    assert!(help.contains("pipeline stages"), "help string must mention pipeline stages");
    assert!(APP_JS.contains("Include pipeline stages"));
    assert!(APP_JS.contains("Phone decisions (include pipeline stages)"));
}

/// Both Phone decisions switches (development and business workspaces) go through the one helper that
/// offers "Include pipeline stages", and it explains itself in visible text, not only a tooltip.
#[test]
fn both_phone_decision_switches_use_the_include_pipeline_helper() {
    let app = APP_JS.replace("\r\n", "\n");
    assert_eq!(app.matches("phoneDecideBox(lab)").count(), 3, "the definition plus the dev and business switches");
    assert_eq!(app.matches("Include pipeline stages\"").count(), 1, "the button exists once, in the helper");
    let start = app.find("function phoneDecideBox").expect("helper");
    let helper = &app[start..start + app[start..].find("\n}\n").unwrap()];
    assert!(helper.contains("Include pipeline stages") && helper.contains("set_phone_decide"));
    assert!(helper.contains("h(\"span\", \"sub\", \"Phone decisions was turned on before") && !helper.contains(".title"), "visible text, not a tooltip");
    // the business switch is the one beside the "Paired phones" help, which also mentions pipeline stages
    // The business switch sits between its own label text and its "Paired phones" setting.
    let label = app.find("Allow approve / reject from paired phones in this workspace").expect("business switch label");
    let biz = label + app[label..].find("setting(\"Phone\", \"Paired phones\"").expect("business setting");
    assert!(app[label..biz].contains("phoneDecideBox(lab)"), "business switch uses the helper");
    assert!(app[biz..biz + 400].contains("pipeline stages"));
}
