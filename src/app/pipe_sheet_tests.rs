//! The contact sheet (`ui/pipe_sheet.js`, P14): Slice 5's static UI tests
//! (docs/pipeline-wave3-plan.md).

fn sheet() -> String {
    include_str!("../../ui/pipe_sheet.js").replace("\r\n", "\n")
}

/// The file names under every thumb are agent-written: textContent only, never an HTML sink;
/// and the sheet sends nothing (no IPC, no request of its own: images load by their URL).
#[test]
fn pipe_sheet_has_no_html_sinks_and_no_ipc() {
    let js = sheet();
    for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "ipcCall(", "chrome.webview", "window.ipc",
                "fetch(", "XMLHttpRequest", "sendBeacon", "EventSource", "WebSocket", "api(", "method:"] {
        assert!(!js.contains(bad), "pipe_sheet.js must not use {bad}");
    }
    assert!(js.contains("PIPE_HOOKS.cell.push") && js.contains(".textContent"), "the checks read the real module");
}

/// Every URL the sheet loads is a pipeline file URL built by `pipeFileUrl`, the rule
/// `pipePreview` uses (pipeline/item/stage/listed path); no other `/api/` path appears.
#[test]
fn pipe_sheet_reads_only_pipeline_files_by_the_preview_rule() {
    let js = sheet();
    for (i, _) in js.match_indices("/api/") {
        assert!(js[i..].starts_with("/api/pipelines/${encodeURIComponent(pid)}/file?"),
            "pipe_sheet.js reads only pipelines/{{id}}/file: {}", &js[i..(i + 40).min(js.len())]);
    }
    assert!(js.contains("pipeFileUrl(pid, item.id, stage.id, o, \"thumb\")"), "thumbs: the preview rule with size=thumb");
    assert!(js.contains("pipeFileUrl(pid, item.id, stage.id, imgs[i])"), "the lightbox: the preview rule, full size");
    assert!(js.contains("loading = \"lazy\""), "thumbs load lazily");
    let app = include_str!("../../ui/app.js").replace("\r\n", "\n");
    assert!(app.contains("function pipeFileUrl(pid, item, stage, path, size) {\n  const q = new URLSearchParams({ t: ORCH.token, item, stage, path });\n  if (size) q.set(\"size\", size);\n  return `/api/pipelines/${encodeURIComponent(pid)}/file?${q}`;\n}"),
        "pipeFileUrl is the one pipeline-file URL rule");
    assert_eq!(app.matches("}/file?").count(), 1,"app.js builds a pipeline file URL only in pipeFileUrl");
    assert!(app.contains("const url = pipeFileUrl(pid, item, stage, path);"), "pipePreview uses the same rule");
    let board = include_str!("../../ui/pipe_board.js");
    assert!(!board.contains("/api/") && board.contains("pipeFileUrl("), "the board's thumbnail uses the same rule");
}

/// Display only: nothing in the sheet approves, redoes or picks.
#[test]
fn pipe_sheet_is_display_only() {
    let js = sheet();
    for bad in ["pipeSend", "pipePick", "pipeDecide", "pipeline_decide", "pipeline_pick", "Approve", "Redo"] {
        assert!(!js.contains(bad), "pipe_sheet.js must not offer {bad}");
    }
}

/// ←/→/Esc work only while the lightbox is open: the one key listener is added when it opens
/// and removed when it closes, and nothing else listens for keys.
#[test]
fn pipe_sheet_keys_only_while_the_lightbox_is_open() {
    let js = sheet();
    assert_eq!(js.matches("addEventListener(\"keydown\"").count(), 1, "one key listener");
    assert_eq!(js.matches("removeEventListener(\"keydown\"").count(), 1, "removed on close");
    assert!(!js.contains("onkeydown") && !js.contains("keyup") && !js.contains("keypress"), "no other key handler");
    let open = js.find("function pipeSheetLightbox(").expect("the lightbox opener");
    let body = &js[open..open + js[open..].find("\n}\n").expect("the opener's end")];
    let add = body.find("document.addEventListener(\"keydown\", onKey, true);").expect("added inside the opener");
    let close = body.find("const close = () => {\n    document.removeEventListener(\"keydown\", onKey, true);").expect("close removes it first");
    assert!(close < add, "the listener is added after close is defined, so every way out removes it");
}

/// P14 offers the sheet only from 4 image outputs up (review-w3-s5 LOW): the threshold and the
/// guard that applies it are pinned.
#[test]
fn pipe_sheet_needs_four_images() {
    let js = sheet();
    assert!(js.contains("const PIPE_SHEET_MIN = 4;"), "the threshold is 4");
    assert!(js.contains("const imgs = (st?.outputs || []).filter(pipeIsImg);\n  if (imgs.length < PIPE_SHEET_MIN) return;"),
        "a cell with fewer image outputs gets no sheet");
}

/// One preview-box header (review-w3-s5 MED): the sheet, the comparison and pipePreview all
/// start with `pipePreviewHead`; no module builds its own header and Close.
#[test]
fn preview_box_header_is_built_once() {
    let app = include_str!("../../ui/app.js");
    for (name, js) in [("app.js", app), ("pipe_sheet.js", include_str!("../../ui/pipe_sheet.js")), ("pipe_compare.js", include_str!("../../ui/pipe_compare.js"))] {
        assert!(js.contains("pipePreviewHead("), "{name} uses pipePreviewHead");
        let n = js.matches("\"pipe-preview-h\"").count();
        assert_eq!(n, usize::from(name == "app.js"), "{name}: the header is built only in pipePreviewHead");
    }
}
