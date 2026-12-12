//! K3 tests: the text logs write through `append_text` (docs/plan-scrub-sink.md §2.1). Each
//! adds a unique vault value (the global list only grows in tests) under `SERIAL`.

use crate::vault::tests::{add_secret, leak, SERIAL};

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("orch-scrub-file-{name}-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `orchestrator.log` (e.g. ssh output logged at `app.rs`): the secret is tagged, the line
/// keeps its stamp and newline.
#[test]
fn log_line_redacts() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let value = format!("cfg-{:016x}", rand::random::<u64>());
    add_secret("LOG_LEAK", &value);
    let dir = scratch("log");
    crate::config::log_line(&dir, &format!("ssh said: {value} ok"));
    let text = std::fs::read_to_string(dir.join("orchestrator.log")).unwrap();
    assert_eq!(leak(&text, &value), None, "{text}");
    assert!(text.ends_with(" ssh said: [secret:LOG_LEAK] ok\n") && text.lines().count() == 1, "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Task logs: each entry is redacted before it's made one line. A secret holding a run of
/// spaces would no longer match once `one_line` joined it, so redacting only the flattened
/// text (as `append_text` alone does) would leak it.
#[test]
fn task_log_redacts_each_line() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let plain = format!("tsk-{:016x}", rand::random::<u64>());
    let spaced = format!("tsp-{:08x}  {:08x}", rand::random::<u32>(), rand::random::<u32>());
    add_secret("TASK_LEAK", &plain);
    add_secret("TASK_SPACED", &spaced);
    let dir = scratch("task");
    let t = crate::tasks::create(&dir, crate::tasks::Task { title: format!("Leak {plain}"), ..Default::default() }).unwrap();
    crate::tasks::append_task_log(&dir, t.id, &[format!("step one\n{plain}"), format!("tried {spaced} then\nstopped")]).unwrap();
    let main = std::fs::read_to_string(dir.join(crate::tasks::DIR).join("log.md")).unwrap();
    let tl = std::fs::read_to_string(dir.join(crate::tasks::DIR).join(crate::tasks::task_log_rel(t.id))).unwrap();
    for (text, v) in [(&main, &plain), (&tl, &plain), (&tl, &spaced)] {
        assert_eq!(leak(text, v), None, "{text}");
        assert_eq!(leak(text, &crate::tasks::one_line(v)), None, "{text}");
    }
    assert!(main.ends_with(" created: Leak [secret:TASK_LEAK]\n"), "{main}");
    let lines: Vec<&str> = tl.lines().map(|l| &l[17..]).collect();
    assert_eq!(lines, ["step one [secret:TASK_LEAK]", "tried [secret:TASK_SPACED] then stopped"], "{tl}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `ledger.csv`: a secret in a thread name is tagged in the booked row; the row is still
/// booked (`ledgered` updated) and the newline rule is kept.
#[test]
fn ledger_redacts() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let value = format!("led-{:016x}", rand::random::<u64>());
    add_secret("LEDGER_LEAK", &value);
    let (app, ws, _) = crate::app::v1_test_app();
    let ledger = std::path::Path::new(&ws).join("ledger").join("ledger.csv");
    std::fs::create_dir_all(ledger.parent().unwrap()).unwrap();
    std::fs::write(&ledger, "date,line").unwrap();
    let name = format!("t-{value}");
    app.store.lock().unwrap().threads.push(crate::store::ThreadRow { name: name.clone(), workspace: ws.clone(), tag: "line-a".into(), cost_usd: 2.0, ..Default::default() });
    app.set_resolved(&name, true, "", "orchestrator").unwrap();
    let text = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(leak(&text, &value), None, "{text}");
    assert!(text.starts_with("date,line\n") && text.ends_with(",line-a,tokens,t-[secret:LEDGER_LEAK],-2.0000,paid,\n"), "{text}");
    let st = app.store.lock().unwrap();
    assert_eq!(st.threads.iter().find(|r| r.name == name).unwrap().ledgered, 2.0, "booked once written");
}

/// `append_text` itself: redacts, adds nothing, and makes the file.
#[test]
fn append_text_redacts_and_adds_nothing() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let value = format!("apx-{:016x}", rand::random::<u64>());
    add_secret("APPEND_LEAK", &value);
    let dir = scratch("append");
    let p = dir.join("x.log");
    super::append_text(&p, &format!("a\t{value}")).unwrap();
    super::append_text(&p, "\nb\n").unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "a\t[secret:APPEND_LEAK]\nb\n");
    let _ = std::fs::remove_dir_all(&dir);
}
