//! `ui_node::run`: the fixture-backed sandbox. Its own file so a test target that only needs
//! `ui_node::node` doesn't compile it. Use: `#[path = "ui_node/fixture_run.rs"] mod fixture_run;`
//! next to `mod ui_node;`.

use crate::ui_node::node;

/// Load `js_files` (sources, in order) into a sandbox with a stub DOM (`document`), the
/// generated `fixture` (JSON text: op → `{request, reply}`) behind `ipcCall(op, body)`, and the
/// names `setup` defines; then run `driver` there and return what it printed. `ipcCall` on an
/// op the fixture doesn't have rejects, so a UI test can't call an op nobody generated.
pub fn run(setup: &str, js_files: &[&str], fixture: &str, driver: &str) -> String {
    serde_json::from_str::<serde_json::Value>(fixture).expect("the fixture is JSON");
    let files = serde_json::to_string(js_files).unwrap();
    let script = format!(
        r#"
"use strict";
const vm = require("vm");
const FIXTURE = {fixture};
function el(tag) {{
  return {{
    tagName: String(tag).toUpperCase(), className: "", textContent: "", children: [], listeners: {{}}, attrs: {{}},
    append(...xs) {{ this.children.push(...xs); }},
    appendChild(x) {{ this.children.push(x); return x; }},
    setAttribute(k, v) {{ this.attrs[k] = String(v); }},
    addEventListener(k, f) {{ (this.listeners[k] ||= []).push(f); }},
  }};
}}
const document = {{ createElement: el, body: el("body") }};
const calls = [];
async function ipcCall(op, body = {{}}) {{
  calls.push({{ op, body }});
  const r = FIXTURE[op];
  if (!r) throw new Error(`no generated fixture for ${{op}}`);
  if (r.reply.ok) return r.reply.result;
  throw new Error(r.reply.error);
}}
const ctx = vm.createContext({{ console, document, ipcCall, calls, FIXTURE, Promise, JSON }});
vm.runInContext({setup}, ctx);
for (const src of {files}) vm.runInContext(src, ctx);
Promise.resolve(vm.runInContext({driver}, ctx)).catch((e) => {{ console.error(e); process.exit(1); }});
"#,
        setup = serde_json::to_string(setup).unwrap(),
        driver = serde_json::to_string(driver).unwrap(),
    );
    node(&script)
}
