//! The native Allow dialog for pairing a client with `decide` (docs/api-design.md §1.3 step
//! 5, X1). It's the whole guarantee behind phone decisions (§1.8), so it's an allowlist:
//!
//! - Allow is its own window class (not a BUTTON), so there's no button proxy: no UIA
//!   Invoke pattern, no LegacyIAccessible default action, and `BM_CLICK` means nothing to
//!   it. `WM_GETOBJECT` gets the default client object, which has no action.
//! - It acts only inside its own `WM_LBUTTONUP` after a `WM_LBUTTONDOWN` on itself, or a
//!   `WM_KEYUP` of Space or Enter after the matching `WM_KEYDOWN` while focused, and only
//!   when `GetCurrentInputMessageSource` says `IMO_HARDWARE` for both the down and the up.
//!   `IMO_INJECTED` (SendInput), `IMO_SYSTEM` and `IMO_UNAVAILABLE` (a message sent or
//!   posted by another process) are all refused, and reset the press.
//! - The dialog never acts on `WM_COMMAND`/`BN_CLICKED` from Allow (only Cancel's closes
//!   it). Focus starts on Cancel, so Enter on open does nothing but cancel, and Allow stays
//!   disabled for its first 1.5 s.
//!
//! The only way to get a `HardwareAllow` is a hardware press here; `client_enroll_confirm`
//! won't grant `decide` without one for that exact fingerprint.

/// Proof that the user pressed Allow with real hardware input, for one fingerprint. Only
/// this file builds one (a test checks).
#[derive(Debug)]
pub struct HardwareAllow {
    fingerprint: String,
}

impl HardwareAllow {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Tests stand in for the user's hardware press (they can't make one).
    #[cfg(test)]
    pub fn for_test(fingerprint: &str) -> HardwareAllow {
        HardwareAllow { fingerprint: fingerprint.into() }
    }
}

/// How long Allow stays disabled after the dialog opens.
pub const ALLOW_DELAY_MS: u32 = 1500;

/// What the dialog shows.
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
    pub allow: isize,
    pub cancel: isize,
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

    const ID_ALLOW: isize = 101;
    const ID_CANCEL: isize = 2; // IDCANCEL
    const TIMER_ENABLE: usize = 1;
    const TIMER_EXPIRE: usize = 2;
    /// The dialog closes by itself after 10 minutes (the pairing challenge's life).
    const EXPIRE_MS: u32 = 10 * 60 * 1000;

    /// One dialog at a time.
    static OPEN: AtomicBool = AtomicBool::new(false);
    /// Set by a hardware press on Allow.
    static ALLOWED: AtomicBool = AtomicBool::new(false);
    static ALLOW_HWND: AtomicIsize = AtomicIsize::new(0);
    /// The press in progress: 0 none, 1 mouse down, 2 key down (Space), 3 key down (Enter).
    static PRESS: Mutex<u8> = Mutex::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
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

    fn act(hwnd: HWND) {
        ALLOWED.store(true, Ordering::SeqCst);
        // SAFETY: our own top-level window.
        unsafe {
            let top = GetAncestor(hwnd, GA_ROOT);
            DestroyWindow(top);
        }
    }

    /// The Allow control's window procedure: every press is checked here, and only here.
    unsafe extern "system" fn allow_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_LBUTTONDOWN => {
                *PRESS.lock().unwrap() = if hardware() { 1 } else { 0 };
                if hardware() {
                    SetFocus(hwnd);
                    SetCapture(hwnd);
                }
                0
            }
            WM_LBUTTONUP => {
                let was = std::mem::take(&mut *PRESS.lock().unwrap());
                ReleaseCapture();
                if was == 1 && hardware() {
                    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    GetClientRect(hwnd, &mut r);
                    let (x, y) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
                    if x >= r.left && x < r.right && y >= r.top && y < r.bottom && IsWindowEnabled(hwnd) != 0 {
                        act(hwnd);
                    }
                }
                0
            }
            WM_KEYDOWN => {
                let k = wp as u16;
                let want = if k == VK_SPACE { 2 } else if k == VK_RETURN { 3 } else { 0 };
                if want != 0 {
                    // Auto-repeat (bit 30) is not a new press.
                    let repeat = (lp >> 30) & 1 == 1;
                    if !repeat {
                        *PRESS.lock().unwrap() = if hardware() { want } else { 0 };
                    }
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_KEYUP => {
                let k = wp as u16;
                let want = if k == VK_SPACE { 2 } else if k == VK_RETURN { 3 } else { 0 };
                if want != 0 {
                    let was = std::mem::take(&mut *PRESS.lock().unwrap());
                    if was == want && hardware() && GetFocus() == hwnd && IsWindowEnabled(hwnd) != 0 {
                        act(hwnd);
                    }
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            // Space and Enter come here, not to IsDialogMessage's default button.
            WM_GETDLGCODE => (DLGC_WANTALLKEYS | DLGC_WANTCHARS) as LRESULT,
            WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
                *PRESS.lock().unwrap() = 0;
                InvalidateRect(hwnd, std::ptr::null(), 1);
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut r);
                let enabled = IsWindowEnabled(hwnd) != 0;
                FillRect(dc, &r, GetSysColorBrush(if enabled { COLOR_HIGHLIGHT } else { COLOR_BTNFACE }));
                FrameRect(dc, &r, GetSysColorBrush(COLOR_WINDOWFRAME));
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, GetSysColor(if enabled { COLOR_HIGHLIGHTTEXT } else { COLOR_GRAYTEXT }));
                let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
                let mut t = wide("Allow");
                DrawTextW(dc, t.as_mut_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(dc, old);
                if GetFocus() == hwnd {
                    let mut f = RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 };
                    DrawFocusRect(dc, &mut f);
                }
                EndPaint(hwnd, &ps);
                0
            }
            // No BM_CLICK, no BN_CLICKED: they mean nothing here. WM_GETOBJECT gets the
            // default client object (role client, no default action, no Invoke).
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_COMMAND => {
                // Only Cancel's click closes it. Nothing from Allow (or IDOK, Enter's
                // default) is ever acted on.
                let id = (wp & 0xffff) as isize;
                let from = lp as HWND;
                if id == ID_CANCEL && (from.is_null() || GetDlgCtrlID(from) as isize == ID_CANCEL) {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_TIMER => {
                if wp == TIMER_ENABLE {
                    KillTimer(hwnd, TIMER_ENABLE);
                    EnableWindow(ALLOW_HWND.load(Ordering::SeqCst) as HWND, 1);
                } else if wp == TIMER_EXPIRE {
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

    fn register(name: &[u16], proc_: WNDPROC, bg: i32) {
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
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: GetSysColorBrush(bg),
                lpszMenuName: std::ptr::null(),
                lpszClassName: name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
        }
    }

    /// Show the dialog and wait (on this thread, which runs its own message loop). Returns
    /// a `HardwareAllow` only for a hardware press on Allow. `on_open` gets the windows
    /// (tests drive them from another thread or process).
    pub fn ask(a: &Ask, on_open: impl FnOnce(Handles)) -> Option<HardwareAllow> {
        if OPEN.swap(true, Ordering::SeqCst) {
            return None;
        }
        ALLOWED.store(false, Ordering::SeqCst);
        *PRESS.lock().unwrap() = 0;
        let dlg_class = wide("OrchestratorAllowDialog");
        let allow_class = wide("OrchestratorAllowControl");
        register(&dlg_class, Some(dialog_proc), COLOR_WINDOW);
        register(&allow_class, Some(allow_proc), COLOR_BTNFACE);
        let text = format!(
            "Allow \"{}\" to approve, reject and resume things in: {}?\r\n\r\nFingerprint: {}\r\n\r\nPress Allow only if this matches the fingerprint on your phone, and you started this pairing.",
            a.name, a.workspaces, a.fingerprint
        );
        // SAFETY: windows created and destroyed on this thread; the loop ends at WM_QUIT.
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let (w, h) = (460, 250);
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
            let label = CreateWindowExW(0, st_class.as_ptr(), t.as_ptr(), WS_CHILD | WS_VISIBLE, 16, 14, w - 40, 130, dlg, std::ptr::null_mut(), inst, std::ptr::null());
            SendMessageW(label, WM_SETFONT, font as WPARAM, 1);
            let btn = wide("BUTTON");
            let cancel_t = wide("Cancel");
            let cancel = CreateWindowExW(0, btn.as_ptr(), cancel_t.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                w - 220, h - 84, 90, 30, dlg, ID_CANCEL as HMENU, inst, std::ptr::null());
            SendMessageW(cancel, WM_SETFONT, font as WPARAM, 1);
            let empty = wide("Allow");
            let allow = CreateWindowExW(0, allow_class.as_ptr(), empty.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_DISABLED,
                w - 120, h - 84, 90, 30, dlg, ID_ALLOW as HMENU, inst, std::ptr::null());
            ALLOW_HWND.store(allow as isize, Ordering::SeqCst);
            SendMessageW(dlg, DM_SETDEFID, ID_CANCEL as WPARAM, 0);
            SetTimer(dlg, TIMER_ENABLE, ALLOW_DELAY_MS, None);
            SetTimer(dlg, TIMER_EXPIRE, EXPIRE_MS, None);
            SetForegroundWindow(dlg);
            SetFocus(cancel);
            on_open(Handles { dialog: dlg as isize, allow: allow as isize, cancel: cancel as isize });
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
                if IsDialogMessageW(dlg, &m) == 0 {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
        }
        ALLOW_HWND.store(0, Ordering::SeqCst);
        OPEN.store(false, Ordering::SeqCst);
        ALLOWED.swap(false, Ordering::SeqCst).then(|| HardwareAllow { fingerprint: a.fingerprint.clone() })
    }
}

#[cfg(windows)]
pub use imp::ask;

#[cfg(not(windows))]
pub fn ask(_a: &Ask, _on_open: impl FnOnce(Handles)) -> Option<HardwareAllow> {
    None
}

#[cfg(all(test, windows))]
mod tests;
