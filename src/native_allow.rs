//! The native Allow dialog for pairing a client with `decide` (docs/api-design.md §1.3 step
//! 5, §1.8). It's the whole guarantee behind phone decisions, so it trusts nothing another
//! process on this desktop can change (focus, enabled, position, window text):
//!
//! - The user **types the fingerprint their phone shows** into the dialog's entry. The
//!   dialog never shows the expected fingerprint, so it can't be copied off the screen, and
//!   an overlay can't fake a match.
//! - The entry is its own window class, not an EDIT (no `WM_SETTEXT`, `WM_PASTE`,
//!   `EM_REPLACESEL` or UIA Value pattern fills it). What's typed is kept in this process,
//!   never in a window's text, and a character is added only from a `WM_KEYDOWN` for which
//!   `GetCurrentInputMessageSource` reports `IMO_HARDWARE`. `WM_CHAR`, `WM_IME_CHAR`,
//!   `WM_UNICHAR`, `WM_SETTEXT`, `WM_PASTE` and `EM_REPLACESEL` are dropped. SendInput
//!   (`IMO_INJECTED`) and messages a program sends or posts (`IMO_UNAVAILABLE`,
//!   `IMO_SYSTEM`) never type anything.
//! - Allow (an ordinary button; Enter does the same) only *submits*. Whoever presses it,
//!   enrolment goes ahead only if the typed text matches the bundle's fingerprint, compared
//!   in constant time. Pressing Allow, enabling or moving windows, or moving focus gets an
//!   attacker nothing.
//!
//! The only way to get a `HardwareAllow` is that match; `client_enroll_confirm` won't grant
//! `decide` without one for that exact fingerprint.

/// Proof that the user typed this fingerprint with hardware keys in the native dialog.
/// Only this file builds one (a test checks).
#[derive(Debug)]
pub struct HardwareAllow {
    fingerprint: String,
}

impl HardwareAllow {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Tests stand in for the user's typing (they can't make hardware input).
    #[cfg(test)]
    pub fn for_test(fingerprint: &str) -> HardwareAllow {
        HardwareAllow { fingerprint: fingerprint.into() }
    }
}

/// What the dialog shows: the client's name and the workspaces it would decide in. The
/// fingerprint is only matched, never shown.
pub struct Ask {
    pub name: String,
    pub fingerprint: String,
    pub workspaces: String,
}

/// The windows a test drives (raw HWNDs as integers, so they cross threads).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Handles {
    pub dialog: isize,
    pub entry: isize,
    pub allow: isize,
    pub cancel: isize,
}

/// A fingerprint is 10 Crockford characters (`XXXXX-XXXXX`).
const FP_LEN: usize = 10;

/// Crockford base32 as typed: any case, `O` is 0, `I` and `L` are 1, dashes and spaces
/// don't count.
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            u => u,
        })
        .collect()
}

/// Does the typed text match the bundle's fingerprint? Constant time over equal lengths.
pub(crate) fn typed_matches(typed: &str, expected: &str) -> bool {
    let e = normalize(expected);
    e.len() == FP_LEN && crate::api::auth::ct_eq(normalize(typed).as_bytes(), e.as_bytes())
}

/// What a key types: digits (top row and numpad) and letters. Keys, not characters, so no
/// dead key or IME produces anything.
fn key_char(vk: u16) -> Option<char> {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => Some(vk as u8 as char),
        0x60..=0x69 => Some((b'0' + (vk - 0x60) as u8) as char), // VK_NUMPAD0..9
        _ => None,
    }
}

/// One key on the entry: only a hardware key types or erases anything.
pub(crate) fn entry_key(typed: &mut String, vk: u16, hardware: bool) {
    const VK_BACK: u16 = 0x08;
    if !hardware {
        return;
    }
    if vk == VK_BACK {
        typed.pop();
    } else if let Some(c) = key_char(vk) {
        if typed.len() < FP_LEN {
            typed.push(c);
        }
    }
}

/// How the entry shows what's typed: `ABCDE-FG___`.
fn shown(typed: &str) -> String {
    let mut s: String = typed.chars().chain(std::iter::repeat('_')).take(FP_LEN).collect();
    s.insert(5, '-');
    s
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::Input::{GetCurrentInputMessageSource, IMO_HARDWARE, INPUT_MESSAGE_SOURCE};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const ID_ALLOW: isize = 1; // IDOK: Enter (the default button) submits too
    const ID_CANCEL: isize = 2; // IDCANCEL
    const ID_ENTRY: isize = 103;
    const TIMER_EXPIRE: usize = 2;
    /// The dialog closes by itself after 10 minutes (the pairing challenge's life).
    const EXPIRE_MS: u32 = 10 * 60 * 1000;
    const EM_REPLACESEL: u32 = 0x00C2;

    /// One dialog at a time.
    static OPEN: AtomicBool = AtomicBool::new(false);
    /// Set when a submit matched.
    static ALLOWED: AtomicBool = AtomicBool::new(false);
    /// What hardware keys typed, and the fingerprint to match (never shown).
    static TYPED: Mutex<String> = Mutex::new(String::new());
    static EXPECTED: Mutex<String> = Mutex::new(String::new());
    static STATUS: AtomicIsize = AtomicIsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn typed() -> std::sync::MutexGuard<'static, String> {
        TYPED.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many characters are typed now (tests check nothing got in).
    #[cfg(test)]
    pub(super) fn typed_len() -> usize {
        typed().len()
    }

    /// The allowlist: only a source the system reports, and reports as hardware. Injected
    /// (SendInput), system and unavailable (sent or posted by a program) are all refused.
    pub(super) fn accepts(known: bool, origin: i32) -> bool {
        known && origin == IMO_HARDWARE
    }

    /// Was the message being processed real hardware input?
    fn hardware() -> bool {
        let mut src = INPUT_MESSAGE_SOURCE { deviceType: 0, originId: 0 };
        // SAFETY: a plain out-parameter.
        let ok = unsafe { GetCurrentInputMessageSource(&mut src) } != 0;
        accepts(ok, src.originId)
    }

    /// Allow or Enter, from anyone: enrol only if the typed text matches.
    fn submit(dlg: HWND) {
        let ok = typed_matches(&typed(), &EXPECTED.lock().unwrap_or_else(|e| e.into_inner()));
        // SAFETY: our own windows, on this thread.
        unsafe {
            if ok {
                ALLOWED.store(true, Ordering::SeqCst);
                DestroyWindow(dlg);
            } else {
                let t = wide("That isn't this pairing's fingerprint. Type the one your phone shows.");
                SetWindowTextW(STATUS.load(Ordering::SeqCst) as HWND, t.as_ptr());
            }
        }
    }

    /// The entry's window procedure: the only place anything is typed.
    unsafe extern "system" fn entry_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_KEYDOWN => {
                entry_key(&mut typed(), wp as u16, hardware());
                InvalidateRect(hwnd, std::ptr::null(), 1);
                0
            }
            // Characters, pasted or set text never type anything (keys only, above).
            WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_IME_CHAR | WM_IME_COMPOSITION | WM_SETTEXT | WM_PASTE | EM_REPLACESEL => 0,
            WM_UNICHAR => (wp == UNICODE_NOCHAR as usize) as LRESULT,
            // Letters come here; Tab, Enter and Escape stay the dialog's.
            WM_GETDLGCODE => DLGC_WANTCHARS as LRESULT,
            WM_LBUTTONDOWN => {
                SetFocus(hwnd);
                0
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                InvalidateRect(hwnd, std::ptr::null(), 1);
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut r);
                FillRect(dc, &r, GetSysColorBrush(COLOR_WINDOW));
                FrameRect(dc, &r, GetSysColorBrush(COLOR_WINDOWFRAME));
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, GetSysColor(COLOR_WINDOWTEXT));
                let old = SelectObject(dc, GetStockObject(ANSI_FIXED_FONT));
                let mut t = wide(&shown(&typed()));
                DrawTextW(dc, t.as_mut_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(dc, old);
                if GetFocus() == hwnd {
                    let mut f = RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 };
                    DrawFocusRect(dc, &mut f);
                }
                EndPaint(hwnd, &ps);
                0
            }
            // WM_GETOBJECT gets the default client object: no Value pattern, no value.
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_COMMAND => {
                match (wp & 0xffff) as isize {
                    ID_ALLOW => submit(hwnd),
                    ID_CANCEL => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_TIMER => {
                if wp == TIMER_EXPIRE {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_CTLCOLORSTATIC => GetSysColorBrush(COLOR_WINDOW) as LRESULT,
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    fn register(name: &[u16], proc_: WNDPROC, cursor: windows_sys::core::PCWSTR) {
        // SAFETY: plain Win32 class registration; a second registration just fails.
        unsafe {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: proc_,
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: GetModuleHandleW(std::ptr::null()),
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), cursor),
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszMenuName: std::ptr::null(),
                lpszClassName: name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
        }
    }

    /// Under test, the dialog opens only when ORCH_UI_TESTS=hidden and this thread is on a
    /// desktop that isn't the input desktop (a hidden one made for the test). It's the
    /// first thing `ask` does, so no test can show the dialog on the user's screen.
    #[cfg(test)]
    pub(super) fn test_may_open() -> Result<(), String> {
        test_may_open_with(std::env::var("ORCH_UI_TESTS").ok().as_deref())
    }

    #[cfg(test)]
    pub(super) fn test_may_open_with(opt_in: Option<&str>) -> Result<(), String> {
        ui_tests_on(opt_in)?;
        off_input_desktop()
    }

    #[cfg(test)]
    pub(super) fn ui_tests_on(v: Option<&str>) -> Result<(), String> {
        if v == Some("hidden") { Ok(()) } else { Err("UI tests need ORCH_UI_TESTS=hidden (and run on a hidden desktop)".into()) }
    }

    /// Is this thread's desktop a different one from the input desktop? Unknown is no.
    #[cfg(test)]
    pub(super) fn off_input_desktop() -> Result<(), String> {
        use windows_sys::Win32::System::StationsAndDesktops::*;
        fn name(h: HDESK) -> Option<String> {
            let mut buf = [0u16; 256];
            let mut need = 0u32;
            // SAFETY: a desktop handle and a buffer of the stated size.
            let ok = unsafe { GetUserObjectInformationW(h as _, UOI_NAME, buf.as_mut_ptr().cast(), (buf.len() * 2) as u32, &mut need) } != 0;
            ok.then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]))
        }
        // SAFETY: this thread's desktop (not to be closed), and the input desktop (closed).
        let mine = name(unsafe { GetThreadDesktop(windows_sys::Win32::System::Threading::GetCurrentThreadId()) });
        let input = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
        let theirs = if input.is_null() { None } else { name(input) };
        if !input.is_null() {
            unsafe { CloseDesktop(input) };
        }
        match (mine, theirs) {
            (Some(m), Some(t)) if !m.eq_ignore_ascii_case(&t) => Ok(()),
            (m, t) => Err(format!("refusing to open the Allow dialog: this thread's desktop {m:?} is (or may be) the input desktop {t:?}")),
        }
    }

    /// Show the dialog and wait (on this thread, which runs its own message loop). Returns
    /// a `HardwareAllow` only if hardware keys typed this fingerprint and it was submitted.
    /// `on_open` gets the windows (tests drive them from another thread or process).
    pub fn ask(a: &Ask, on_open: impl FnOnce(Handles)) -> Option<HardwareAllow> {
        #[cfg(test)]
        if let Err(e) = test_may_open() {
            panic!("{e}");
        }
        if OPEN.swap(true, Ordering::SeqCst) {
            return None;
        }
        ALLOWED.store(false, Ordering::SeqCst);
        typed().clear();
        *EXPECTED.lock().unwrap_or_else(|e| e.into_inner()) = a.fingerprint.clone();
        let dlg_class = wide("OrchestratorAllowDialog");
        let entry_class = wide("OrchestratorFingerprintEntry");
        register(&dlg_class, Some(dialog_proc), IDC_ARROW);
        register(&entry_class, Some(entry_proc), IDC_IBEAM);
        let text = format!(
            "Allow \"{}\" to approve, reject and resume things in: {}?\r\n\r\nType the fingerprint your phone shows (10 characters, like ABCDE-12345), then press Allow. Type only what your phone shows. If you didn't start this pairing, press Cancel.",
            a.name, a.workspaces
        );
        // SAFETY: windows created and destroyed on this thread; the loop ends at WM_QUIT.
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let (w, h) = (470, 290);
            let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
            let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
            let title = wide("Orchestrator: allow phone decisions?");
            let dlg = CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT, dlg_class.as_ptr(), title.as_ptr(),
                WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE, x, y, w, h, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
            if dlg.is_null() {
                OPEN.store(false, Ordering::SeqCst);
                return None;
            }
            let font = GetStockObject(DEFAULT_GUI_FONT);
            let st_class = wide("STATIC");
            let t = wide(&text);
            let label = CreateWindowExW(0, st_class.as_ptr(), t.as_ptr(), WS_CHILD | WS_VISIBLE, 16, 14, w - 40, 96, dlg, std::ptr::null_mut(), inst, std::ptr::null());
            SendMessageW(label, WM_SETFONT, font as WPARAM, 1);
            let empty = wide("");
            let entry = CreateWindowExW(0, entry_class.as_ptr(), empty.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                16, 116, 200, 30, dlg, ID_ENTRY as HMENU, inst, std::ptr::null());
            let status = CreateWindowExW(0, st_class.as_ptr(), empty.as_ptr(), WS_CHILD | WS_VISIBLE, 16, 154, w - 40, 36, dlg, std::ptr::null_mut(), inst, std::ptr::null());
            SendMessageW(status, WM_SETFONT, font as WPARAM, 1);
            STATUS.store(status as isize, Ordering::SeqCst);
            let btn = wide("BUTTON");
            let cancel_t = wide("Cancel");
            let cancel = CreateWindowExW(0, btn.as_ptr(), cancel_t.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                w - 220, h - 84, 90, 30, dlg, ID_CANCEL as HMENU, inst, std::ptr::null());
            SendMessageW(cancel, WM_SETFONT, font as WPARAM, 1);
            let allow_t = wide("Allow");
            let allow = CreateWindowExW(0, btn.as_ptr(), allow_t.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                w - 120, h - 84, 90, 30, dlg, ID_ALLOW as HMENU, inst, std::ptr::null());
            SendMessageW(allow, WM_SETFONT, font as WPARAM, 1);
            SendMessageW(dlg, DM_SETDEFID, ID_ALLOW as WPARAM, 0);
            SetTimer(dlg, TIMER_EXPIRE, EXPIRE_MS, None);
            SetForegroundWindow(dlg);
            SetFocus(entry);
            on_open(Handles { dialog: dlg as isize, entry: entry as isize, allow: allow as isize, cancel: cancel as isize });
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
                if IsDialogMessageW(dlg, &m) == 0 {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
        }
        STATUS.store(0, Ordering::SeqCst);
        let ok = ALLOWED.swap(false, Ordering::SeqCst);
        typed().clear();
        EXPECTED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        OPEN.store(false, Ordering::SeqCst);
        ok.then(|| HardwareAllow { fingerprint: a.fingerprint.clone() })
    }
}

#[cfg(windows)]
pub use imp::ask;

#[cfg(not(windows))]
pub fn ask(_a: &Ask, _on_open: impl FnOnce(Handles)) -> Option<HardwareAllow> {
    None
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn typed_fingerprint_must_match_exactly() {
        assert!(typed_matches("1V9TD-AWNFZ", "1V9TD-AWNFZ"));
        assert!(typed_matches("1v9tdawnfz", "1V9TD-AWNFZ"), "case and the dash don't matter");
        assert!(typed_matches("IV9TD-AWNFZ", "1V9TD-AWNFZ"), "Crockford: I is 1");
        assert!(!typed_matches("1V9TD-AWNFY", "1V9TD-AWNFZ"), "one character off");
        assert!(!typed_matches("2V9TD-AWNFZ", "1V9TD-AWNFZ"), "the first character off");
        assert!(!typed_matches("1V9TD-AWNF", "1V9TD-AWNFZ"), "too short");
        assert!(!typed_matches("1V9TD-AWNFZZ", "1V9TD-AWNFZ"), "too long");
        assert!(!typed_matches("", ""), "an empty fingerprint never matches");
        assert!(!typed_matches("", "1V9TD-AWNFZ"));
    }

    #[test]
    fn only_hardware_keys_type() {
        let mut t = String::new();
        for vk in "1V9TDAWNFZ".bytes() {
            entry_key(&mut t, vk as u16, false);
        }
        assert_eq!(t, "", "non-hardware keys typed something");
        for vk in "1V9TDAWNFZ".bytes() {
            entry_key(&mut t, vk as u16, true);
        }
        assert_eq!(t, "1V9TDAWNFZ");
        entry_key(&mut t, 0x41, true);
        assert_eq!(t.len(), 10, "capped at 10");
        entry_key(&mut t, 0x08, false);
        assert_eq!(t.len(), 10, "a non-hardware Backspace erases nothing");
        entry_key(&mut t, 0x08, true);
        assert_eq!(t, "1V9TDAWNF");
        entry_key(&mut t, 0x60 + 7, true);
        assert_eq!(t, "1V9TDAWNF7", "numpad digits");
        entry_key(&mut t, 0xBD, true); // VK_OEM_MINUS: the dash is shown, not typed
        assert_eq!(t, "1V9TDAWNF7");
        assert_eq!(shown("1V9"), "1V9__-_____");
    }
}

#[cfg(all(test, windows))]
mod tests;
