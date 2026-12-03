//! The QR pairing window (docs/api-design.md §1.3.1), a sibling of `native_allow`.
//!
//! It shows the pairing line `orch-pair:v1:<install_id>:<challenge>` as a QR code (and, on
//! request, the challenge as text, `ORCH-XXXX-XXXX-XX`) to the user's phone. The line lives
//! only in this process's memory: never in the webview, the hub, an event, a log, the
//! audit, state.json, the clipboard or a toast. Nothing below assumes it stays secret:
//! holding it grants nothing without the fingerprint typed in the native Allow dialog.
//!
//! One window at a time, for one pairing (`id`). The App calls `open` at a QR start,
//! `answered` at the first valid bundle and `close` when the pairing ends; the window calls
//! `on_end` when the user cancels or closes it, or it loses its capture exclusion.

/// The manual code (review-qr LOW 7): the challenge as `ORCH-XXXX-XXXX-XX`, a shape that
/// can't be mistaken for a fingerprint (`XXXXX-XXXXX`). The window paints it on request.
#[cfg_attr(not(test), allow(dead_code))]
pub fn manual_code(challenge: &str) -> String {
    let mut out = String::from("ORCH-");
    for (i, ch) in challenge.chars().enumerate() {
        if i == 4 || i == 8 {
            out.push('-');
        }
        out.push(ch);
    }
    out
}

/// What the window is told to end with (Cancel, close, or the capture exclusion lost).
pub type OnEnd = Box<dyn Fn() + Send + Sync>;

/// Show the QR window for pairing `id`. Returns once the window is up with its capture
/// exclusion read back, or an error (then nothing with a code was ever shown).
pub fn open(id: u64, line: String, expires: i64, on_end: OnEnd) -> Result<(), String> {
    #[cfg(test)]
    {
        test_seam::open(id, line, expires, on_end)
    }
    #[cfg(not(test))]
    {
        let _ = (id, line, expires, on_end);
        Err("This PC can't hide the code from screen capture: use paste pairing".into())
    }
}

/// A device answered pairing `id`'s code: stop showing it for good.
pub fn answered(id: u64) {
    #[cfg(test)]
    test_seam::note("answered", id);
    #[cfg(not(test))]
    let _ = id;
}

/// Pairing `id` ended: close its window and forget the line.
pub fn close(id: u64) {
    #[cfg(test)]
    test_seam::note("close", id);
    #[cfg(not(test))]
    let _ = id;
}

/// App-level tests never open a window: `open` records the call here instead. The
/// window's own tests (hidden desktop only) drive the real window directly.
#[cfg(test)]
pub mod test_seam {
    use std::sync::Mutex;

    /// (what, pairing id) for every call, in order.
    pub static CALLS: Mutex<Vec<(&'static str, u64)>> = Mutex::new(vec![]);
    /// Install ids whose windows fail to open (a failed capture exclusion).
    pub static FAIL: Mutex<Vec<String>> = Mutex::new(vec![]);
    /// The lines handed to the window, by pairing id (only tests read them).
    pub static LINES: Mutex<Vec<(u64, String)>> = Mutex::new(vec![]);

    pub fn note(what: &'static str, id: u64) {
        CALLS.lock().unwrap().push((what, id));
    }

    pub fn open(id: u64, line: String, _expires: i64, _on_end: super::OnEnd) -> Result<(), String> {
        note("open", id);
        if FAIL.lock().unwrap().iter().any(|i| line.contains(i.as_str())) {
            return Err("This PC can't hide the code from screen capture: use paste pairing".into());
        }
        LINES.lock().unwrap().push((id, line));
        Ok(())
    }

    /// The calls for pairing `id`.
    pub fn calls(id: u64) -> Vec<&'static str> {
        CALLS.lock().unwrap().iter().filter(|(_, i)| *i == id).map(|(w, _)| *w).collect()
    }
}
