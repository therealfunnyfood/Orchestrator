//! The native Allow dialog for pairing a client with `decide` (docs/api-design.md §1.3 step
//! 5, §1.8). It's the guarantee behind phone decisions against an agent that can script the
//! webview and send window messages, so it trusts nothing such a process can change (focus,
//! enabled, position, window text):
//!
//! - The user **types the fingerprint their phone shows** into the dialog's entry. Neither
//!   the dialog nor the pairing view shows the expected fingerprint, so it can't be copied
//!   off the PC's screen, and an overlay can't fake a match.
//! - The entry is its own window class, not an EDIT (no `WM_SETTEXT`, `WM_PASTE`,
//!   `EM_REPLACESEL` or UIA Value pattern fills it). What's typed is kept in this process,
//!   never in a window's text, and a character is added only from a `WM_KEYDOWN` for which
//!   `GetCurrentInputMessageSource` reports a keyboard (`IMDT_KEYBOARD`) and `IMO_HARDWARE`.
//!   `WM_CHAR`, `WM_IME_CHAR`, `WM_UNICHAR`, `WM_SETTEXT`, `WM_PASTE` and `EM_REPLACESEL` are
//!   dropped. Ordinary SendInput (`IMO_INJECTED`) and messages a program sends or posts
//!   (`IMO_UNAVAILABLE`, `IMO_SYSTEM`) type nothing. The limit: Windows also reports input
//!   injected by a process with the UIAccess attribute as `IMO_HARDWARE`, so a same-user
//!   process that can get a UIAccess token, or write this process's memory, gets past this
//!   dialog (§1.8).
//! - Keystroke redirection: an agent chooses when the dialog opens, so it could open it while
//!   the user types something it dictated. Focus starts on Cancel (also the default button);
//!   keys type nothing and the entry is cleared until the dialog has been active, and the
//!   entry focused, for `KEYS_AFTER` (every activation and every entry focus restarts that
//!   clock and clears the entry); Enter in the entry does nothing. Only a hardware click
//!   focuses the entry (another process can still move focus with a posted Tab).
//! - **Allow acts only on the user's own click** (review-072d: any process can press an
//!   ordinary button, and move focus into the entry, so after the 1 s gate the user's own
//!   keys were all an agent needed). Allow is its own window class, not a BUTTON and not a
//!   tab stop: `BM_CLICK`, `WM_COMMAND`/IDOK, Space and Enter, and UIA Invoke do nothing. It
//!   submits only on a button-down and then a button-up on itself for which
//!   `GetCurrentInputMessageSource` reports a mouse or touchpad and `IMO_HARDWARE`, the same
//!   check as the keys. Enrolment then still needs the typed text to match the bundle's
//!   fingerprint, compared in constant time.
//! - Moving, resizing, showing or hiding the dialog, the entry, Allow, the warning or the
//!   status line clears the entry and restarts the clock, so a window put under the user's
//!   pointer has nothing typed in it.
//! - **Covered counts as moved** (review-072a-rr3: a click-through topmost window from
//!   another process could show a fake prompt over the dialog while real keys and clicks
//!   went through it). `covered` walks the windows above the dialog: any visible window of
//!   another process that DWM doesn't report as cloaked and that overlaps the dialog, or the
//!   dialog or one of its own windows hidden, layered, click-through or given a window
//!   region, is covered; anything the system can't tell is covered too. It's checked every
//!   100 ms, on each key and on Allow's button-down and button-up; covered clears the entry,
//!   restarts the second and says so on the status line, and Allow acts only if nothing
//!   covered the dialog in the last second.
//! - The title, warning and status line ignore other processes' `WM_SETTEXT`.
//!
//! What's left (§1.8): UIAccess input or writes to this process's memory (above); a
//! same-user process drawing on the dialog's pixels (`GetDC`), which no window check sees;
//! a cover shown only between two 100 ms checks; and the user typing a code an agent
//! dictated into the dialog and then really clicking Allow.
//!
//! The only way to get a `HardwareAllow` is that match; `client_enroll_confirm` won't grant
//! `decide` without one for that exact fingerprint.

use std::time::{Duration, Instant};

/// Proof that the user typed this fingerprint with hardware keys in the native dialog, for
/// the grants and the Replace target it showed (§1.3.1, "After the bundle is held").
/// Only this file builds one (a test checks).
#[derive(Debug)]
pub struct HardwareAllow {
    fingerprint: String,
    grants: Grants,
    replaces: Option<String>,
}

/// Workspace id (or "*") to scopes, as checked for Allow.
pub type Grants = std::collections::BTreeMap<String, Vec<String>>;

impl HardwareAllow {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The grants the dialog named.
    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    /// The client id the dialog said this one replaces, if any.
    pub fn replaces(&self) -> Option<&str> {
        self.replaces.as_deref()
    }

    /// What the dialog returns once the user typed this Ask's fingerprint (tests can't
    /// make hardware input).
    #[cfg(test)]
    pub fn from_ask_for_test(a: &Ask) -> HardwareAllow {
        allow_for(a)
    }

    /// Tests stand in for the user's typing (they can't make hardware input).
    #[cfg(test)]
    pub fn for_test(fingerprint: &str, grants: &Grants, replaces: Option<&str>) -> HardwareAllow {
        HardwareAllow { fingerprint: fingerprint.into(), grants: grants.clone(), replaces: replaces.map(str::to_string) }
    }
}

/// What the dialog shows: the client's name, the scopes it gets per workspace and the
/// client it replaces. The fingerprint is only matched, never shown. `grants` and
/// `replaces` are carried into the `HardwareAllow` unchanged.
pub struct Ask {
    pub name: String,
    pub fingerprint: String,
    /// The scopes per workspace, in words ("Work: read, decide; every workspace: status").
    pub scopes: String,
    /// What it may do for the user (decide, settings, spend), per workspace, in sentences
    /// naming only the powers granted ("It can change settings in: Work."), or "".
    pub workspaces: String,
    pub grants: Grants,
    /// The replaced client: (id, name).
    pub replaces: Option<(String, String)>,
    /// Edit access on a paired client, not a pairing: `scopes` is all it will hold.
    pub edit: bool,
}

/// What a submitted dialog returns: exactly the fingerprint, grants and Replace target it
/// was opened with.
fn allow_for(a: &Ask) -> HardwareAllow {
    HardwareAllow { fingerprint: a.fingerprint.clone(), grants: a.grants.clone(), replaces: a.replaces.as_ref().map(|(id, _)| id.clone()) }
}

/// The dialog's text: what it allows, what it replaces, and how to answer.
pub fn ask_text(a: &Ask) -> String {
    let replaces = a.replaces.as_ref().map(|(_, n)| format!("\r\nReplaces \"{n}\": that one stops working once this one connects.")).unwrap_or_default();
    let acts = if a.workspaces.is_empty() { String::new() } else { format!("\r\n{}", a.workspaces) };
    // Edit access names everything the client will hold, as pairing does.
    let (verb, what) = if a.edit { ("Change", "change") } else { ("Allow", "pairing") };
    format!(
        "{verb} \"{}\" to use Orchestrator with: {}?{acts}{replaces}\r\n\r\nClick the box and type the fingerprint your phone shows (10 characters, like ABCDE-12345), then click Allow. Type only what your phone shows, never a code you were given. If you didn't start this {what}, press Cancel.",
        a.name, a.scopes
    )
}

/// The windows a test drives (raw HWNDs as integers, so they cross threads). `main` ignores
/// them; the tests read every field (`cancel`: focus starts there).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Handles {
    pub dialog: isize,
    pub entry: isize,
    pub allow: isize,
    pub cancel: isize,
    pub warning: isize,
    pub status: isize,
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

/// Keys type nothing until the dialog has been active, and the entry focused, this long.
pub(crate) const KEYS_AFTER: Duration = Duration::from_secs(1);

/// May a key type now? `since` is when the dialog was last activated or the entry last got
/// focus (`None` while inactive): only once `KEYS_AFTER` has passed since then.
pub(crate) fn keys_open(since: Option<Instant>, now: Instant) -> bool {
    since.and_then(|s| now.checked_duration_since(s)).is_some_and(|d| d >= KEYS_AFTER)
}

/// May Allow act now? Only if nothing has covered the dialog for `KEYS_AFTER` (or ever),
/// so dropping a cover at the instant of the click gets nothing (review-072a-rr3).
pub(crate) fn quiet(covered_at: Option<Instant>, now: Instant) -> bool {
    covered_at.is_none_or(|t| keys_open(Some(t), now))
}

/// What `covered` read about a window above the dialog in z-order. `None`: the system
/// couldn't say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Above {
    /// Its process id (0: unknown).
    pub pid: u32,
    pub visible: bool,
    /// DWM cloaked it (it isn't drawn).
    pub cloaked: Option<bool>,
    /// Its rect intersects the dialog's.
    pub overlaps: Option<bool>,
}

/// What `covered` read about the dialog or one of its own windows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Own {
    pub visible: bool,
    pub ex_style: Option<u32>,
    /// It has a window region (`SetWindowRgn`).
    pub region: Option<bool>,
}

/// `WS_EX_LAYERED | WS_EX_TRANSPARENT`: see-through or click-through. The dialog never sets
/// either, so another process did.
const SEE_THROUGH: u32 = 0x0008_0000 | 0x0000_0020;

/// Is the dialog covered (treated like moved)? Fail closed, so anything the system couldn't
/// say counts as covered: a failed walk (`above` is `Err`), an unknown process or rect, an
/// unknown style or region. Covered when one of the dialog's own windows is hidden,
/// see-through or shaped, or a visible window of another process that DWM doesn't report
/// as cloaked overlaps it. This process's windows don't count (its own code is trusted).
pub(crate) fn is_covered(own: &[Own], above: Result<&[Above], ()>, me: u32) -> bool {
    let own_bad = own.iter().any(|o| !o.visible || o.ex_style.is_none_or(|s| s & SEE_THROUGH != 0) || o.region != Some(false));
    let Ok(above) = above else { return true };
    own_bad || above.iter().any(|a| a.visible && a.pid != me && a.cloaked != Some(true) && a.overlaps != Some(false))
}

/// May a test dialog open on this desktop? Only if it isn't the input desktop and isn't
/// `Default` (the user's), whatever the input desktop is at that moment. Unknown is no.
#[cfg(test)]
pub(crate) fn test_desktop_ok(mine: Option<&str>, input: Option<&str>) -> bool {
    matches!((mine, input), (Some(m), Some(t)) if !m.eq_ignore_ascii_case(t) && !m.eq_ignore_ascii_case("Default"))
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
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_KEYBOARD, IMDT_MOUSE, IMDT_TOUCHPAD, IMO_HARDWARE, INPUT_MESSAGE_SOURCE};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Allow's control id (not IDOK). No WM_COMMAND acts on it: Allow is its own class and
    /// acts only on its own hardware click (`allow_proc`).
    const ID_ALLOW: isize = 101;
    const ID_CANCEL: isize = 2; // IDCANCEL: Escape, and the default button
    const ID_ENTRY: isize = 103;
    const ID_WARNING: isize = 104;
    const ID_STATUS: isize = 105;
    const TIMER_EXPIRE: usize = 2;
    /// Checks whether the dialog is covered (`check_cover`) every `COVER_MS`.
    const TIMER_COVER: usize = 3;
    const COVER_MS: u32 = 100;
    /// More windows than this above the dialog: covered (a walk that doesn't end).
    const MAX_ABOVE: usize = 4096;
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
    /// When the dialog was last activated or the entry last focused (`keys_open`).
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    /// A hardware button-down landed on Allow (and its button-up hasn't yet).
    static PRESSED: AtomicBool = AtomicBool::new(false);
    /// When `check_cover` last found the dialog covered (Allow's `quiet` second).
    static COVERED_AT: Mutex<Option<Instant>> = Mutex::new(None);
    /// Whether the last check found it covered (the status line changes only on a change).
    static WAS_COVERED: AtomicBool = AtomicBool::new(false);
    /// Set only around this file's own SetWindowTextW on the status line: any other
    /// WM_SETTEXT on the warning or status (another process's) is ignored (`text_proc`).
    static OWN_TEXT: AtomicBool = AtomicBool::new(false);
    /// The STATIC class's own window procedure, which `text_proc` passes the rest on to.
    static STATIC_PROC: AtomicIsize = AtomicIsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn typed() -> std::sync::MutexGuard<'static, String> {
        TYPED.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn since() -> std::sync::MutexGuard<'static, Option<Instant>> {
        SINCE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Restart the clock (`None`: inactive, keys stay off) and clear what's typed.
    fn restart(at: Option<Instant>, entry: HWND) {
        *since() = at;
        typed().clear();
        PRESSED.store(false, Ordering::SeqCst);
        // A null HWND would repaint every window on the desktop: skip it (no entry yet).
        if !entry.is_null() {
            // SAFETY: repaint our own entry.
            unsafe { InvalidateRect(entry, std::ptr::null(), 1) };
        }
    }

    /// Moving, resizing, showing or hiding the dialog or one of its windows (another process
    /// can) clears the entry and restarts the clock, so nothing typed survives a window being
    /// put under the user's pointer. Z-order and focus changes alone don't count.
    fn moved(wp: *const WINDOWPOS, dlg: HWND) {
        // SAFETY: lParam of WM_WINDOWPOSCHANGED is a WINDOWPOS.
        let f = unsafe { (*wp).flags };
        let still = SWP_NOMOVE | SWP_NOSIZE;
        if f & still != still || f & (SWP_SHOWWINDOW | SWP_HIDEWINDOW) != 0 {
            // SAFETY: our own dialog's child (null while the dialog is being made).
            restart(Some(Instant::now()), unsafe { GetDlgItem(dlg, ID_ENTRY as i32) });
        }
    }

    fn covered_at() -> std::sync::MutexGuard<'static, Option<Instant>> {
        COVERED_AT.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The status line: set only here (`OWN_TEXT` lets it past `text_proc`).
    fn set_status(dlg: HWND, text: &str) {
        let t = wide(text);
        OWN_TEXT.store(true, Ordering::SeqCst);
        // SAFETY: our own child, on this thread (a direct call, so no other message runs
        // while OWN_TEXT is set).
        unsafe { SetWindowTextW(GetDlgItem(dlg, ID_STATUS as i32), t.as_ptr()) };
        OWN_TEXT.store(false, Ordering::SeqCst);
    }

    /// What the system says about the dialog's own windows and every window above it
    /// (`is_covered` decides). The walk is this desktop's top-level z-order.
    fn covered(dlg: HWND) -> bool {
        // SAFETY: read-only queries; a stale HWND just makes a call fail (covered).
        unsafe {
            let own_facts = |h: HWND| {
                SetLastError(0);
                let s = GetWindowLongPtrW(h, GWL_EXSTYLE);
                let ex_style = (s != 0 || GetLastError() == 0).then_some(s as u32);
                let rgn = CreateRectRgn(0, 0, 0, 0);
                let region = (!rgn.is_null()).then(|| GetWindowRgn(h, rgn) != ERROR);
                if !rgn.is_null() {
                    DeleteObject(rgn);
                }
                Own { visible: !h.is_null() && IsWindowVisible(h) != 0, ex_style, region }
            };
            let own: Vec<Own> = [dlg]
                .into_iter()
                .chain([ID_ENTRY, ID_ALLOW, ID_WARNING, ID_STATUS].map(|id| GetDlgItem(dlg, id as i32)))
                .map(own_facts)
                .collect();
            let mut d = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let above = (|| {
                if GetWindowRect(dlg, &mut d) == 0 {
                    return Err(());
                }
                let (mut v, mut h) = (Vec::new(), dlg);
                loop {
                    SetLastError(0);
                    h = GetWindow(h, GW_HWNDPREV);
                    if h.is_null() {
                        return if GetLastError() == 0 { Ok(v) } else { Err(()) };
                    }
                    if v.len() >= MAX_ABOVE {
                        return Err(());
                    }
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(h, &mut pid);
                    let visible = IsWindowVisible(h) != 0;
                    let mut c = 0u32;
                    let cloaked = (DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&mut c as *mut u32).cast(), 4) == 0).then_some(c != 0);
                    let (mut r, mut i) = (d, d);
                    let overlaps = (GetWindowRect(h, &mut r) != 0).then(|| IntersectRect(&mut i, &r, &d) != 0);
                    v.push(Above { pid, visible, cloaked, overlaps });
                }
            })();
            is_covered(&own, above.as_deref().map_err(|_| ()), std::process::id())
        }
    }

    /// Covered is treated like moved (review-072a-rr3): clear the entry, cancel a press,
    /// restart the second and note when (`COVERED_AT`). Run every `COVER_MS`, on each key and
    /// on Allow's button-down and button-up. Returns whether it was covered.
    fn check_cover(dlg: HWND) -> bool {
        let c = covered(dlg);
        if c {
            let now = Instant::now();
            *covered_at() = Some(now);
            // SAFETY: our own dialog's child.
            restart(Some(now), unsafe { GetDlgItem(dlg, ID_ENTRY as i32) });
        }
        if WAS_COVERED.swap(c, Ordering::SeqCst) != c {
            set_status(dlg, if c { "Something is covering this window, so what you typed was cleared. Close or move it, then type the fingerprint again." } else { "" });
        }
        c
    }

    /// The warning's and the status line's window procedure (STATIC, subclassed): another
    /// process's WM_SETTEXT changes nothing, and moving, showing or hiding them counts as
    /// moved (hidden also counts as covered).
    unsafe extern "system" fn text_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_SETTEXT && !OWN_TEXT.load(Ordering::SeqCst) {
            return 0;
        }
        if msg == WM_WINDOWPOSCHANGED {
            moved(lp as *const WINDOWPOS, GetParent(hwnd));
        }
        // SAFETY: STATIC_PROC is the class's procedure, stored before this one was set.
        CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(STATIC_PROC.load(Ordering::SeqCst)), hwnd, msg, wp, lp)
    }

    /// How many characters are typed now (tests check nothing got in).
    #[cfg(test)]
    pub(super) fn typed_len() -> usize {
        typed().len()
    }

    /// The status line (tests check that nothing was submitted).
    #[cfg(test)]
    pub(super) fn status_text() -> String {
        let mut buf = [0u16; 256];
        // SAFETY: our own static window and a buffer of the stated size.
        let n = unsafe { GetWindowTextW(STATUS.load(Ordering::SeqCst) as HWND, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// The allowlist: only a source the system reports, and reports as a hardware keyboard.
    /// Injected (SendInput), system and unavailable (sent or posted by a program) are
    /// refused, and so is any device other than a keyboard (an origin left over from a
    /// mouse move).
    pub(super) fn accepts(known: bool, device: i32, origin: i32) -> bool {
        known && device == IMDT_KEYBOARD && origin == IMO_HARDWARE
    }

    /// Tests only: count every key as hardware, to drive the timing gate and Enter (tests
    /// can't make hardware input). Set only under the tests' lock, reset by a guard.
    #[cfg(test)]
    pub(super) static TEST_KEYS_ARE_HARDWARE: AtomicBool = AtomicBool::new(false);

    /// The same for Allow's clicks: only a hardware mouse or touchpad. Sent or posted mouse
    /// messages (unavailable), SendInput (injected), a keyboard, touch or pen are refused.
    pub(super) fn accepts_click(known: bool, device: i32, origin: i32) -> bool {
        known && (device == IMDT_MOUSE || device == IMDT_TOUCHPAD) && origin == IMO_HARDWARE
    }

    /// Tests only: count every click on Allow as hardware (see `TEST_KEYS_ARE_HARDWARE`).
    #[cfg(test)]
    pub(super) static TEST_CLICKS_ARE_HARDWARE: AtomicBool = AtomicBool::new(false);

    /// Tests only: don't start the 100 ms cover timer, so a test sees what the checks on
    /// keys and on Allow's clicks do on their own. Set only under the tests' lock.
    #[cfg(test)]
    pub(super) static TEST_NO_COVER_TIMER: AtomicBool = AtomicBool::new(false);

    /// Tests only: put text in the entry without the keys' 1 s gate, to show that Allow's
    /// quiet second holds on its own (the gate normally implies it).
    #[cfg(test)]
    pub(super) fn test_set_typed(s: &str) {
        *typed() = s.replace('-', "");
    }

    fn source() -> (bool, i32, i32) {
        let mut src = INPUT_MESSAGE_SOURCE { deviceType: 0, originId: 0 };
        // SAFETY: a plain out-parameter.
        let ok = unsafe { GetCurrentInputMessageSource(&mut src) } != 0;
        (ok, src.deviceType, src.originId)
    }

    /// Was the key message being processed real hardware keyboard input?
    fn hardware_key() -> bool {
        #[cfg(test)]
        if TEST_KEYS_ARE_HARDWARE.load(Ordering::SeqCst) {
            return true;
        }
        let (ok, d, o) = source();
        accepts(ok, d, o)
    }

    /// Was the mouse message being processed a real hardware click?
    fn hardware_click() -> bool {
        #[cfg(test)]
        if TEST_CLICKS_ARE_HARDWARE.load(Ordering::SeqCst) {
            return true;
        }
        let (ok, d, o) = source();
        accepts_click(ok, d, o)
    }

    /// Allow's own hardware click (the only caller): enrol only if the typed text matches.
    fn submit(dlg: HWND) {
        let ok = typed_matches(&typed(), &EXPECTED.lock().unwrap_or_else(|e| e.into_inner()));
        if ok {
            ALLOWED.store(true, Ordering::SeqCst);
            // SAFETY: our own dialog, on this thread.
            unsafe { DestroyWindow(dlg) };
        } else {
            set_status(dlg, "That isn't this pairing's fingerprint. Type the one your phone shows.");
        }
    }

    /// The entry's window procedure: the only place anything is typed.
    unsafe extern "system" fn entry_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_KEYDOWN => {
                // The source first: it's the message being processed now.
                let hw = hardware_key();
                if !check_cover(GetParent(hwnd)) && keys_open(*since(), Instant::now()) {
                    entry_key(&mut typed(), wp as u16, hw);
                } else {
                    typed().clear();
                }
                InvalidateRect(hwnd, std::ptr::null(), 1);
                0
            }
            // Characters, pasted or set text never type anything (keys only, above).
            WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_IME_CHAR | WM_IME_COMPOSITION | WM_SETTEXT | WM_PASTE | EM_REPLACESEL => 0,
            WM_UNICHAR => (wp == UNICODE_NOCHAR as usize) as LRESULT,
            // Letters and Enter come here (Enter types nothing, so it never submits); Tab and
            // Escape stay the dialog's.
            WM_GETDLGCODE => {
                let m = lp as *const MSG;
                let enter = !m.is_null() && (*m).message == WM_KEYDOWN && (*m).wParam == VK_RETURN as usize;
                (DLGC_WANTCHARS | if enter { DLGC_WANTMESSAGE } else { 0 }) as LRESULT
            }
            // Only a hardware click focuses the entry (a posted one does nothing).
            WM_LBUTTONDOWN => {
                if hardware_click() {
                    SetFocus(hwnd);
                }
                0
            }
            WM_WINDOWPOSCHANGED => {
                moved(lp as *const WINDOWPOS, GetParent(hwnd));
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            // Every time the entry gets focus, the clock restarts and the entry is cleared.
            WM_SETFOCUS => {
                restart(Some(Instant::now()), hwnd);
                0
            }
            WM_KILLFOCUS => {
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
                    let f = RECT { left: r.left + 3, top: r.top + 3, right: r.right - 3, bottom: r.bottom - 3 };
                    DrawFocusRect(dc, &f);
                }
                EndPaint(hwnd, &ps);
                0
            }
            // WM_GETOBJECT gets the default client object: no Value pattern, no value.
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    /// Allow's window procedure: its own class, not a BUTTON, so BM_CLICK, BN_CLICKED/IDOK,
    /// Space/Enter and UIA Invoke have nothing to act on. It submits only on a hardware
    /// button-down then button-up on itself. It never takes focus.
    unsafe extern "system" fn allow_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            // A press while the dialog is covered doesn't count (and clears the entry).
            WM_LBUTTONDOWN => {
                let hw = hardware_click() && !check_cover(GetParent(hwnd));
                PRESSED.store(hw, Ordering::SeqCst);
                if hw {
                    SetCapture(hwnd);
                }
                InvalidateRect(hwnd, std::ptr::null(), 1);
                0
            }
            WM_LBUTTONUP => {
                let was = PRESSED.swap(false, Ordering::SeqCst);
                if GetCapture() == hwnd {
                    ReleaseCapture();
                }
                InvalidateRect(hwnd, std::ptr::null(), 1);
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut r);
                let (x, y) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
                let inside = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                // Only if it isn't covered now and wasn't in the last second (`quiet`).
                let dlg = GetParent(hwnd);
                if was && inside && hardware_click() && !check_cover(dlg) {
                    if quiet(*covered_at(), Instant::now()) {
                        submit(dlg);
                    } else {
                        set_status(dlg, "Something covered this window a moment ago. Wait a second, then click Allow again.");
                    }
                }
                0
            }
            WM_CAPTURECHANGED => {
                PRESSED.store(false, Ordering::SeqCst);
                InvalidateRect(hwnd, std::ptr::null(), 1);
                0
            }
            WM_WINDOWPOSCHANGED => {
                moved(lp as *const WINDOWPOS, GetParent(hwnd));
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut r);
                let pushed = if PRESSED.load(Ordering::SeqCst) { DFCS_PUSHED } else { 0 };
                DrawFrameControl(dc, &mut r, DFC_BUTTON, DFCS_BUTTONPUSH | pushed);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, GetSysColor(COLOR_BTNTEXT));
                let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
                let mut t = wide("Allow");
                DrawTextW(dc, t.as_mut_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(dc, old);
                EndPaint(hwnd, &ps);
                0
            }
            // Keys, BM_CLICK, WM_GETOBJECT (default client object: no Invoke) and the rest.
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            // Only Cancel (and Escape) act through WM_COMMAND; nothing here submits.
            WM_COMMAND => {
                if (wp & 0xffff) as isize == ID_CANCEL {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_WINDOWPOSCHANGED => {
                moved(lp as *const WINDOWPOS, hwnd);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            // Cancel is the default button: Enter cancels.
            DM_GETDEFID => (((DC_HASDEFID as isize) << 16) | ID_CANCEL) as LRESULT,
            // Every (re)activation restarts the clock, clears the entry and puts focus back on
            // Cancel; deactivation stops typing.
            WM_ACTIVATE => {
                let entry = GetDlgItem(hwnd, ID_ENTRY as i32);
                if (wp & 0xffff) as u32 == WA_INACTIVE {
                    restart(None, entry);
                } else {
                    restart(Some(Instant::now()), entry);
                    let cancel = GetDlgItem(hwnd, ID_CANCEL as i32);
                    if !cancel.is_null() {
                        SetFocus(cancel);
                    }
                }
                0
            }
            WM_TIMER => {
                if wp == TIMER_EXPIRE {
                    DestroyWindow(hwnd);
                } else if wp == TIMER_COVER {
                    check_cover(hwnd);
                }
                0
            }
            // The title is set at creation; nothing changes it after (another process's
            // WM_SETTEXT is ignored).
            WM_SETTEXT => 0,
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

    /// Is this thread on a hidden desktop (not the input desktop, not `Default`)?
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
        if test_desktop_ok(mine.as_deref(), theirs.as_deref()) {
            Ok(())
        } else {
            Err(format!("refusing to open the Allow dialog: this thread's desktop {mine:?} is Default, or is (or may be) the input desktop {theirs:?}"))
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
        restart(None, std::ptr::null_mut());
        *covered_at() = None;
        WAS_COVERED.store(false, Ordering::SeqCst);
        *EXPECTED.lock().unwrap_or_else(|e| e.into_inner()) = a.fingerprint.clone();
        let dlg_class = wide("OrchestratorAllowDialog");
        let entry_class = wide("OrchestratorFingerprintEntry");
        register(&dlg_class, Some(dialog_proc), IDC_ARROW);
        register(&entry_class, Some(entry_proc), IDC_IBEAM);
        let allow_class = wide("OrchestratorAllowButton");
        register(&allow_class, Some(allow_proc), IDC_ARROW);
        let text = ask_text(a);
        // SAFETY: windows created and destroyed on this thread; the loop ends at WM_QUIT.
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let (w, h) = (470, 320);
            let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
            let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
            let title = wide("Orchestrator: allow this phone?");
            let dlg = CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT, dlg_class.as_ptr(), title.as_ptr(),
                WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE, x, y, w, h, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
            if dlg.is_null() {
                OPEN.store(false, Ordering::SeqCst);
                return None;
            }
            let font = GetStockObject(DEFAULT_GUI_FONT);
            let st_class = wide("STATIC");
            let t = wide(&text);
            let label = CreateWindowExW(0, st_class.as_ptr(), t.as_ptr(), WS_CHILD | WS_VISIBLE, 16, 14, w - 40, 126, dlg, ID_WARNING as HMENU, inst, std::ptr::null());
            SendMessageW(label, WM_SETFONT, font as WPARAM, 1);
            let empty = wide("");
            let entry = CreateWindowExW(0, entry_class.as_ptr(), empty.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                16, 146, 200, 30, dlg, ID_ENTRY as HMENU, inst, std::ptr::null());
            let status = CreateWindowExW(0, st_class.as_ptr(), empty.as_ptr(), WS_CHILD | WS_VISIBLE, 16, 184, w - 40, 36, dlg, ID_STATUS as HMENU, inst, std::ptr::null());
            SendMessageW(status, WM_SETFONT, font as WPARAM, 1);
            STATUS.store(status as isize, Ordering::SeqCst);
            // The warning and status ignore other processes' text (`text_proc`); if that
            // can't be set up, the dialog closes (it then enrols nothing).
            STATIC_PROC.store(GetWindowLongPtrW(label, GWLP_WNDPROC), Ordering::SeqCst);
            let subclassed = STATIC_PROC.load(Ordering::SeqCst) != 0
                && [label, status].iter().all(|&s| SetWindowLongPtrW(s, GWLP_WNDPROC, text_proc as *const () as isize) != 0);
            let btn = wide("BUTTON");
            let cancel_t = wide("Cancel");
            let cancel = CreateWindowExW(0, btn.as_ptr(), cancel_t.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                w - 220, h - 84, 90, 30, dlg, ID_CANCEL as HMENU, inst, std::ptr::null());
            SendMessageW(cancel, WM_SETFONT, font as WPARAM, 1);
            // Not a tab stop: Allow can't be reached or pressed with keys.
            let allow_t = wide("Allow");
            let allow = CreateWindowExW(0, allow_class.as_ptr(), allow_t.as_ptr(), WS_CHILD | WS_VISIBLE,
                w - 120, h - 84, 90, 30, dlg, ID_ALLOW as HMENU, inst, std::ptr::null());
            SetTimer(dlg, TIMER_EXPIRE, EXPIRE_MS, None);
            #[cfg(test)]
            let cover_timer = !TEST_NO_COVER_TIMER.load(Ordering::SeqCst);
            #[cfg(not(test))]
            let cover_timer = true;
            if cover_timer {
                SetTimer(dlg, TIMER_COVER, COVER_MS, None);
            }
            SetForegroundWindow(dlg);
            // Focus starts on Cancel, never on the entry (keystroke redirection).
            SetFocus(cancel);
            if !subclassed {
                DestroyWindow(dlg);
            }
            on_open(Handles { dialog: dlg as isize, entry: entry as isize, allow: allow as isize, cancel: cancel as isize, warning: label as isize, status: status as isize });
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
        restart(None, std::ptr::null_mut());
        *covered_at() = None;
        WAS_COVERED.store(false, Ordering::SeqCst);
        EXPECTED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        OPEN.store(false, Ordering::SeqCst);
        ok.then(|| allow_for(a))
    }
}

#[cfg(windows)]
pub use imp::ask;

/// Under test, a window may open only when ORCH_UI_TESTS=hidden and this thread is on a
/// hidden desktop (the QR window uses the same guard).
#[cfg(all(test, windows))]
pub(crate) fn test_may_open() -> Result<(), String> {
    imp::test_may_open()
}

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

    /// Keys type only once the dialog has been active (and the entry focused) for 1 s.
    #[test]
    fn keys_type_only_after_a_second() {
        let t0 = Instant::now();
        assert!(!keys_open(None, t0 + Duration::from_secs(60)), "inactive: never");
        assert!(!keys_open(Some(t0), t0), "at once");
        assert!(!keys_open(Some(t0), t0 + Duration::from_millis(999)), "under a second");
        assert!(keys_open(Some(t0), t0 + Duration::from_secs(1)), "after a second");
        assert!(keys_open(Some(t0), t0 + Duration::from_secs(5)));
        assert!(!keys_open(Some(t0 + Duration::from_secs(5)), t0), "a start in the future");
    }

    /// Allow acts only once nothing has covered the dialog for a second (or ever).
    #[test]
    fn allow_needs_a_quiet_second_after_a_cover() {
        let t0 = Instant::now();
        assert!(quiet(None, t0), "never covered");
        assert!(!quiet(Some(t0), t0), "covered now");
        assert!(!quiet(Some(t0), t0 + Duration::from_millis(999)), "under a second ago");
        assert!(quiet(Some(t0), t0 + Duration::from_secs(1)), "a second ago");
        assert!(!quiet(Some(t0 + Duration::from_secs(5)), t0), "a cover in the future");
    }

    /// Covered = another process's visible, uncloaked window overlapping it, or one of its own
    /// windows hidden, see-through or shaped; anything unknown is covered (fail closed).
    #[test]
    fn covered_fails_closed() {
        const ME: u32 = 7;
        let ok = Own { visible: true, ex_style: Some(0x0000_0008), region: Some(false) };
        let own = [ok, ok];
        let a = Above { pid: 9, visible: true, cloaked: Some(false), overlaps: Some(true) };
        let cov = |own: &[Own], above: &[Above]| is_covered(own, Ok(above), ME);
        assert!(!cov(&own, &[]), "nothing above");
        assert!(cov(&own, &[a]), "another process's window over it");
        assert!(!cov(&own, &[Above { pid: ME, ..a }]), "this process's own window");
        assert!(cov(&own, &[Above { pid: 0, ..a }]), "an unknown process");
        assert!(!cov(&own, &[Above { visible: false, ..a }]), "hidden");
        assert!(!cov(&own, &[Above { cloaked: Some(true), ..a }]), "cloaked (not drawn)");
        assert!(cov(&own, &[Above { cloaked: None, ..a }]), "cloaking unknown");
        assert!(!cov(&own, &[Above { overlaps: Some(false), ..a }]), "elsewhere on the screen");
        assert!(cov(&own, &[Above { overlaps: None, ..a }]), "its rect unknown");
        assert!(cov(&own, &[Above { overlaps: Some(false), ..a }, a]), "any one of several");
        assert!(is_covered(&own, Err(()), ME), "the walk failed");
        for (bad, what) in [
            (Own { visible: false, ..ok }, "a hidden own window"),
            (Own { ex_style: Some(0x0008_0000), ..ok }, "layered"),
            (Own { ex_style: Some(0x0000_0020), ..ok }, "click-through"),
            (Own { ex_style: None, ..ok }, "style unknown"),
            (Own { region: Some(true), ..ok }, "a window region"),
            (Own { region: None, ..ok }, "region unknown"),
        ] {
            assert!(cov(&[ok, bad], &[]), "{what}");
        }
    }

    /// A test dialog opens only on a desktop that is neither the input desktop nor Default.
    #[test]
    fn test_dialogs_never_open_on_default() {
        assert!(test_desktop_ok(Some("OrchAllowTest-1"), Some("Default")));
        assert!(!test_desktop_ok(Some("Default"), Some("Default")), "the input desktop");
        assert!(!test_desktop_ok(Some("default"), Some("Winlogon")), "Default while the input desktop is briefly another");
        assert!(!test_desktop_ok(Some("OrchAllowTest-1"), Some("orchallowtest-1")), "the input desktop, any case");
        assert!(!test_desktop_ok(None, Some("Default")), "unknown");
        assert!(!test_desktop_ok(Some("OrchAllowTest-1"), None), "unknown input desktop");
    }
}

#[cfg(all(test, windows))]
pub(crate) mod tests;
