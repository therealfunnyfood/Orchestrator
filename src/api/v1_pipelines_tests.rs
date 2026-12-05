//! Live-server tests of the 0.8.0 pipeline board reads (docs/pipeline-wave5-plan.md,
//! Slice 1): scope and grant, redaction and taint, file names only, codes instead of
//! problem sentences, the allowlist, file slots only through the preview's checks, and the
//! `pipeline_changed` event. Real TCP; nothing runs a turn or shows on screen.

use super::v1_tests::{serve_split, C, T};
use crate::pipeline_decide::{self as pd, Decision, ViewCell, ViewCheck, ViewChoice, ViewFile};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const SECRET: &str = "s1pipesecretvalue42";
const SECRET_NAME: &str = "S1_PIPE_SECRET";

fn j(b: &str) -> Value {
    serde_json::from_str(b).unwrap_or_else(|_| panic!("not JSON: {b}"))
}

/// A served app laid out as installed (workspaces outside the app's dirs), no CLI to run,
/// and a client with `read` on workspace A.
async fn setup(name: &str) -> (T, C) {
    let t = serve_split(name).await;
    let root = Path::new(&t.a.0).parent().unwrap().to_path_buf();
    t.app.settings.write().unwrap().cli_path = root.join("no-such-claude.exe").to_string_lossy().to_string();
    let c = t.pair(51, &[(&t.a.1, &["read"])], false);
    (t, c)
}

fn png(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    image::RgbImage::from_fn(4, 4, |x, y| image::Rgb([x as u8 * 40, y as u8 * 40, 7])).save(p).unwrap();
}

/// Pipeline `p1` of workspace `ws` under `root` "proj-root-dir": stage `draft` (user gate,
/// an `output_dir`), `qa` (check, failed, with evidence) and `pick` (user, two choices).
/// Item `i1` is clean (one output a nested path, one named with the vault secret); item
/// `i2` lists a junction, a missing file and a second hard link; item `i3` a type the
/// preview doesn't serve and a file in an `.orchestrator` folder. Unknown fields everywhere.
fn seed(ws: &str) -> PathBuf {
    let base = Path::new(ws).join("proj-root-dir");
    png(&base.join("sub/dir/x.png"));
    png(&base.join(format!("shot-{SECRET}.png")));
    png(&base.join("alts/a.png"));
    png(&base.join("alts/b.png"));
    png(&base.join("hl.png"));
    std::fs::hard_link(base.join("hl.png"), base.join("hl2.png")).unwrap();
    std::fs::create_dir_all(base.join("qa")).unwrap();
    std::fs::write(base.join("qa/report.txt"), "qa report").unwrap();
    std::fs::write(base.join("tool.bin"), "not a preview type").unwrap();
    std::fs::create_dir_all(base.join(".orchestrator")).unwrap();
    std::fs::write(base.join(".orchestrator/kept.txt"), "the app's own folder").unwrap();
    let elsewhere = Path::new(ws).parent().unwrap().join("elsewhere-dir");
    png(&elsewhere.join("f.png"));
    crate::local_setup::tests::junction(&base.join("jn"), &elsewhere);
    let unknown = json!("UNKNOWN-FIELD-VALUE");
    let m = json!({"schema": "content-pipeline/1", "id": "p1", "title": format!("Board {SECRET}"), "root": "proj-root-dir", "x_unknown": unknown,
        "roles": [{"id": "writer", "label": "Writer", "x_unknown": unknown}],
        "stages": [
            {"id": "draft", "label": "Draft stage", "role": "writer", "gate": "user", "output_dir": "render-out-dir", "x_unknown": unknown},
            {"id": "qa", "label": "QA", "role": "writer", "gate": "check", "needs": ["draft"]},
            {"id": "pick", "label": "Pick", "role": "writer", "gate": "user"}],
        "items": [
            {"id": "i1", "title": format!("Item {SECRET}"), "x_unknown": unknown, "stages": {
                "draft": {"status": "review", "agent": "Agent words", "note": "AGENT-NOTE-TEXT", "outputs": ["sub/dir/x.png", format!("shot-{SECRET}.png")], "x_unknown": unknown},
                "qa": {"status": "review", "check": {"result": "fail", "evidence": "qa/report.txt", "x_unknown": unknown}},
                "pick": {"status": "review", "choices": [{"id": "alt-a", "label": "Alt A", "path": "alts/a.png", "x_unknown": unknown}, {"id": "alt-b", "label": "Alt B", "path": "alts/b.png"}]}}},
            {"id": "i2", "title": "Item two", "stages": {
                "draft": {"status": "review", "outputs": ["jn/f.png", "gone.png", "hl.png"]}}},
            {"id": "i3", "title": "Item three", "stages": {
                "draft": {"status": "review", "outputs": ["tool.bin", ".orchestrator/kept.txt"]}}}]});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p1.json"), m.to_string()).unwrap();
    elsewhere
}

fn secret() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    crate::vault::tests::add_secret(SECRET_NAME, SECRET);
}

/// An error body without its `request_id` (new on every reply): "the same bytes" otherwise.
fn body(b: &[u8]) -> Value {
    let mut v: Value = serde_json::from_slice(b).unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(b)));
    v.as_object_mut().unwrap().remove("request_id").expect("a request_id");
    v
}

async fn get(t: &T, c: &C, path: &str) -> (u16, String, String) {
    t.req(c, "GET", &format!("/api/v1{path}"), "", "").await
}

fn code(s: &Value) -> &'static str {
    pd::CODES.iter().copied().find(|c| s == c).unwrap_or_else(|| panic!("not a code: {s}"))
}

fn file(f: &Value) -> ViewFile {
    ViewFile { slot: f["slot"].as_str().unwrap().into(), name: f["name"].as_str().unwrap().into(), sha256: f["sha256"].as_str().unwrap().into(), code: code(&f["code"]) }
}

/// The `ViewCell` a phone rebuilds from one CELL exactly as sent.
fn view_of(cell: &Value) -> ViewCell {
    let files = cell["files"].as_array().unwrap().iter().map(file).collect();
    let choices = cell["choices"].as_array().unwrap().iter()
        .map(|c| ViewChoice { id: c["id"].as_str().unwrap().into(), label: c["label"].as_str().unwrap().into(), file: c.get("file").filter(|f| !f.is_null()).map(file) })
        .collect();
    let check = cell.get("check").filter(|c| !c.is_null()).map(|c| ViewCheck {
        result_word: ["pass", "fail", "warn", "other", "none"].into_iter().find(|w| c["result_word"] == *w).unwrap(),
        evidence: c.get("evidence").filter(|e| !e.is_null()).map(file),
    });
    ViewCell { files, choices, check }
}

/// test 1 (status-only: 403, nothing of the board) and test 2 (no grant on the workspace:
/// the same bytes as an unknown workspace). Guards: the `read` scope; `client.sees`.
#[tokio::test]
async fn reads_need_read_on_that_workspace() {
    let (t, c) = setup("pipe-scope").await;
    seed(&t.a.0);
    let status = t.pair(52, &[(&t.a.1, &["status"])], false);
    let other = t.pair(53, &[(&t.b.1, &["read"])], false);
    let (ws, wb) = (t.a.1.clone(), t.b.1.clone());
    let routes = [format!("/workspaces/{ws}/pipelines"), format!("/workspaces/{ws}/pipelines/p1"), format!("/workspaces/{ws}/pipelines/p1/items/i1/stages/draft/files/o0")];
    for r in &routes {
        let (code, _, b) = get(&t, &c, r).await;
        assert!(code == 200 || code == 206, "{r}: {code} {b}");
    }
    for r in &routes {
        let (code, _, b) = get(&t, &status, r).await;
        assert_eq!(code, 403, "{r}: {b}");
        assert_eq!(j(&b)["error"], "missing_scope", "{r}: {b}");
        assert!(!b.contains("Board") && !b.contains("Item") && !b.contains("p1"), "{r}: {b}");
        let (code, _, b) = get(&t, &other, r).await;
        let (code2, _, b2) = get(&t, &other, &r.replace(&ws, "w-nope")).await;
        assert_eq!((code, body(b.as_bytes())), (code2, body(b2.as_bytes())), "{r}");
        assert_eq!(code, 404, "{r}: {b}");
        // B's grant doesn't reach A's pipelines through B's id either.
        let (code, _, b) = get(&t, &other, &r.replace(&ws, &wb)).await;
        if r.ends_with("/pipelines") {
            assert_eq!((code, j(&b)["pipelines"].clone()), (200, json!([])), "{r} through B: {b}");
        } else {
            assert_eq!((code, j(&b)["error"].clone()), (404, json!("not_found")), "{r} through B: {b}");
        }
    }
}

fn cell<'a>(board: &'a Value, item: &str, stage: &str) -> &'a Value {
    let it = board["items"].as_array().unwrap().iter().find(|i| i["id"] == item).unwrap_or_else(|| panic!("no item {item}"));
    &it["cells"][stage]
}

/// tests 3 (a vault secret in a title and in an output's name: `[secret:<name>]`, and
/// `view_fp`/`etag` are the recipes over the redacted strings sent), 4 (no `root`,
/// `output_dir`, folder or workspace path; `name` is the last component), 6 (fields the
/// allowlist doesn't know: absent) and 7 (decision notes: absent). Guards: `v1_scrub` in
/// `view_cell`; last-component naming; the allowlist builder; no `note` field.
#[tokio::test]
async fn the_board_is_redacted_allowlisted_and_names_files_only() {
    let (t, c) = setup("pipe-board").await;
    secret();
    seed(&t.a.0);
    let ws = t.a.1.clone();
    // A Redo with a note on i1/pick, recorded as the window records it (on these outputs).
    let p = crate::pipeline::load(Path::new(&t.a.0), "p1").unwrap();
    let fp = t.app.pipeline_board(&t.a.0, "p1", &p)["cells"]["i1/pick"]["fingerprint"].as_str().unwrap().to_string();
    let d = Decision { verdict: "redo".into(), note: "DECISION-NOTE-TEXT".into(), fingerprint: fp, at: 1_700_000_000.123_4, source: "window".into(), ..Default::default() };
    t.app.store.lock().unwrap().pipeline_decisions.insert(pd::decision_key(&t.a.0, "p1", "i1", "pick"), d.clone());
    let (code, head, b) = get(&t, &c, &format!("/workspaces/{ws}/pipelines/p1")).await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    // 3: redacted, and listed as tainted.
    assert!(!b.contains(SECRET), "{b}");
    let tag = format!("[secret:{SECRET_NAME}]");
    assert_eq!(v["title"], format!("Board {tag}"));
    assert_eq!(v["items"][0]["title"], format!("Item {tag}"));
    assert!(v["tainted"].as_array().unwrap().contains(&json!("title")), "{b}");
    let draft = cell(&v, "i1", "draft");
    let names: Vec<&str> = draft["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["x.png".to_string(), format!("shot-{tag}.png")]);
    assert!(draft["files"][0]["tainted"].as_array().unwrap().contains(&json!("name")), "{draft}");
    for (item, stage) in [("i1", "draft"), ("i1", "qa"), ("i1", "pick"), ("i2", "draft")] {
        let x = cell(&v, item, stage);
        let view = view_of(x);
        assert_eq!(x["view_fp"], pd::view_fp(&view), "{item}/{stage}");
        let dec = (item, stage) == ("i1", "pick");
        let want = pd::cell_etag(["p1", item, stage], &view, x["status"].as_str().unwrap(), x["kind"].as_str().unwrap(), x["state"].as_str().unwrap(), dec.then_some(&d));
        assert_eq!(x["etag"], want, "{item}/{stage}");
    }
    assert_eq!(draft["approvable"], true);
    assert_eq!(cell(&v, "i1", "qa")["check"]["result_word"], "fail");
    assert_eq!(cell(&v, "i1", "qa")["check"]["evidence"]["name"], "report.txt");
    // 4: names only.
    for bad in ["proj-root-dir", "render-out-dir", "sub/dir", r"sub\\dir", "qa/report", "alts/"] {
        assert!(!b.contains(bad), "{bad} in {b}");
    }
    let wsj = serde_json::to_string(&t.a.0).unwrap();
    assert!(!b.contains(wsj.trim_matches('"')) && !b.contains(&t.a.0), "the workspace path is in {b}");
    // 6: the allowlist.
    for bad in ["UNKNOWN-FIELD-VALUE", "x_unknown", "Agent words", "AGENT-NOTE-TEXT", "output_dir", r#""root""#, r#""role""#] {
        assert!(!b.contains(bad), "{bad} in {b}");
    }
    // 7: the decision is shown, its note never.
    let pick = cell(&v, "i1", "pick");
    assert_eq!(pick["decided"], json!({"verdict": "redo", "at_ms": 1_700_000_000_123u64, "source": "window", "pick": null}));
    assert_eq!(pick["state"], "redo");
    assert!(!b.contains("DECISION-NOTE-TEXT") && !b.contains(r#""note""#), "{b}");
    // The board's ETag is its rev, and If-None-Match gets a 304.
    let rev = v["rev"].as_str().unwrap().to_string();
    assert!(head.to_lowercase().contains(&format!(r#"etag: "{rev}""#)), "{head}");
    let (code, _, _) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/pipelines/p1"), "", &format!("If-None-Match: \"{rev}\"\r\n")).await;
    assert_eq!(code, 304);
}

/// test 5: a junction and a missing output are `unavailable` (a second hard link too), with
/// no path and no problem sentence in the body. Guard: codes instead of `problem`.
#[tokio::test]
async fn unavailable_files_carry_only_a_code() {
    let (t, c) = setup("pipe-codes").await;
    seed(&t.a.0);
    let (code, _, b) = get(&t, &c, &format!("/workspaces/{}/pipelines/p1", t.a.1)).await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let x = cell(&v, "i2", "draft");
    let got: Vec<(&str, &str, &str)> = x["files"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap(), f["sha256"].as_str().unwrap(), f["code"].as_str().unwrap())).collect();
    assert_eq!(got, [("f.png", "", "unavailable"), ("gone.png", "", "unavailable"), ("hl.png", "", "unavailable")]);
    assert_eq!(x["approvable"], false);
    for bad in ["jn/", "elsewhere", "not a plain file", "missing", "problem", "can't be read", "MB"] {
        assert!(!b.contains(bad), "{bad} in {b}");
    }
}

/// test 8: slots resolve from the manifest's lists only and open only through
/// `pipeline_preview::open`: an unknown output, choice or evidence, a junction, and a
/// second hard link are all the same 404 bytes; listed plain files are served.
/// Guard: `pipeline_preview::open`.
#[tokio::test]
async fn file_slots_resolve_only_through_the_preview() {
    let (t, c) = setup("pipe-files").await;
    seed(&t.a.0);
    let base = Path::new(&t.a.0).join("proj-root-dir");
    let f = |item: &str, stage: &str, slot: &str| format!("/api/v1/workspaces/{}/pipelines/p1/items/{item}/stages/{stage}/files/{slot}", t.a.1);
    for (item, stage, slot, file) in [("i1", "draft", "o0", "sub/dir/x.png"), ("i1", "pick", "calt-b", "alts/b.png"), ("i1", "qa", "e", "qa/report.txt")] {
        let (code, _, bytes) = t.req_bytes(&c, "GET", &f(item, stage, slot), "").await;
        assert!(code == 206 || code == 200, "{slot}: {code}");
        assert_eq!(bytes, std::fs::read(base.join(file)).unwrap(), "{slot}");
    }
    let (code, _, thumb) = t.req_bytes(&c, "GET", &format!("{}?size=thumb", f("i1", "draft", "o0")), "").await;
    assert_eq!((code, &thumb[..2]), (200, &[0xFF, 0xD8][..]), "a JPEG thumbnail");
    let (_, _, none) = t.req_bytes(&c, "GET", &f("i1", "draft", "o99"), "").await;
    assert!(String::from_utf8_lossy(&none).contains("not_found"));
    let refused = [("i1", "draft", "o99"), ("i1", "draft", "o2"), ("i1", "draft", "o00"), ("i1", "draft", "o-1"), ("i1", "draft", "e"), ("i1", "pick", "cnope"),
        ("i1", "pick", "c"), ("i1", "pick", "cALT-A"), ("i1", "draft", "x0"), ("i9", "draft", "o0"), ("i1", "nope", "o0"),
        ("i2", "draft", "o0"), ("i2", "draft", "o1"), ("i2", "draft", "o2"), ("i3", "draft", "o0"), ("i3", "draft", "o1")];
    for (item, stage, slot) in refused {
        let (code, _, bytes) = t.req_bytes(&c, "GET", &f(item, stage, slot), "").await;
        assert_eq!((code, body(&bytes)), (404, body(&none)), "{item}/{stage}/{slot}");
    }
    // An unknown pipeline is the same 404 too.
    let (code, _, bytes) = t.req_bytes(&c, "GET", &f("i1", "draft", "o0").replace("/p1/", "/p9/"), "").await;
    assert_eq!((code, body(&bytes)), (404, body(&none)));
}

/// The list: a clean file's row (its `rev` is its board's ETag), and a broken file with only
/// its id and how many problems it has.
#[tokio::test]
async fn the_list_has_one_row_per_file() {
    let (t, c) = setup("pipe-list").await;
    secret();
    seed(&t.a.0);
    std::fs::write(Path::new(&t.a.0).join(".orchestrator/pipelines/broken.json"), r#"{"schema": "content-pipeline/1", "id": "other", "title": "BROKEN-TITLE"}"#).unwrap();
    let (code, _, b) = get(&t, &c, &format!("/workspaces/{}/pipelines", t.a.1)).await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let rows = v["pipelines"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{b}");
    let broken = rows.iter().find(|r| r["id"] == "broken").unwrap();
    let mut keys: Vec<&String> = broken.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["id", "problems"], "{broken}");
    assert!(broken["problems"].as_u64().unwrap() >= 1 && !b.contains("BROKEN-TITLE") && !b.contains(SECRET), "{b}");
    let p1 = rows.iter().find(|r| r["id"] == "p1").unwrap();
    // Waiting: i1/draft, i1/qa (a failed check), i1/pick, i2/draft and i3/draft.
    assert_eq!((p1["items"].clone(), p1["waiting"].clone(), p1["problems"].clone()), (json!(3), json!(5), json!(0)), "{p1}");
    assert_eq!(p1["title"], format!("Board [secret:{SECRET_NAME}]"));
    let (_, head, _) = get(&t, &c, &format!("/workspaces/{}/pipelines/p1", t.a.1)).await;
    assert!(head.to_lowercase().contains(&format!(r#"etag: "{}""#, p1["rev"].as_str().unwrap())), "{head} vs {p1}");
}

/// test 4, absolute `root` (the relative one is in `the_board_is_redacted_…`): the file
/// validator refuses it, so the pipeline is a file with errors: its list row is only its id
/// and a count, its board the same 404 as an unknown pipeline, and the path is in neither.
/// Guards: problems as a count only; no board for a file with errors.
#[tokio::test]
async fn an_absolute_root_is_never_sent() {
    let (t, c) = setup("pipe-absroot").await;
    let abs = Path::new(&t.a.0).join("abs-root-dir");
    std::fs::create_dir_all(abs.join("out")).unwrap();
    png(&abs.join("out/x.png"));
    let m = json!({"schema": "content-pipeline/1", "id": "abs", "title": "Abs", "root": abs.to_string_lossy(),
        "stages": [{"id": "draft", "label": "Draft", "gate": "user"}],
        "items": [{"id": "i1", "title": "One", "stages": {"draft": {"status": "review", "outputs": ["out/x.png"]}}}]});
    let dir = Path::new(&t.a.0).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("abs.json"), m.to_string()).unwrap();
    let (code, _, list) = get(&t, &c, &format!("/workspaces/{}/pipelines", t.a.1)).await;
    assert_eq!(code, 200, "{list}");
    let row = &j(&list)["pipelines"][0];
    let mut keys: Vec<&str> = row.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!((row["id"].clone(), keys), (json!("abs"), vec!["id", "problems"]), "{list}");
    let (code, _, board) = get(&t, &c, &format!("/workspaces/{}/pipelines/abs", t.a.1)).await;
    let (code2, _, unknown) = get(&t, &c, &format!("/workspaces/{}/pipelines/nope", t.a.1)).await;
    assert_eq!((code, body(board.as_bytes())), (code2, body(unknown.as_bytes())), "{board}");
    assert_eq!(code, 404);
    for b in [&list, &board] {
        assert!(!b.contains("abs-root-dir") && !b.contains("x.png"), "{b}");
    }
}

/// test 9: `pipeline_changed` reaches a read client of that workspace with its v1 id (not
/// the path) and the pipeline id; a status-only client and an unknown path get nothing.
/// Guards: the read filter; the path→id map.
#[tokio::test]
async fn pipeline_changed_carries_the_id_to_read_clients() {
    let (t, c) = setup("pipe-event").await;
    let status = t.pair(54, &[(&t.a.1, &["status"])], false);
    let mut rs = super::v1_stream_tests::open(&t, &c, "/api/v1/events").await;
    let mut ss = super::v1_stream_tests::open(&t, &status, "/api/v1/events").await;
    let nowhere = Path::new(&t.a.0).parent().unwrap().join("nowhere").to_string_lossy().to_string();
    t.app.hub.broadcast(json!({"kind": "pipeline", "workspace": nowhere, "id": "ghost"}));
    t.app.hub.broadcast(json!({"kind": "pipeline", "workspace": t.a.0.to_uppercase(), "id": "p1"}));
    // A counter both clients get, to know the stream is past the pipeline events.
    t.app.hub.broadcast(json!({"kind": "business", "event": "needs_you_changed", "ws": t.a.1, "sentinel": "s1-end"}));
    let evs = rs.until("s1-end").await;
    let got: Vec<&Value> = evs.iter().filter(|(n, _)| n == "pipeline_changed").map(|(_, d)| d).collect();
    assert_eq!(got.len(), 1, "{evs:?}");
    let mut d = got[0].clone();
    d.as_object_mut().unwrap().remove("tainted");
    assert_eq!(d, json!({"ws": t.a.1, "id": "p1"}));
    let evs = ss.until("needs_you_changed").await;
    assert!(evs.iter().all(|(n, _)| n != "pipeline_changed"), "{evs:?}");
    assert!(evs.iter().any(|(n, _)| n == "needs_you_changed"), "{evs:?}");
}
