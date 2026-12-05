use super::*;
use serde_json::json;

/// A scratch folder that is deleted when dropped, even when the test panics.
pub(crate) struct Tmp(PathBuf);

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

/// A new empty scratch folder `orch-<tag>-<random>` in the temp dir.
pub(crate) fn tmp(tag: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("orch-{tag}-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn sample() -> Value {
    json!({
        "schema": SCHEMA, "id": "shorts", "title": "Short videos", "root": "studio",
        "roles": [{"id": "writer", "label": "Writer", "thread": "writer-1"}],
        "stages": [
            {"id": "script", "label": "Script", "role": "writer", "output_dir": "items/{item}/script", "kinds": ["text"], "gate": "user", "needs": []},
            {"id": "voice", "label": "Voice", "kinds": ["audio"]}
        ],
        "items": [{"id": "ep-1", "title": "Episode 1", "created": "2026-12-02T10:00:00Z",
            "stages": {"script": {"status": "review", "agent": "writer-1", "outputs": ["items/ep-1/script/v2.md"],
                "choices": [{"id": "a", "label": "Warm", "path": "items/ep-1/a.mp3"}],
                "check": {"result": "pass", "evidence": "items/ep-1/report.md"}, "note": "v2"}}}],
        "future_field": {"kept": true}
    })
}

#[test]
fn parses_a_valid_manifest_keeps_unknown_fields_and_defaults_the_gate_to_user() {
    let p = parse(&sample().to_string());
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let m = p.manifest.unwrap();
    assert_eq!(m.stages[1].gate.as_deref(), Some("user"), "a missing gate is the user's (fail closed)");
    assert_eq!(m.extra["future_field"], json!({"kept": true}));
    let back = serde_json::to_value(&m).unwrap();
    assert_eq!(back["future_field"], json!({"kept": true}), "unknown fields survive a write");
    assert_eq!(back["items"][0]["stages"]["script"]["choices"][0]["path"], "items/ep-1/a.mp3");
}

#[test]
fn strict_parse_refuses_wrong_types_and_bad_values() {
    let mut v = sample();
    v["stages"] = json!("script");
    assert!(parse(&v.to_string()).manifest.is_none(), "a wrong type is a parse error");
    assert!(parse("not json").manifest.is_none());
    for (path, bad, want) in [
        ("/schema", json!("content-pipeline/2"), "schema"),
        ("/id", json!("Shorts"), "pipeline id"),
        ("/stages/0/gate", json!("never"), "gate"),
        ("/stages/0/kinds", json!(["html"]), "kind"),
        ("/stages/0/role", json!("ghost"), "isn't in roles"),
        ("/stages/0/needs", json!(["script"]), "isn't another stage"),
        ("/items/0/stages/script/status", json!("approved"), "status"),
        ("/items/0/stages/script/check/result", json!("ok"), "check result"),
        ("/items/0/id", json!("ep 1"), "item id"),
        ("/items/0/stages/script/choices/0/id", json!("A"), "choice id"),
    ] {
        let mut v = sample();
        *v.pointer_mut(path).unwrap() = bad;
        let p = parse(&v.to_string());
        assert!(p.errors.iter().any(|e| e.contains(want)), "{path}: {:?}", p.errors);
    }
    let mut v = sample();
    v["items"][0]["stages"]["nope"] = json!({"status": "todo"});
    assert!(parse(&v.to_string()).errors.iter().any(|e| e.contains("no such stage")));
    let mut v = sample();
    v["stages"][1]["id"] = json!("script");
    assert!(parse(&v.to_string()).errors.iter().any(|e| e.contains("appears twice")));
}

#[test]
fn caps_on_size_items_and_stages() {
    let big = format!("{{\"schema\":\"{SCHEMA}\",\"id\":\"x\",\"title\":\"{}\"}}", "a".repeat(MAX_BYTES));
    assert!(parse(&big).errors[0].contains("bigger than"));
    let mut v = sample();
    v["stages"] = json!((0..=MAX_STAGES).map(|i| json!({"id": format!("s{i}")})).collect::<Vec<_>>());
    v["items"] = json!([]);
    assert!(parse(&v.to_string()).errors.iter().any(|e| e.contains("more than 30 stages")));
    v["stages"] = json!([{"id": "s"}]);
    v["items"] = json!((0..=MAX_ITEMS).map(|i| json!({"id": format!("i{i}")})).collect::<Vec<_>>());
    assert!(parse(&v.to_string()).errors.iter().any(|e| e.contains("more than 500 items")));
    v["items"] = json!((0..MAX_ITEMS).map(|i| json!({"id": format!("i{i}")})).collect::<Vec<_>>());
    assert!(parse(&v.to_string()).errors.is_empty(), "exactly the cap is fine");
}

#[test]
fn every_bad_path_form_is_refused() {
    for bad in ["", "../x", "a/../../x", "a\\..\\x", "..", "/etc/x", "\\x", "\\\\server\\share\\x", "//server/share/x",
        "C:\\x", "C:x", "c:/x", "file.txt:stream", "a/.../x", "a/.. /x", "a/. ./x", "a\u{0}b", "a\nb"] {
        assert!(check_path(bad).is_err(), "{bad:?} passed");
        let mut v = sample();
        v["items"][0]["stages"]["script"]["outputs"] = json!([bad]);
        assert!(!parse(&v.to_string()).errors.is_empty(), "{bad:?} passed in outputs");
    }
    assert!(check_path(&"a".repeat(MAX_PATH + 1)).is_err());
    for ok in ["a.md", "items/ep-1/v2.md", "./a", "a\\b.png", "items/{item}/script", "a/.hidden", "a..b"] {
        assert!(check_path(ok).is_ok(), "{ok:?} refused");
    }
    // Each field that holds a path is checked.
    for (ptr, bad) in [("/root", "../up"), ("/stages/0/output_dir", "C:\\x"), ("/items/0/stages/script/choices/0/path", "\\\\h\\s"),
        ("/items/0/stages/script/check/evidence", "/abs")] {
        let mut v = sample();
        *v.pointer_mut(ptr).unwrap() = json!(bad);
        assert!(!parse(&v.to_string()).errors.is_empty(), "{ptr} {bad:?} passed");
    }
    let ws = tmp("resolve");
    assert_eq!(resolve(&ws, Some("studio"), "a/b.md").unwrap(), ws.join("studio").join("a/b.md"));
    assert!(resolve(&ws, Some("../x"), "a").is_err() && resolve(&ws, None, "..\\x").is_err());
}

#[test]
fn decision_fields_in_the_manifest_are_ignored() {
    let mut v = sample();
    v["approved"] = json!(true);
    v["stages"][0]["approved_by"] = json!("someone");
    v["items"][0]["decision"] = json!("approve");
    v["items"][0]["stages"]["script"]["approved"] = json!(true);
    v["items"][0]["stages"]["script"]["picked"] = json!("a");
    v["items"][0]["stages"]["script"]["meta"] = json!({"verdict": "approve", "keep": 1});
    v["items"][0]["stages"]["script"]["choices"][0]["Picked"] = json!(true);
    let p = parse(&v.to_string());
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(p.ignored.len(), 7, "{:?}", p.ignored);
    let text = serde_json::to_string(&p.manifest.unwrap()).unwrap().to_ascii_lowercase();
    for w in ["approv", "decision", "verdict", "pick"] {
        assert!(!text.contains(w), "{w} survived: {text}");
    }
    assert!(text.contains("\"keep\":1"), "other unknown fields stay");
}

#[test]
fn list_and_load_read_the_workspace_files_with_errors() {
    let ws = tmp("read");
    assert_eq!(list_json(&ws)["pipelines"], json!([]));
    let dir = ws.join(".orchestrator").join(SUBDIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shorts.json"), sample().to_string()).unwrap();
    std::fs::write(dir.join("broken.json"), "{").unwrap();
    std::fs::write(dir.join("Bad Name.json"), sample().to_string()).unwrap();
    std::fs::write(dir.join("other.json"), sample().to_string()).unwrap(); // id says "shorts"
    let l = list_json(&ws);
    let ids: Vec<&str> = l["pipelines"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["broken", "other", "shorts"]);
    assert_eq!(l["pipelines"][2]["ok"], true);
    assert_eq!(l["pipelines"][2]["items"], 1);
    assert_eq!(l["pipelines"][0]["ok"], false);
    assert!(l["pipelines"][1]["errors"][0].as_str().unwrap().contains("its id is"));
    let one = load(&ws, "shorts").unwrap().to_json();
    assert_eq!(one["pipeline"]["stages"][1]["gate"], "user");
    assert!(load(&ws, "../x").is_err() && load(&ws, "missing").is_err());
}

fn create_args() -> Value {
    json!({"pipeline": "shorts", "title": "Shorts", "roles": [{"id": "writer"}],
        "stages": [{"id": "script", "role": "writer"}, {"id": "voice", "gate": "auto"}],
        "items": [{"id": "ep-1", "title": "One"}]})
}

#[test]
fn update_creates_then_changes_and_writes_atomically() {
    let ws = tmp("upd");
    let (m, msg) = update(&ws, &create_args()).unwrap();
    assert!(msg.starts_with("created"), "{msg}");
    assert_eq!(m.stages[0].gate.as_deref(), Some("user"));
    assert!(m.items[0].created.is_some());
    let (m, msg) = update(&ws, &json!({"pipeline": "shorts", "updates": [{"item": "ep-1", "stage": "script", "status": "review",
        "agent": "writer-1", "started": "now", "outputs": ["items/ep-1/v1.md"], "choices": [{"id": "a", "path": "a.mp3"}],
        "check": {"result": "pass"}, "note": "first take"}]})).unwrap();
    assert!(msg.starts_with("updated") && msg.contains("1 stage updates"), "{msg}");
    let st = &m.items[0].stages["script"];
    assert_eq!((st.status.as_str(), st.outputs.len(), st.started.as_ref().unwrap().len()), ("review", 1, 20));
    let back = load(&ws, "shorts").unwrap();
    assert!(back.errors.is_empty());
    assert_eq!(back.manifest.unwrap(), m, "the file holds what the tool returned");
    let dir = ws.join(".orchestrator").join(SUBDIR);
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["shorts.json"], "no temp file left behind");
    // A refused update writes nothing: the old file is byte-identical.
    let before = std::fs::read(dir.join("shorts.json")).unwrap();
    assert!(update(&ws, &json!({"pipeline": "shorts", "updates": [{"item": "ep-1", "stage": "script", "outputs": ["../escape"]}]})).is_err());
    assert!(update(&ws, &json!({"pipeline": "shorts", "updates": [{"item": "ep-9", "stage": "script"}]})).is_err());
    assert_eq!(std::fs::read(dir.join("shorts.json")).unwrap(), before);
    // A failed rename (the target is a folder) leaves no temp file.
    let (m2, _) = update(&ws, &json!({"pipeline": "p2", "stages": [{"id": "a"}]})).unwrap();
    assert_eq!(m2.id, "p2");
    std::fs::remove_file(dir.join("p2.json")).unwrap();
    std::fs::create_dir(dir.join("p2.json")).unwrap();
    assert!(update(&ws, &json!({"pipeline": "p2", "stages": [{"id": "a"}]})).is_err());
    let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".tmp-")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn parallel_updates_all_land() {
    let ws = tmp("par");
    update(&ws, &json!({"pipeline": "p", "stages": [{"id": "s"}]})).unwrap();
    let hs: Vec<_> = (0..8).map(|i| {
        let ws = ws.to_path_buf();
        std::thread::spawn(move || update(&ws, &json!({"pipeline": "p", "items": [{"id": format!("i{i}")}]})).unwrap())
    }).collect();
    hs.into_iter().for_each(|h| { h.join().unwrap(); });
    assert_eq!(load(&ws, "p").unwrap().manifest.unwrap().items.len(), 8);
}

#[test]
fn update_refuses_decisions_and_loosening_a_gate() {
    let ws = tmp("dec");
    update(&ws, &create_args()).unwrap();
    for bad in [
        json!({"pipeline": "shorts", "updates": [{"item": "ep-1", "stage": "script", "approved": true}]}),
        json!({"pipeline": "shorts", "updates": [{"item": "ep-1", "stage": "script", "choices": [{"id": "a", "picked": true}]}]}),
        json!({"pipeline": "shorts", "decision": "approve"}),
        json!({"pipeline": "shorts", "stages": [{"id": "script", "verdict": "ok"}]}),
    ] {
        let e = update(&ws, &bad).unwrap_err();
        assert!(e.contains("decisions"), "{e}");
    }
    let e = update(&ws, &json!({"pipeline": "shorts", "stages": [{"id": "script", "gate": "auto"}]})).unwrap_err();
    assert!(e.contains("loosen"), "{e}");
    assert!(update(&ws, &json!({"pipeline": "shorts", "stages": [{"id": "script", "gate": "check"}]})).is_err(), "user -> check loosens too");
    // Omitting the gate keeps it; tightening is fine.
    let (m, _) = update(&ws, &json!({"pipeline": "shorts", "stages": [{"id": "script", "label": "Script"}, {"id": "voice", "gate": "user"}]})).unwrap();
    assert_eq!((m.stages[0].gate.as_deref(), m.stages[1].gate.as_deref()), (Some("user"), Some("user")));
    // No workspace argument: the tool writes only the caller's own workspace.
    assert!(update(&ws, &json!({"pipeline": "shorts", "workspace": "elsewhere"})).unwrap_err().contains("unknown field"));
}

/// review-pipe-a-rr1 LOW-B: omitting the gate keeps a looser one too (it isn't reset to the
/// default "user").
#[test]
fn an_auto_stage_updated_without_a_gate_stays_auto() {
    let ws = tmp("auto");
    update(&ws, &json!({"pipeline": "p", "stages": [{"id": "s", "gate": "auto"}]})).unwrap();
    let (m, _) = update(&ws, &json!({"pipeline": "p", "stages": [{"id": "s", "label": "Renamed"}]})).unwrap();
    assert_eq!((m.stages[0].label.as_str(), m.stages[0].gate.as_deref()), ("Renamed", Some("auto")));
    assert_eq!(load(&ws, "p").unwrap().manifest.unwrap().stages[0].gate.as_deref(), Some("auto"));
}

#[test]
fn an_unreadable_existing_file_refuses_the_update_and_is_left_alone() {
    let ws = tmp("unread");
    update(&ws, &create_args()).unwrap();
    let f = ws.join(".orchestrator/pipelines/shorts.json");
    // Unparseable.
    std::fs::write(&f, b"{ not json").unwrap();
    let e = update(&ws, &create_args()).unwrap_err();
    assert!(e.contains("can't be read"), "{e}");
    assert_eq!(std::fs::read(&f).unwrap(), b"{ not json", "an unparseable file was overwritten");
    // Not UTF-8.
    std::fs::write(&f, [0xff, 0xfe, 0x00]).unwrap();
    assert!(update(&ws, &create_args()).is_err());
    assert_eq!(std::fs::read(&f).unwrap(), [0xff, 0xfe, 0x00]);
    // The path is a directory (can't be opened as a file): refused, not replaced.
    std::fs::remove_file(&f).unwrap();
    std::fs::create_dir(&f).unwrap();
    let e = update(&ws, &create_args()).unwrap_err();
    assert!((e.contains("can't be opened") || e.contains("isn't a regular file")) && f.is_dir(), "{e}");
}

#[test]
fn a_workspace_can_hold_at_most_max_pipelines() {
    let ws = tmp("cap");
    let dir = ws.join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..MAX_PIPELINES {
        std::fs::write(dir.join(format!("p{i:03}.json")), format!(r#"{{"schema":"{SCHEMA}","id":"p{i:03}"}}"#)).unwrap();
    }
    let e = update(&ws, &json!({"pipeline": "one-more", "stages": [{"id": "s"}]})).unwrap_err();
    assert!(e.contains("already has"), "{e}");
    assert!(!dir.join("one-more.json").exists());
    // Changing an existing one is still fine.
    let (_, how) = update(&ws, &json!({"pipeline": "p000", "stages": [{"id": "s"}]})).unwrap();
    assert!(how.starts_with("updated") || how.starts_with("created"), "{how}");
}

#[test]
fn the_tool_refuses_unknown_fields_in_roles_stages_choices_and_check() {
    let ws = tmp("keys");
    update(&ws, &create_args()).unwrap();
    for bad in [
        json!({"pipeline": "shorts", "roles": [{"id": "writer", "extra": 1}]}),
        json!({"pipeline": "shorts", "stages": [{"id": "script", "extra": 1}]}),
        json!({"pipeline": "shorts", "updates": [{"item": "ep-1", "stage": "script", "choices": [{"id": "a", "extra": 1}]}]}),
        json!({"pipeline": "shorts", "updates": [{"item": "ep-1", "stage": "script", "check": {"result": "pass", "extra": 1}}]}),
    ] {
        let e = update(&ws, &bad).unwrap_err();
        assert!(e.contains("unknown field"), "{e}");
    }
}

#[test]
fn more_decision_words_are_caught_but_no_protocol_field_is() {
    for k in ["redo", "redone", "accepted", "accept", "selected", "select", "chose", "chosen", "Redo_it"] {
        assert!(is_decision_key(k), "{k}");
    }
    // Every field name the protocol and the types use must stay allowed.
    for k in ["schema", "id", "title", "root", "roles", "stages", "items", "updates", "label", "thread", "role",
        "output_dir", "kinds", "gate", "needs", "created", "status", "agent", "started", "finished", "outputs",
        "choices", "check", "result", "evidence", "note", "path", "pipeline"] {
        assert!(!is_decision_key(k), "{k}");
    }
    let ws = tmp("words");
    let e = update(&ws, &json!({"pipeline": "shorts", "items": [{"id": "x", "chosen": 1}]})).unwrap_err();
    assert!(e.contains("decisions"), "{e}");
}

/// P11: a manifest whose item `ep-1` lists files in two stages and whose item `ep-2` lists
/// `other.png`, with `cover` set on `ep-1`.
fn with_cover(cover: Value) -> Parsed {
    parse(&json!({
        "schema": SCHEMA, "id": "shorts",
        "stages": [{"id": "script"}, {"id": "art"}],
        "items": [
            {"id": "ep-1", "cover": cover, "stages": {
                "script": {"status": "done", "outputs": ["items/ep-1/v1.md"], "check": {"result": "pass", "evidence": "items/ep-1/proof.png"}},
                "art": {"status": "review", "outputs": ["items/ep-1/a.png"], "choices": [{"id": "b", "path": "items/ep-1/b.png"}]}}},
            {"id": "ep-2", "stages": {"art": {"status": "review", "outputs": ["items/ep-2/other.png"]}}}]
    }).to_string())
}

#[test]
fn a_cover_listed_by_one_of_the_items_stages_is_kept() {
    for c in ["items/ep-1/a.png", "items/ep-1/b.png", "items/ep-1/proof.png", "items/ep-1/v1.md"] {
        let p = with_cover(json!(c));
        assert!(p.errors.is_empty() && p.ignored.is_empty(), "{c}: {:?} {:?}", p.errors, p.ignored);
        assert_eq!(p.manifest.unwrap().items[0].cover.as_deref(), Some(c));
    }
    let p = with_cover(Value::Null);
    assert!(p.ignored.is_empty() && p.manifest.unwrap().items[0].cover.is_none(), "no cover is fine");
}

#[test]
fn a_cover_that_isnt_a_listed_plain_path_of_this_item_is_ignored_with_a_reason() {
    for (c, why) in [
        (json!("items/ep-1/unlisted.png"), "isn't a file one of this item's stages lists"),
        (json!("items/ep-2/other.png"), "isn't a file one of this item's stages lists"),
        (json!("../items/ep-1/a.png"), "isn't a plain relative path"),
        (json!("items/../items/ep-1/a.png"), "isn't a plain relative path"),
        (json!(r"C:\items\ep-1\a.png"), "isn't a plain relative path"),
        (json!("/items/ep-1/a.png"), "isn't a plain relative path"),
        (json!("items/ep-1/a.png:secret"), "isn't a plain relative path"),
        (json!(""), "isn't a plain relative path"),
        (json!(5), "isn't a string"),
        (json!(["items/ep-1/a.png"]), "isn't a string"),
        (json!({"path": "items/ep-1/a.png"}), "isn't a string"),
    ] {
        let p = with_cover(c.clone());
        assert!(p.errors.is_empty(), "{c}: a bad cover is never an error, the board stays: {:?}", p.errors);
        assert_eq!(p.ignored, vec![format!("items.ep-1.cover: {why}")], "{c}");
        let m = p.manifest.unwrap();
        assert!(m.items[0].cover.is_none(), "{c}: dropped");
        assert_eq!(m.items.len(), 2, "{c}: the board is whole");
    }
}

#[test]
fn the_tool_sets_a_listed_cover_and_drops_any_other() {
    let ws = tmp("pipe-cover");
    let made = update(&ws, &json!({"pipeline": "shorts", "stages": [{"id": "art"}],
        "items": [{"id": "ep-1", "cover": "items/a.png"}],
        "updates": [{"item": "ep-1", "stage": "art", "status": "review", "outputs": ["items/a.png"]}]})).unwrap();
    assert_eq!(made.0.items[0].cover.as_deref(), Some("items/a.png"));
    assert!(!made.1.contains("not kept"), "{}", made.1);
    assert_eq!(load(&ws, "shorts").unwrap().manifest.unwrap().items[0].cover.as_deref(), Some("items/a.png"), "written");
    let (m, msg) = update(&ws, &json!({"pipeline": "shorts", "items": [{"id": "ep-1", "cover": "items/b.png"}]})).unwrap();
    assert!(m.items[0].cover.is_none(), "an unlisted cover isn't saved");
    assert!(msg.ends_with("; not kept: items.ep-1.cover: isn't a file one of this item's stages lists"), "{msg}");
    assert!(load(&ws, "shorts").unwrap().manifest.unwrap().items[0].cover.is_none());
}

/// P8/P10/P11 (wave-3 Slice 3): the board module shows agent-written text only through
/// textContent and properties, and decides nothing (no IPC).
#[test]
fn pipe_board_js_has_no_html_sinks_and_no_ipc() {
    let js = include_str!("../ui/pipe_board.js");
    for sink in [".innerHTML", ".outerHTML", "insertAdjacentHTML", "document.write", "ipcCall"] {
        assert!(!js.contains(sink), "pipe_board.js must not use {sink}");
    }
    assert!(js.contains("PIPE_HOOKS.item.push") && js.contains("PIPE_HOOKS.page.push") && js.contains("PIPE_HOOKS.head.push"), "the checks read the real module");
}

#[test]
fn create_refuses_an_existing_pipeline_and_leaves_it_unchanged() {
    let ws = tmp("create");
    let (m, msg) = create(&ws, &create_args()).unwrap();
    assert!(msg.starts_with("created") && m.stages.len() == 2, "{msg}");
    let file = ws.join(".orchestrator").join(SUBDIR).join("shorts.json");
    let before = std::fs::read(&file).unwrap();
    // Same id: never merged into or overwritten, even by a valid manifest.
    let e = create(&ws, &json!({"pipeline": "shorts", "title": "Other", "stages": [{"id": "x"}]})).unwrap_err();
    assert!(e.contains("already exists"), "{e}");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // A file that exists but is broken is refused too, untouched.
    std::fs::write(&file, b"{not json").unwrap();
    assert!(create(&ws, &create_args()).unwrap_err().contains("already exists"));
    assert_eq!(std::fs::read(&file).unwrap(), b"{not json");
}

#[test]
fn create_validates_and_caps_like_update() {
    let ws = tmp("create-val");
    let dir = ws.join(".orchestrator").join(SUBDIR);
    assert!(create(&ws, &json!({"pipeline": "p", "stages": [{"id": "s", "output_dir": "../x"}]})).is_err());
    assert!(create(&ws, &json!({"pipeline": "p", "stages": [{"id": "s"}], "approved": true})).is_err());
    assert!(create(&ws, &json!({"pipeline": "P!", "stages": [{"id": "s"}]})).is_err());
    assert!(!dir.join("p.json").exists(), "a refused create writes nothing");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..MAX_PIPELINES {
        std::fs::write(dir.join(format!("x{i}.json")), b"{}").unwrap();
    }
    assert!(create(&ws, &json!({"pipeline": "p", "stages": [{"id": "s"}]})).unwrap_err().contains("already has"));
}

#[test]
fn parallel_creates_of_one_id_make_exactly_one() {
    let ws = tmp("create-par");
    let hs: Vec<_> = (0..8).map(|i| {
        let ws = ws.to_path_buf();
        std::thread::spawn(move || create(&ws, &json!({"pipeline": "p", "stages": [{"id": "s"}], "items": [{"id": format!("i{i}")}]})).is_ok())
    }).collect();
    let made = hs.into_iter().map(|h| h.join().unwrap()).filter(|ok| *ok).count();
    assert_eq!(made, 1);
    assert_eq!(load(&ws, "p").unwrap().manifest.unwrap().items.len(), 1);
}
