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
//! `on_end` when the user cancels or closes it, it expires, or it loses its capture
//! exclusion.
//!
//! Capture exclusion is defence in depth, not the guarantee:
//! - the window is created hidden, `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` is set
//!   and read back with `GetWindowDisplayAffinity`, and only then is it shown; if either
//!   fails it's never shown and the offer is dropped;
//! - every `WM_PAINT` reads the affinity back first and paints blank (ending the offer) if
//!   it changed; `WM_PRINT` and `WM_PRINTCLIENT` paint blank;
//! - the code is painted from memory (no child control holds it, the window text is only the
//!   title, other processes' `WM_SETTEXT` is ignored), and not at all while minimised, while
//!   the session is locked, or after a device answered.

/// What the window says when it can't hide the code from capture (the offer is dropped).
pub const CANT_HIDE: &str = "This PC can't hide the code from screen capture: use paste pairing";

/// The manual code (review-qr LOW 7): the challenge as `ORCH-XXXX-XXXX-XX`, a shape that
/// can't be mistaken for a fingerprint (`XXXXX-XXXXX`). The window paints it on request.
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

/// The QR code of `line`: byte mode, error correction M, the smallest version from 1 to 4
/// (§1.3.1). Its width and its modules, row by row (`true` is dark).
pub fn modules(line: &str) -> Result<(usize, Vec<bool>), String> {
    use qrcode::{bits::Bits, Color, EcLevel, QrCode, Version};
    for v in 1..=4 {
        let mut bits = Bits::new(Version::Normal(v));
        if bits.push_byte_data(line.as_bytes()).is_err() || bits.push_terminator(EcLevel::M).is_err() {
            continue;
        }
        if let Ok(code) = QrCode::with_bits(bits, EcLevel::M) {
            return Ok((code.width(), code.to_colors().into_iter().map(|c| c == Color::Dark).collect()));
        }
    }
    Err("the pairing line doesn't fit a version 4 QR code".into())
}

/// What one paint shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Painted {
    /// The QR code.
    Code,
    /// The manual code.
    Text,
    /// "A device answered this code…": never the code again.
    Answered,
    /// Minimised or locked: "Restore this window to show the code".
    Hidden,
    /// The capture exclusion is gone: nothing, and the offer ends.
    Blank,
}

/// What a paint may show. The affinity read back comes first.
pub fn decide(affinity_ok: bool, answered: bool, iconic: bool, locked: bool, as_text: bool) -> Painted {
    if !affinity_ok {
        Painted::Blank
    } else if answered {
        Painted::Answered
    } else if iconic || locked {
        Painted::Hidden
    } else if as_text {
        Painted::Text
    } else {
        Painted::Code
    }
}

/// What the window is told to end with (Cancel, close, expiry, or the capture exclusion lost).
pub type OnEnd = Box<dyn Fn() + Send + Sync>;

/// Show the QR window for pairing `id`. Returns once the window is up with its capture
/// exclusion read back, or an error (then nothing with a code was ever shown).
pub fn open(id: u64, line: String, expires: i64, on_end: OnEnd) -> Result<(), String> {
    #[cfg(test)]
    {
        test_seam::open(id, line, expires, on_end)
    }
    #[cfg(all(not(test), windows))]
    {
        imp::open(id, line, expires, on_end, || {}).map(|_| ())
    }
    #[cfg(all(not(test), not(windows)))]
    {
        let _ = (id, line, expires, on_end);
        Err(CANT_HIDE.into())
    }
}

/// A device answered pairing `id`'s code: stop showing it for good.
pub fn answered(id: u64) {
    #[cfg(test)]
    test_seam::note("answered", id);
    #[cfg(windows)]
    imp::post(id, imp::MSG_ANSWERED);
    #[cfg(not(windows))]
    let _ = id;
}

/// Pairing `id` ended: close its window and forget the line.
pub fn close(id: u64) {
    #[cfg(test)]
    test_seam::note("close", id);
    #[cfg(windows)]
    imp::post(id, imp::MSG_CLOSE);
    #[cfg(not(windows))]
    let _ = id;
}

#[cfg(windows)]
pub(crate) mod imp {
    use super::{decide, manual_code, OnEnd, Painted, CANT_HIDE};
    use std::cell::RefCell;
    #[cfg(test)]
    use std::sync::atomic::Ordering;
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub const MSG_ANSWERED: u32 = WM_APP + 1;
    pub const MSG_CLOSE: u32 = WM_APP + 2;
    const MSG_END: u32 = WM_APP + 3;
    const ID_CANCEL: usize = 1;
    const ID_TEXT: usize = 2;
    const TIMER_EXPIRE: usize = 1;
    const WTS_SESSION_LOCK: usize = 0x7;
    const WTS_SESSION_UNLOCK: usize = 0x8;
    pub const TITLE: &str = "Orchestrator: pair your phone";
    const ANSWERED: &str = "A device answered this code. Your phone should now show a fingerprint. If it doesn't, Cancel.";
    const RESTORE: &str = "Restore this window to show the code";
    const SCAN: &str = "In the companion app: Orchestrator tab, Pair, then scan this code.";
    const AS_TEXT: &str = "Pairing code: type this on your phone";

    /// The live window: its pairing id, handle and token. `MSG_ANSWERED` and `MSG_CLOSE`
    /// count only with the token in wParam, so another process posting them does nothing
    /// (review-073b-q LOW 3).
    static LIVE: Mutex<Option<(u64, isize, usize)>> = Mutex::new(None);

    /// The window's memory, on its own thread only. Dropping it overwrites the line.
    pub(crate) struct State {
        line: String,
        modules: (usize, Vec<bool>),
        answered: bool,
        as_text: bool,
        locked: bool,
        ending: bool,
        token: usize,
        on_end: Option<OnEnd>,
    }

    impl State {
        fn wipe(&mut self) {
            // SAFETY: '0' bytes keep the String valid UTF-8.
            unsafe { self.line.as_bytes_mut() }.fill(b'0');
            self.line.clear();
            self.modules.1.fill(false);
            self.modules.1.clear();
        }
    }

    impl Drop for State {
        fn drop(&mut self) {
            self.wipe();
        }
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Post `msg` to pairing `id`'s window, if it's the live one (our own window).
    pub fn post(id: u64, msg: u32) {
        let live = *LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((i, h, token)) = live {
            if i == id {
                // SAFETY: a window of this process; a stale handle just fails.
                unsafe { PostMessageW(h as HWND, msg, token, 0) };
            }
        }
    }

    /// Is the window's display affinity still WDA_EXCLUDEFROMCAPTURE?
    fn affinity_ok(hwnd: HWND) -> bool {
        let mut a = 0u32;
        // SAFETY: our window and a u32 out-parameter.
        let ok = unsafe { GetWindowDisplayAffinity(hwnd, &mut a) } != 0;
        // Tests: the next read-back fails (a PC where the exclusion doesn't stick).
        #[cfg(test)]
        if trace::FAIL_AFFINITY.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        ok && a == WDA_EXCLUDEFROMCAPTURE
    }

    /// Open the window on its own thread (`before` runs first there: tests move it to a
    /// hidden desktop) and wait until it's shown with the exclusion read back. Its handle.
    pub fn open(id: u64, line: String, expires: i64, on_end: OnEnd, before: impl FnOnce() + Send + 'static) -> Result<isize, String> {
        let modules = super::modules(&line)?;
        if let Some((_, h, token)) = LIVE.lock().unwrap_or_else(|e| e.into_inner()).take() {
            // SAFETY: our own window; one live code at a time.
            unsafe { PostMessageW(h as HWND, MSG_CLOSE, token, 0) };
        }
        let token = loop {
            let t = rand::random::<u64>() as usize;
            if t != 0 {
                break t;
            }
        };
        let state = State { line, modules, answered: false, as_text: false, locked: false, ending: false, token, on_end: Some(on_end) };
        let (tx, rx) = mpsc::channel::<Result<isize, String>>();
        // Set when `open` stops waiting. The window checks it, shows and hands over its handle
        // all under this lock, so either it sees the flag (never shown) or its handle is in
        // the channel by the time `open` sets it (then `open` closes it).
        let abandoned = Arc::new(Mutex::new(false));
        let gave_up = abandoned.clone();
        std::thread::spawn(move || {
            before();
            #[cfg(test)]
            if let Err(e) = crate::native_allow::test_may_open() {
                drop(state);
                let _ = tx.send(Err(e));
                return;
            }
            run(state, expires, tx, &abandoned);
        });
        let hwnd = match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(r) => r?,
            Err(_) => {
                let mut g = gave_up.lock().unwrap_or_else(|e| e.into_inner());
                *g = true;
                // Handed over just as the wait ran out: that window shows a dead code.
                if let Ok(Ok(h)) = rx.try_recv() {
                    // SAFETY: our own window, closed with its own token.
                    unsafe { PostMessageW(h as HWND, MSG_CLOSE, token, 0) };
                }
                #[cfg(test)]
                std::thread::sleep(Duration::from_millis(trace::GIVE_UP_DELAY_MS.load(Ordering::SeqCst)));
                return Err(CANT_HIDE.into());
            }
        };
        *LIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some((id, hwnd, token));
        Ok(hwnd)
    }

    fn run(state: State, expires: i64, tx: mpsc::Sender<Result<isize, String>>, abandoned: &Mutex<bool>) {
        let class = wide("OrchestratorQrWindow");
        // SAFETY: windows created and destroyed on this thread; the loop ends at WM_QUIT.
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: GetStockObject(WHITE_BRUSH) as HBRUSH,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
            let title = wide(TITLE);
            // Created hidden: no WS_VISIBLE until the exclusion is read back.
            let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                CW_USEDEFAULT, CW_USEDEFAULT, 400, 500, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
            if hwnd.is_null() {
                drop(state);
                let _ = tx.send(Err(CANT_HIDE.into()));
                return;
            }
            #[cfg(test)]
            trace::step(hwnd as isize, "created", IsWindowVisible(hwnd) != 0);
            STATE.with(|s| *s.borrow_mut() = Some(state));
            let excluded = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0 && affinity_ok(hwnd);
            if !excluded {
                // Never shown: the state (and its line) goes with the window, and the App
                // drops the offer from this error, not from on_end.
                STATE.with(|s| s.borrow_mut().as_mut().map(|s| s.on_end.take()));
                DestroyWindow(hwnd);
                let _ = tx.send(Err(CANT_HIDE.into()));
                return;
            }
            #[cfg(test)]
            trace::step(hwnd as isize, "excluded", IsWindowVisible(hwnd) != 0);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let font = GetStockObject(DEFAULT_GUI_FONT);
            let btn = wide("BUTTON");
            for (id, text, x, w) in [(ID_TEXT, "Show the code as text", 16, 180), (ID_CANCEL, "Cancel", rc.right - 116, 100)] {
                let t = wide(text);
                let b = CreateWindowExW(0, btn.as_ptr(), t.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
                    x, rc.bottom - 46, w, 30, hwnd, id as HMENU, inst, std::ptr::null());
                SendMessageW(b, WM_SETFONT, font as WPARAM, 1);
            }
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
            // A second past the 10 minutes, so the App sees the time is up (`expired`).
            let ms = ((expires - crate::store::now() as i64).max(0) * 1000 + 1000).min(u32::MAX as i64) as u32;
            SetTimer(hwnd, TIMER_EXPIRE, ms, None);
            #[cfg(test)]
            std::thread::sleep(Duration::from_millis(trace::SHOW_DELAY_MS.load(Ordering::SeqCst)));
            {
                let g = abandoned.lock().unwrap_or_else(|e| e.into_inner());
                // `open` gave up waiting (the App has dropped the offer): never shown.
                if *g {
                    drop(g);
                    STATE.with(|s| s.borrow_mut().as_mut().map(|s| s.on_end.take()));
                    DestroyWindow(hwnd);
                    return;
                }
                ShowWindow(hwnd, SW_SHOWNORMAL);
                #[cfg(test)]
                trace::step(hwnd as isize, "shown", IsWindowVisible(hwnd) != 0);
                #[cfg(test)]
                std::thread::sleep(Duration::from_millis(trace::HANDOFF_DELAY_MS.load(Ordering::SeqCst)));
                if tx.send(Ok(hwnd as isize)).is_err() {
                    drop(g);
                    STATE.with(|s| s.borrow_mut().as_mut().map(|s| s.on_end.take()));
                    DestroyWindow(hwnd);
                    return;
                }
            }
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }

    /// End the pairing from the window: close it; `WM_DESTROY` tells the App (once).
    unsafe fn end(hwnd: HWND) {
        // SAFETY: our window, on its own thread.
        unsafe { DestroyWindow(hwnd) };
    }

    /// Does wParam carry this window's token?
    fn ours(wp: WPARAM) -> bool {
        STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.token == wp))
    }

    unsafe fn text(hdc: HDC, rc: &RECT, s: &str) {
        let mut r = *rc;
        let mut w: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: a DC being painted, a local buffer and rectangle.
        unsafe { DrawTextW(hdc, w.as_mut_ptr(), w.len() as i32, &mut r, DT_CENTER | DT_WORDBREAK) };
    }

    /// One paint: blank first, then only what `decide` allows.
    unsafe fn paint(hwnd: HWND, hdc: HDC) {
        // SAFETY: our window and the DC from BeginPaint.
        unsafe {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            FillRect(hdc, &rc, GetStockObject(WHITE_BRUSH) as HBRUSH);
            SelectObject(hdc, GetStockObject(DEFAULT_GUI_FONT));
            SetBkMode(hdc, TRANSPARENT as _);
            let ok = affinity_ok(hwnd);
            let iconic = IsIconic(hwnd) != 0;
            let msg = RECT { left: 16, top: 16, right: rc.right - 16, bottom: 72 };
            let painted = STATE.with(|s| {
                let mut s = s.borrow_mut();
                let Some(st) = s.as_mut() else { return Painted::Blank };
                let p = decide(ok, st.answered, iconic, st.locked, st.as_text);
                match p {
                    Painted::Blank => {
                        text(hdc, &msg, CANT_HIDE);
                        st.wipe();
                        if !st.ending {
                            st.ending = true;
                            PostMessageW(hwnd, MSG_END, 0, 0);
                        }
                    }
                    Painted::Answered => text(hdc, &msg, ANSWERED),
                    Painted::Hidden => text(hdc, &msg, RESTORE),
                    Painted::Text => {
                        text(hdc, &msg, AS_TEXT);
                        let code = manual_code(st.line.rsplit(':').next().unwrap_or(""));
                        let big = RECT { left: 16, top: 120, right: rc.right - 16, bottom: 200 };
                        text(hdc, &big, &code);
                    }
                    Painted::Code => {
                        text(hdc, &msg, SCAN);
                        let (w, dark) = (st.modules.0, &st.modules.1);
                        let n = (w + 8) as i32;
                        let side = (rc.right - 32).min(rc.bottom - 72 - 60);
                        let m = (side / n).max(1);
                        let x0 = (rc.right - m * n) / 2 + 4 * m;
                        let y0 = 72 + 4 * m;
                        let black = GetStockObject(BLACK_BRUSH) as HBRUSH;
                        for (i, d) in dark.iter().enumerate() {
                            if *d {
                                let (r, c) = ((i / w) as i32, (i % w) as i32);
                                let cell = RECT { left: x0 + c * m, top: y0 + r * m, right: x0 + (c + 1) * m, bottom: y0 + (r + 1) * m };
                                FillRect(hdc, &cell, black);
                            }
                        }
                    }
                }
                p
            });
            #[cfg(test)]
            trace::PAINTS.lock().unwrap_or_else(|e| e.into_inner()).push((hwnd as isize, painted));
            let _ = painted;
        }
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: called by the system for our window, on its thread.
        unsafe {
            match msg {
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    paint(hwnd, hdc);
                    EndPaint(hwnd, &ps);
                    0
                }
                // What PrintWindow without PW_RENDERFULLCONTENT sends: blank, never the code.
                WM_PRINT | WM_PRINTCLIENT => {
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    FillRect(wp as HDC, &rc, GetStockObject(WHITE_BRUSH) as HBRUSH);
                    0
                }
                WM_ERASEBKGND => 1,
                // The title is set at creation; nothing changes it after.
                WM_SETTEXT => 0,
                WM_SIZE => {
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                    0
                }
                WM_WTSSESSION_CHANGE => {
                    let locked = match wp {
                        WTS_SESSION_LOCK => Some(true),
                        WTS_SESSION_UNLOCK => Some(false),
                        _ => None,
                    };
                    if let Some(l) = locked {
                        STATE.with(|s| s.borrow_mut().as_mut().map(|s| s.locked = l));
                        InvalidateRect(hwnd, std::ptr::null(), 1);
                    }
                    0
                }
                WM_COMMAND => {
                    match wp & 0xffff {
                        ID_CANCEL => end(hwnd),
                        ID_TEXT => {
                            STATE.with(|s| s.borrow_mut().as_mut().map(|s| s.as_text = !s.as_text));
                            InvalidateRect(hwnd, std::ptr::null(), 1);
                        }
                        _ => {}
                    }
                    0
                }
                WM_CLOSE | MSG_END => {
                    end(hwnd);
                    0
                }
                WM_TIMER if wp == TIMER_EXPIRE => {
                    end(hwnd);
                    0
                }
                // Another process's copy (no token) does nothing.
                MSG_ANSWERED | MSG_CLOSE if !ours(wp) => 0,
                // A device answered: never the code again, and this window forgets it.
                MSG_ANSWERED => {
                    STATE.with(|s| {
                        if let Some(st) = s.borrow_mut().as_mut() {
                            st.answered = true;
                            st.wipe();
                        }
                    });
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                    0
                }
                // The pairing ended in the App: close without telling it again.
                MSG_CLOSE => {
                    STATE.with(|s| s.borrow_mut().as_mut().map(|s| s.on_end.take()));
                    DestroyWindow(hwnd);
                    0
                }
                // However the window goes, the pairing ends with it (fail closed), unless the
                // App closed it (it already knows).
                WM_DESTROY => {
                    KillTimer(hwnd, TIMER_EXPIRE);
                    WTSUnRegisterSessionNotification(hwnd);
                    let cb = STATE.with(|s| s.borrow_mut().take()).and_then(|mut st| st.on_end.take());
                    {
                        let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
                        if live.is_some_and(|(_, h, _)| h == hwnd as isize) {
                            *live = None;
                        }
                    }
                    PostQuitMessage(0);
                    if let Some(cb) = cb {
                        cb();
                    }
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    /// Test builds: what happened to each window, so tests can check the order and what was
    /// painted without screenshots.
    #[cfg(test)]
    pub(crate) mod trace {
        use super::Painted;
        use std::sync::atomic::AtomicBool;
        use std::sync::Mutex;
        /// (window, step, visible at that step).
        pub static STEPS: Mutex<Vec<(isize, &'static str, bool)>> = Mutex::new(vec![]);
        pub static PAINTS: Mutex<Vec<(isize, Painted)>> = Mutex::new(vec![]);
        /// Delays that widen the hand-off race (rereview-073b-q LOW 2): `open` after it gave
        /// up and looked for a late handle (before it drops the channel), the window before it
        /// checks whether `open` gave up, and between that check and handing over its handle.
        pub static GIVE_UP_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        pub static SHOW_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        pub static HANDOFF_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        /// Make the next affinity read-back (`affinity_ok`) fail.
        pub static FAIL_AFFINITY: AtomicBool = AtomicBool::new(false);
        pub fn step(h: isize, what: &'static str, visible: bool) {
            STEPS.lock().unwrap_or_else(|e| e.into_inner()).push((h, what, visible));
        }
        pub fn paints(h: isize) -> Vec<Painted> {
            PAINTS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(w, _)| *w == h).map(|(_, p)| *p).collect()
        }
    }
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
    /// Windows open now, by pairing id. Like the real window, a `close` that comes while the
    /// window is still opening finds nothing to close.
    pub static OPEN: Mutex<Vec<u64>> = Mutex::new(vec![]);
    /// What runs while the window for an install id is opening.
    pub type Hook = Option<(String, Box<dyn Fn() + Send>)>;
    /// Run while the window for this install id is opening (once).
    pub static DURING_OPEN: Mutex<Hook> = Mutex::new(None);
    /// Opens in flight, by install id; and the install ids that ever had two at once.
    pub static IN_FLIGHT: Mutex<Vec<String>> = Mutex::new(vec![]);
    pub static OVERLAPPED: Mutex<Vec<String>> = Mutex::new(vec![]);

    pub fn note(what: &'static str, id: u64) {
        CALLS.lock().unwrap().push((what, id));
        if what == "close" {
            OPEN.lock().unwrap().retain(|i| *i != id);
        }
    }

    pub fn is_open(id: u64) -> bool {
        OPEN.lock().unwrap().contains(&id)
    }

    pub fn open(id: u64, line: String, _expires: i64, _on_end: super::OnEnd) -> Result<(), String> {
        note("open", id);
        if FAIL.lock().unwrap().iter().any(|i| line.contains(i.as_str())) {
            return Err(super::CANT_HIDE.into());
        }
        let install = line.split(':').nth(2).unwrap_or("").to_string();
        {
            let mut f = IN_FLIGHT.lock().unwrap();
            if f.contains(&install) {
                OVERLAPPED.lock().unwrap().push(install.clone());
            }
            f.push(install.clone());
        }
        let hook = {
            let mut h = DURING_OPEN.lock().unwrap();
            if h.as_ref().is_some_and(|(i, _)| line.contains(i.as_str())) { h.take() } else { None }
        };
        if let Some((_, f)) = hook {
            f();
        }
        {
            let mut f = IN_FLIGHT.lock().unwrap();
            if let Some(i) = f.iter().position(|x| *x == install) {
                f.remove(i);
            }
        }
        OPEN.lock().unwrap().push(id);
        LINES.lock().unwrap().push((id, line));
        Ok(())
    }

    /// The calls for pairing `id`.
    pub fn calls(id: u64) -> Vec<&'static str> {
        CALLS.lock().unwrap().iter().filter(|(_, i)| *i == id).map(|(w, _)| *w).collect()
    }
}

#[cfg(test)]
mod tests;
