//! The native Allow enrols only for a fingerprint typed with hardware keys (design §1.3,
//! §8 0.7.2).
//!
//! These tests never touch the user's screen:
//! - every test that opens the dialog is `#[ignore]` and also needs `ORCH_UI_TESTS=hidden`
//!   (`ask` itself panics under test otherwise, before any window exists);
//! - the dialog runs on a hidden desktop made for the test (`CreateDesktopW`, then
//!   `SetThreadDesktop` on the dialog's own thread), and `ask` refuses under test when its
//!   thread is on the input desktop;
//! - the attacking PowerShell process starts on that same hidden desktop;
//! - nothing calls SendInput: injected input only reaches the user's input desktop, so
//!   IMO_INJECTED is covered by `accepts`'s own test, and real typing is a manual step.
//!
//! Run them with: `ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored`.

use super::*;
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, SetThreadDesktop, HDESK};
use windows_sys::Win32::System::Threading::{CreateProcessW, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW};
use windows_sys::Win32::UI::Input::{IMDT_KEYBOARD, IMDT_MOUSE, IMDT_PEN, IMDT_TOUCH, IMDT_TOUCHPAD, IMDT_UNAVAILABLE, IMO_HARDWARE, IMO_INJECTED, IMO_SYSTEM, IMO_UNAVAILABLE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_RETURN, VK_SPACE, VK_TAB};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The fingerprint the test pairing expects (the §1.3 vector).
const FP: &str = "1V9TD-AWNFZ";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Fail loudly (never skip) when a window test runs without the opt-in.
pub(crate) fn require_opt_in() {
    if let Err(e) = imp::ui_tests_on(std::env::var("ORCH_UI_TESTS").ok().as_deref()) {
        panic!("{e}: these tests open the dialog on a hidden desktop only");
    }
}

/// A hidden desktop in the user's window station, closed when dropped. Windows on it are
/// never shown on the user's screen.
pub(crate) struct HiddenDesktop {
    pub(crate) name: String,
    pub(crate) h: HDESK,
}

impl HiddenDesktop {
    pub(crate) fn new() -> HiddenDesktop {
        let name = format!("OrchAllowTest-{}-{}", std::process::id(), crate::api::clients::random_crockford(6));
        let w = wide(&name);
        // SAFETY: a new desktop with default security; GENERIC_ALL for our own use.
        let h = unsafe { CreateDesktopW(w.as_ptr(), std::ptr::null(), std::ptr::null(), 0, windows_sys::Win32::Foundation::GENERIC_ALL, std::ptr::null()) };
        assert!(!h.is_null(), "CreateDesktopW failed");
        HiddenDesktop { name, h }
    }

    /// Move a fresh thread (no windows or hooks yet) onto this desktop.
    pub(crate) fn enter(h: isize) {
        // SAFETY: called first thing on a new thread, so it may change desktop.
        let ok = unsafe { SetThreadDesktop(h as HDESK) } != 0;
        assert!(ok, "SetThreadDesktop failed: the dialog would open on the user's desktop");
    }
}

impl Drop for HiddenDesktop {
    fn drop(&mut self) {
        // SAFETY: our own desktop; no thread of ours is left on it.
        unsafe { CloseDesktop(self.h) };
    }
}

/// A helper process (PowerShell running a script from `tests/`) started on a hidden desktop,
/// so its windows are never on the user's screen. Dropping it waits up to `limit`, then ends
/// it (our own child, by handle).
struct Helper {
    process: windows_sys::Win32::Foundation::HANDLE,
    limit: u32,
}

impl Helper {
    fn start(desk: &HiddenDesktop, script: &str, args: &str, limit_ms: u32) -> Helper {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(script);
        let cmd = format!("powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"& '{}' {args}\"", script.display());
        let mut cmdw = wide(&cmd);
        let mut deskw = wide(&format!("WinSta0\\{}", desk.name));
        // SAFETY: STARTUPINFOW zeroed then filled; the handles are closed in drop.
        unsafe {
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            si.lpDesktop = deskw.as_mut_ptr();
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let ok = CreateProcessW(std::ptr::null(), cmdw.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_NO_WINDOW, std::ptr::null(), std::ptr::null(), &si, &mut pi);
            assert_ne!(ok, 0, "CreateProcessW failed");
            CloseHandle(pi.hThread);
            Helper { process: pi.hProcess, limit: limit_ms }
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // SAFETY: our own child's handle.
        unsafe {
            if WaitForSingleObject(self.process, self.limit) != 0 {
                windows_sys::Win32::System::Threading::TerminateProcess(self.process, 1);
            }
            CloseHandle(self.process);
        }
    }
}

fn ask_for_test() -> Ask {
    Ask { name: "Test phone".into(), fingerprint: FP.into(), scopes: "test: read, decide".into(), workspaces: "It can approve, reject and resume things in: test.".into(), grants: Default::default(), replaces: None, edit: false }
}

/// Open the dialog on its own thread on `desk`; run `attack` with its windows; close it.
/// Returns whether it enrolled, whether the dialog was still open after the attack, and
/// how many characters had been typed.
fn attacked(desk: &HiddenDesktop, attack: impl FnOnce(Handles)) -> (bool, bool, usize) {
    require_opt_in();
    let (tx, rx) = mpsc::channel();
    let h = desk.h as isize;
    let t = std::thread::spawn(move || {
        HiddenDesktop::enter(h);
        ask(&ask_for_test(), |h| tx.send(h).unwrap()).is_some()
    });
    let h = rx.recv_timeout(Duration::from_secs(10)).expect("the dialog opened");
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| attack(h)));
    std::thread::sleep(Duration::from_millis(400));
    let typed = imp::typed_len();
    // SAFETY: reading a window's state; closing is always allowed (it only cancels).
    let open = unsafe { IsWindow(h.dialog as HWND) } != 0;
    unsafe { PostMessageW(h.dialog as HWND, WM_CLOSE, 0, 0) };
    let allowed = t.join().unwrap();
    if let Err(p) = r {
        std::panic::resume_unwind(p); // after closing the dialog, so the next test can open one
    }
    (allowed, open, typed)
}

/// The source filter: only a keyboard with IMO_HARDWARE, and only when the system could say.
#[test]
fn only_hardware_input_is_accepted() {
    assert!(imp::accepts(true, IMDT_KEYBOARD, IMO_HARDWARE));
    for o in [IMO_INJECTED, IMO_SYSTEM, IMO_UNAVAILABLE] {
        assert!(!imp::accepts(true, IMDT_KEYBOARD, o), "origin {o}");
    }
    for d in [IMDT_UNAVAILABLE, IMDT_MOUSE, IMDT_TOUCH, IMDT_PEN, IMDT_TOUCHPAD] {
        assert!(!imp::accepts(true, d, IMO_HARDWARE), "device {d} (a stale hardware origin)");
    }
    assert!(!imp::accepts(false, IMDT_KEYBOARD, IMO_HARDWARE), "an unknown source");
}

/// Counts every key as hardware for one test (see `TEST_KEYS_ARE_HARDWARE`); off on drop.
struct KeysAreHardware;

impl KeysAreHardware {
    fn on() -> KeysAreHardware {
        imp::TEST_KEYS_ARE_HARDWARE.store(true, std::sync::atomic::Ordering::SeqCst);
        KeysAreHardware
    }
}

impl Drop for KeysAreHardware {
    fn drop(&mut self) {
        imp::TEST_KEYS_ARE_HARDWARE.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A window's text (WM_GETTEXT).
fn window_text(w: HWND) -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: a buffer of the stated size.
    let n = unsafe { GetWindowTextW(w, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn send_keys(entry: HWND, s: &str) {
    for b in s.bytes().filter(|b| *b != b'-') {
        // SAFETY: a plain message to the test's own window.
        unsafe { SendMessageW(entry, WM_KEYDOWN, b as usize, 1) };
    }
}

/// The window that has focus on the dialog's thread, asked from a thread on the same
/// hidden desktop (GetGUIThreadInfo doesn't see across desktops).
fn focus_of(desk: isize, dialog: isize) -> isize {
    std::thread::spawn(move || {
        HiddenDesktop::enter(desk);
        // SAFETY: plain queries about the test's own window and thread.
        unsafe {
            let tid = GetWindowThreadProcessId(dialog as HWND, std::ptr::null_mut());
            let mut gi: GUITHREADINFO = std::mem::zeroed();
            gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
            assert_ne!(GetGUIThreadInfo(tid, &mut gi), 0, "GetGUIThreadInfo");
            gi.hwndFocus as isize
        }
    })
    .join()
    .unwrap()
}

/// Keystroke redirection (review-072a-rr1 MED 1): focus starts on Cancel, Cancel is the
/// default button, keys type nothing until the dialog has been active for a second, every
/// re-activation and every entry focus clears the entry and restarts that second, and Enter
/// in the entry doesn't submit even with the right fingerprint typed. Keys are counted as
/// hardware here; the hardware check itself is tested above and by the attack test.
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_resists_keystroke_redirection() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let _hw = KeysAreHardware::on();
    let mut seen = Vec::new();
    let dh = desk.h as isize;
    let (allowed, open, _) = attacked(&desk, |h| {
        let (dlg, e) = (h.dialog as HWND, h.entry as HWND);
        seen.push(("focus starts on Cancel", focus_of(dh, h.dialog) == h.cancel));
        // SAFETY: plain messages to the test's own windows.
        let def = unsafe { SendMessageW(dlg, DM_GETDEFID, 0, 0) };
        seen.push(("Cancel is the default button", def == ((DC_HASDEFID as isize) << 16 | 2)));
        send_keys(e, FP);
        seen.push(("keys at once type nothing", imp::typed_len() == 0));
        std::thread::sleep(Duration::from_millis(1100));
        send_keys(e, FP);
        seen.push(("keys after a second type", imp::typed_len() == 10));
        // Enter in the entry, sent and posted, with the right fingerprint typed.
        unsafe {
            SendMessageW(e, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
            PostMessageW(e, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
            PostMessageW(e, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
        }
        std::thread::sleep(Duration::from_millis(300));
        seen.push(("Enter in the entry doesn't submit", imp::status_text().is_empty() && unsafe { IsWindow(dlg) } != 0));
        seen.push(("Enter typed nothing either", imp::typed_len() == 10));
        // A re-activation clears it, restarts the second and puts focus back on Cancel
        // (moved first with a posted Tab, which the dialog manager acts on: to the entry,
        // since Allow is no tab stop; that focus clears the entry too).
        unsafe {
            PostMessageW(h.cancel as HWND, WM_KEYDOWN, VK_TAB as usize, 0x000F_0001);
            PostMessageW(h.cancel as HWND, WM_KEYUP, VK_TAB as usize, 0xC00F_0001u32 as isize);
        }
        std::thread::sleep(Duration::from_millis(200));
        seen.push(("a posted Tab moved focus to the entry, never Allow", focus_of(dh, h.dialog) == h.entry && imp::typed_len() == 0));
        std::thread::sleep(Duration::from_millis(1100));
        send_keys(e, FP);
        seen.push(("a second later the keys type again", imp::typed_len() == 10));
        unsafe { SendMessageW(dlg, WM_ACTIVATE, WA_ACTIVE as usize, 0) };
        seen.push(("re-activation puts focus on Cancel", focus_of(dh, h.dialog) == h.cancel));
        seen.push(("re-activation clears", imp::typed_len() == 0));
        send_keys(e, FP);
        seen.push(("keys right after re-activation type nothing", imp::typed_len() == 0));
        std::thread::sleep(Duration::from_millis(1100));
        send_keys(e, "1V9");
        seen.push(("a second after re-activation they type", imp::typed_len() == 3));
        // So does focusing the entry.
        unsafe { SendMessageW(e, WM_SETFOCUS, 0, 0) };
        seen.push(("entry focus clears", imp::typed_len() == 0));
        send_keys(e, FP);
        seen.push(("keys right after entry focus type nothing", imp::typed_len() == 0));
        // Deactivated: nothing types, however long.
        unsafe { SendMessageW(dlg, WM_ACTIVATE, WA_INACTIVE as usize, 0) };
        std::thread::sleep(Duration::from_millis(1100));
        send_keys(e, FP);
        seen.push(("keys while inactive type nothing", imp::typed_len() == 0));
    });
    for (what, ok) in &seen {
        assert!(*ok, "{what}: {seen:?}");
    }
    assert_eq!(seen.len(), 15);
    assert!(!allowed, "it enrolled");
    assert!(open, "the dialog closed");
}

/// The click filter: only a mouse or touchpad with IMO_HARDWARE, when the system could say.
#[test]
fn only_hardware_clicks_are_accepted() {
    assert!(imp::accepts_click(true, IMDT_MOUSE, IMO_HARDWARE));
    assert!(imp::accepts_click(true, IMDT_TOUCHPAD, IMO_HARDWARE));
    for o in [IMO_INJECTED, IMO_SYSTEM, IMO_UNAVAILABLE] {
        assert!(!imp::accepts_click(true, IMDT_MOUSE, o), "origin {o}");
    }
    for d in [IMDT_UNAVAILABLE, IMDT_KEYBOARD, IMDT_TOUCH, IMDT_PEN] {
        assert!(!imp::accepts_click(true, d, IMO_HARDWARE), "device {d}");
    }
    assert!(!imp::accepts_click(false, IMDT_MOUSE, IMO_HARDWARE), "an unknown source");
}

/// Counts every click on Allow (and the entry) as hardware for one test; off on drop.
struct ClicksAreHardware;

impl ClicksAreHardware {
    fn on() -> ClicksAreHardware {
        imp::TEST_CLICKS_ARE_HARDWARE.store(true, std::sync::atomic::Ordering::SeqCst);
        ClicksAreHardware
    }
}

impl Drop for ClicksAreHardware {
    fn drop(&mut self) {
        imp::TEST_CLICKS_ARE_HARDWARE.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A left click (down and up) at (x, y) in a window's client area, posted or sent.
fn click(w: HWND, x: i32, y: i32, post: bool) {
    let lp = ((y as isize) << 16) | (x as isize & 0xffff);
    // SAFETY: plain messages to the test's own window.
    unsafe {
        if post {
            PostMessageW(w, WM_LBUTTONDOWN, 1, lp); // MK_LBUTTON
            PostMessageW(w, WM_LBUTTONUP, 0, lp);
        } else {
            SendMessageW(w, WM_LBUTTONDOWN, 1, lp);
            SendMessageW(w, WM_LBUTTONUP, 0, lp);
        }
    }
}

/// Review-072d MED: with the right fingerprint typed, nothing but a hardware click on Allow
/// submits: BM_CLICK, WM_COMMAND (Allow's id and IDOK, sent and posted), posted and sent
/// mouse clicks and Space on Allow all leave it unsubmitted (the status line stays
/// empty: `submit` never ran). Moving the dialog or resizing Allow clears the entry. Then,
/// with clicks counted as hardware, a button-up alone or one off the button does nothing,
/// and a down plus up on Allow enrols (so this drives the real path).
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_acts_only_on_a_hardware_click() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let _hw = KeysAreHardware::on();
    let mut seen = Vec::new();
    let dh = desk.h as isize;
    let (allowed, open, _) = attacked(&desk, |h| {
        let (dlg, e, a) = (h.dialog as HWND, h.entry as HWND, h.allow as HWND);
        let type_fp = || {
            std::thread::sleep(Duration::from_millis(1100));
            send_keys(e, FP);
            imp::typed_len() == 10
        };
        click(e, 5, 5, true);
        std::thread::sleep(Duration::from_millis(200));
        seen.push(("a posted click doesn't focus the entry", focus_of(dh, h.dialog) == h.cancel));
        seen.push(("typed", type_fp()));
        // SAFETY: plain messages to the test's own windows.
        unsafe {
            SendMessageW(a, 0x00F5, 0, 0); // BM_CLICK
            PostMessageW(a, 0x00F5, 0, 0);
            for id in [101usize, 1] {
                SendMessageW(dlg, WM_COMMAND, id, h.allow);
                PostMessageW(dlg, WM_COMMAND, id, h.allow);
            }
            // Space (Enter goes to the default button, Cancel).
            let vk = VK_SPACE as usize;
            PostMessageW(a, WM_KEYDOWN, vk, 0x0039_0001);
            PostMessageW(a, WM_KEYUP, vk, 0xC039_0001u32 as isize);
            SendMessageW(a, WM_KEYDOWN, vk, 0x0039_0001);
            SendMessageW(a, WM_KEYUP, vk, 0xC039_0001u32 as isize);
        }
        click(a, 10, 10, true);
        click(a, 10, 10, false);
        std::thread::sleep(Duration::from_millis(300));
        seen.push(("no programmatic press submitted", imp::status_text().is_empty() && unsafe { IsWindow(dlg) } != 0 && imp::typed_len() == 10));
        // Moves clear what's typed.
        unsafe { SetWindowPos(dlg, std::ptr::null_mut(), 5, 5, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        seen.push(("moving the dialog clears", imp::typed_len() == 0));
        seen.push(("typed again", type_fp()));
        unsafe { SetWindowPos(a, std::ptr::null_mut(), 0, 0, 470, 290, SWP_NOZORDER | SWP_NOACTIVATE) };
        seen.push(("resizing Allow clears", imp::typed_len() == 0));
        unsafe { SetWindowPos(a, std::ptr::null_mut(), 350, 206, 90, 30, SWP_NOZORDER | SWP_NOACTIVATE) };
        seen.push(("typed once more", type_fp()));
        // Clicks counted as hardware from here.
        let _clicks = ClicksAreHardware::on();
        let hw = |on: bool| imp::TEST_CLICKS_ARE_HARDWARE.store(on, std::sync::atomic::Ordering::SeqCst);
        // SAFETY: plain messages to the test's own window.
        unsafe {
            SendMessageW(a, WM_LBUTTONUP, 0, (10 << 16) | 10); // an up alone
            SendMessageW(a, WM_LBUTTONDOWN, 1, (10 << 16) | 10);
            SendMessageW(a, WM_LBUTTONUP, 0, (10 << 16) | 500); // off the button
            SendMessageW(a, WM_LBUTTONDOWN, 1, (10 << 16) | 10);
            hw(false);
            SendMessageW(a, WM_LBUTTONUP, 0, (10 << 16) | 10); // a program's up after a real down
            hw(true);
        }
        seen.push(("an up alone, one off the button, or a program's up submits nothing", imp::status_text().is_empty() && unsafe { IsWindow(dlg) } != 0));
        click(a, 10, 10, false);
    });
    for (what, ok) in &seen {
        assert!(*ok, "{what}: {seen:?}");
    }
    assert_eq!(seen.len(), 8);
    assert!(allowed, "a (test-)hardware click on Allow with the right fingerprint didn't enrol");
    assert!(!open, "the dialog stayed open after enrolling");
}

/// The test guard: no opt-in, no dialog; on the input desktop, no dialog; on a hidden
/// desktop, yes. (No window is opened here.)
#[test]
fn test_dialogs_never_open_on_the_users_desktop() {
    assert!(imp::ui_tests_on(None).is_err());
    assert!(imp::ui_tests_on(Some("1")).is_err());
    assert!(imp::ui_tests_on(Some("hidden")).is_ok());
    // This test thread is on the user's desktop.
    assert!(imp::off_input_desktop().is_err(), "the guard let a test thread on the input desktop open the dialog");
    assert!(imp::test_may_open_with(Some("hidden")).is_err(), "opted in, but on the input desktop");
    assert!(imp::test_may_open().is_err(), "ask's guard, on the input desktop");
    let desk = HiddenDesktop::new();
    let h = desk.h as isize;
    let on_hidden = std::thread::spawn(move || {
        HiddenDesktop::enter(h);
        (imp::off_input_desktop(), imp::test_may_open_with(Some("hidden")), imp::test_may_open_with(None))
    })
    .join()
    .unwrap();
    assert!(on_hidden.0.is_ok() && on_hidden.1.is_ok(), "a hidden desktop was refused: {on_hidden:?}");
    assert!(on_hidden.2.is_err(), "a hidden desktop without the opt-in");
}

/// `ask` checks the guard before anything else (so removing the call fails a test, without
/// ever opening a window to find out).
#[test]
fn ask_checks_the_test_guard_first() {
    let src = include_str!("../native_allow.rs");
    let body = &src[src.find("pub fn ask(a: &Ask").expect("ask")..];
    let mut lines = body.lines().skip(1).map(str::trim);
    assert_eq!(lines.next(), Some("#[cfg(test)]"), "ask must start with the test guard");
    assert_eq!(lines.next(), Some("if let Err(e) = test_may_open() {"), "ask must start with the test guard");
    assert_eq!(lines.next(), Some("panic!(\"{e}\");"), "the test guard must stop ask");
}

/// Everything another thread or process can do to type into the entry or press Allow:
/// WM_KEYDOWN of the right keys (sent and posted), WM_CHAR, WM_IME_CHAR, WM_UNICHAR,
/// WM_SETTEXT, WM_PASTE, EM_REPLACESEL, UIA Value and MSAA put_accValue on the entry, then
/// BM_CLICK, UIA Invoke and WM_COMMAND IDOK on Allow, then WM_SETTEXT on the title, the
/// warning and the status line. Nothing gets typed, nothing enrols and no text changes.
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_refuses_typing_from_other_threads_and_processes() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let out_file = std::env::temp_dir().join(format!("{}.txt", desk.name));
    let mut status = String::new();
    let mut texts = [String::new(), String::new(), String::new()];
    let mut before = texts.clone();
    let (allowed, open, typed) = attacked(&desk, |h| {
        before = [h.dialog, h.warning, h.status].map(|w| window_text(w as HWND));
        // Another thread of this process first.
        let e = h.entry as HWND;
        let keys: Vec<u16> = FP.bytes().filter(|b| *b != b'-').map(|b| b as u16).collect();
        let text = wide(FP);
        // SAFETY: plain messages to the test's own windows; the string outlives the sends.
        unsafe {
            for &k in &keys {
                SendMessageW(e, WM_KEYDOWN, k as usize, 1);
            }
            for &k in &keys {
                PostMessageW(e, WM_KEYDOWN, k as usize, 1);
                PostMessageW(e, WM_CHAR, k as usize, 1);
                PostMessageW(e, WM_IME_CHAR, k as usize, 1);
                SendMessageW(e, WM_UNICHAR, k as usize, 1);
            }
            SendMessageW(e, WM_SETTEXT, 0, text.as_ptr() as isize);
            SendMessageW(e, 0x00C2, 1, text.as_ptr() as isize); // EM_REPLACESEL
            SendMessageW(e, WM_PASTE, 0, 0);
            std::thread::sleep(Duration::from_millis(200));
            SendMessageW(h.allow as HWND, 0x00F5, 0, 0); // BM_CLICK
            SendMessageW(h.dialog as HWND, WM_COMMAND, 1, h.allow); // IDOK
            SendMessageW(h.dialog as HWND, WM_COMMAND, 101, h.allow); // Allow's own id
        }
        let args = format!("{} {} {} {} {} {} *>&1 | Out-File -Encoding utf8 '{}'", h.dialog, h.entry, h.allow, h.warning, h.status, FP, out_file.display());
        drop(Helper::start(&desk, "allow_attack.ps1", &args, 90_000));
        std::thread::sleep(Duration::from_millis(300));
        status = imp::status_text();
        texts = [h.dialog, h.warning, h.status].map(|w| window_text(w as HWND));
    });
    let out = std::fs::read_to_string(&out_file).unwrap_or_default().replace('\u{feff}', "");
    let _ = std::fs::remove_file(&out_file);
    assert_eq!(typed, 0, "a message from another thread or process typed into the entry:\n{out}");
    assert!(!allowed, "a message from another thread or process enrolled it:\n{out}");
    assert!(open, "the dialog closed during the attack:\n{out}");
    // Not even a wrong-fingerprint submit: no BM_CLICK, UIA Invoke or WM_COMMAND reached it.
    assert_eq!(status, "", "a press from another thread or process submitted:\n{out}");
    // Its WM_SETTEXT on the title, the warning and the status line changed nothing.
    assert_eq!(texts, before, "another process rewrote the dialog's text:
{out}");
    assert!(before[0].starts_with("Orchestrator") && before[1].contains("Type only what your phone shows") && before[2].is_empty(), "{before:?}");
    for step in ["send_keys", "post_keys", "chars", "settext", "paste", "uia_value", "msaa_value", "bm_click", "uia_invoke", "idok", "settitle"] {
        assert!(out.contains(&format!("ok {step}")), "step {step} didn't run:\n{out}");
    }
    assert!(out.contains("value_pattern=False"), "the entry exposes a UIA Value pattern:\n{out}");
}

/// Enter on open doesn't submit (no "isn't this pairing's fingerprint"), enrols nothing,
/// and the dialog stays open for the user.
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_enter_on_open_does_not_allow() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let mut status = String::new();
    let (allowed, open, _) = attacked(&desk, |h| {
        // SAFETY: posted messages to the test's own windows.
        unsafe {
            PostMessageW(h.entry as HWND, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
            PostMessageW(h.entry as HWND, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
        }
        std::thread::sleep(Duration::from_millis(300));
        status = imp::status_text();
    });
    assert_eq!(status, "", "Enter on open submitted");
    assert!(!allowed, "Enter on open enrolled it");
    assert!(open, "Enter on open closed the dialog");
}

/// The dialog really is on the hidden desktop, not the user's (a guard for the guard).
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn the_test_dialog_is_not_on_the_users_desktop() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let cls = wide("OrchestratorAllowDialog");
    let mut found = std::ptr::null_mut();
    let _ = attacked(&desk, |_| {
        // SAFETY: a lookup by class name on this thread's desktop, the user's, while the
        // test dialog is open on the hidden one.
        found = unsafe { FindWindowW(cls.as_ptr(), std::ptr::null()) };
    });
    assert!(found.is_null(), "a test dialog is on the user's desktop");
}

/// Only this file builds a HardwareAllow, and enrolment needs one for `decide`.
#[test]
fn hardware_allow_is_built_only_here() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let rel = p.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
                let s = std::fs::read_to_string(&p).unwrap();
                if !rel.starts_with("native_allow") {
                    assert!(!s.contains("HardwareAllow {"), "{rel} builds a HardwareAllow");
                }
            }
        }
    }
}

/// Turns the 100 ms cover timer off for one test (see `TEST_NO_COVER_TIMER`); on on drop.
struct NoCoverTimer;

impl NoCoverTimer {
    fn on() -> NoCoverTimer {
        imp::TEST_NO_COVER_TIMER.store(true, std::sync::atomic::Ordering::SeqCst);
        NoCoverTimer
    }
}

impl Drop for NoCoverTimer {
    fn drop(&mut self) {
        imp::TEST_NO_COVER_TIMER.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Is `w` above `dialog` in z-order? Asked from a thread on the hidden desktop.
fn is_above(desk: isize, dialog: isize, w: isize) -> bool {
    std::thread::spawn(move || {
        HiddenDesktop::enter(desk);
        let mut h = dialog as HWND;
        while !h.is_null() {
            // SAFETY: a plain z-order query.
            h = unsafe { GetWindow(h, GW_HWNDPREV) };
            if h as isize == w {
                return true;
            }
        }
        false
    })
    .join()
    .unwrap()
}

/// Poll `f` until it holds or `limit` passes; returns how long it took (None: never).
fn within(limit: Duration, f: impl Fn() -> bool) -> Option<Duration> {
    let t0 = std::time::Instant::now();
    while t0.elapsed() < limit {
        if f() {
            return Some(t0.elapsed());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

/// Review-072a-rr3 MED: a topmost, click-through, nearly transparent window from **another
/// process** (tests/allow_overlay.ps1, on the same hidden desktop) over the dialog counts as
/// a move: the 100 ms timer clears the entry with no key or click, the status line says so,
/// keys type nothing and a click submits nothing while it's there, and a click within a
/// second after it goes submits nothing even with the right text in the entry (the quiet
/// rule on its own). A second later, retyped, a click enrols. This process's own window
/// over the dialog doesn't count (by design: only another process's does).
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_treats_a_cover_from_another_process_as_a_move() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let _hw = KeysAreHardware::on();
    let mut seen = Vec::new();
    let dh = desk.h as isize;
    let out_file = std::env::temp_dir().join(format!("{}-overlay.txt", desk.name));
    let stop_file = std::env::temp_dir().join(format!("{}-overlay.stop", desk.name));
    let (allowed, open, _) = attacked(&desk, |h| {
        let (dlg, e, a) = (h.dialog as HWND, h.entry as HWND, h.allow as HWND);
        let type_fp = || {
            std::thread::sleep(Duration::from_millis(1100));
            send_keys(e, FP);
            imp::typed_len() == 10
        };
        seen.push(("typed", type_fp()));
        // This process's own topmost window over the dialog, from another thread.
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (w_tx, w_rx) = mpsc::channel::<isize>();
        let dlg_i = h.dialog;
        let own = std::thread::spawn(move || {
            HiddenDesktop::enter(dh);
            // SAFETY: a window of this thread, destroyed before it ends.
            unsafe {
                let mut r: windows_sys::Win32::Foundation::RECT = std::mem::zeroed();
                GetWindowRect(dlg_i as HWND, &mut r);
                let cls = wide("STATIC");
                let w = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, cls.as_ptr(), cls.as_ptr(), WS_POPUP,
                    r.left, r.top, r.right - r.left, r.bottom - r.top, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                SetLayeredWindowAttributes(w, 0, 1, LWA_ALPHA);
                ShowWindow(w, SW_SHOWNOACTIVATE);
                w_tx.send(w as isize).unwrap();
                let mut m: MSG = std::mem::zeroed();
                while stop_rx.recv_timeout(Duration::from_millis(5)).is_err() {
                    while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&m);
                    }
                }
                DestroyWindow(w);
            }
        });
        let own_w = w_rx.recv_timeout(Duration::from_secs(10)).expect("own window");
        std::thread::sleep(Duration::from_millis(300));
        seen.push(("this process's own window over it doesn't count", is_above(dh, h.dialog, own_w) && imp::typed_len() == 10 && imp::status_text().is_empty()));
        stop_tx.send(()).unwrap();
        own.join().unwrap();
        // Another process's.
        let args = format!("{} '{}' '{}' 60", h.dialog, out_file.display(), stop_file.display());
        let helper = Helper::start(&desk, "allow_overlay.ps1", &args, 10_000);
        let read_ov = || {
            let s = std::fs::read_to_string(&out_file).ok()?;
            s.trim_start_matches('\u{feff}').strip_prefix("overlay=")?.trim().parse::<isize>().ok()
        };
        within(Duration::from_secs(60), || read_ov().is_some()).expect("the overlay process showed its window");
        let ov = read_ov().unwrap();
        let took = within(Duration::from_millis(1000), || imp::typed_len() == 0);
        seen.push(("the overlay is above the dialog", is_above(dh, h.dialog, ov)));
        seen.push(("the timer alone clears the entry within 300 ms of the cover", took.is_some_and(|t| t < Duration::from_millis(300))));
        seen.push(("the status line says it's covered", imp::status_text().contains("covering")));
        seen.push(("keys type nothing while covered", !type_fp()));
        let _clicks = ClicksAreHardware::on();
        imp::test_set_typed(FP);
        click(a, 10, 10, false);
        std::thread::sleep(Duration::from_millis(50));
        // SAFETY: reading the test's own window's state.
        seen.push(("a click while covered submits nothing", unsafe { IsWindow(dlg) } != 0 && !imp::status_text().contains("isn't")));
        // SAFETY: hiding the other process's window (it pumps messages).
        unsafe { SetWindowPos(ov as HWND, std::ptr::null_mut(), 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        seen.push(("gone: the status line clears", within(Duration::from_millis(500), || imp::status_text().is_empty()).is_some()));
        imp::test_set_typed(FP);
        click(a, 10, 10, false);
        std::thread::sleep(Duration::from_millis(50));
        seen.push(("a click within a second after the cover submits nothing", unsafe { IsWindow(dlg) } != 0 && imp::status_text().contains("a moment ago")));
        seen.push(("a second later the keys type again", type_fp()));
        let _ = std::fs::write(&stop_file, "stop");
        drop(helper);
        click(a, 10, 10, false);
    });
    let _ = std::fs::remove_file(&out_file);
    let _ = std::fs::remove_file(&stop_file);
    for (what, ok) in &seen {
        assert!(*ok, "{what}: {seen:?}");
    }
    assert_eq!(seen.len(), 10);
    assert!(allowed, "a (test-)hardware click a second after the cover went, retyped, didn't enrol");
    assert!(!open);
}

/// Each check on its own, with the 100 ms timer off: a key, Allow's button-down and its
/// button-up each find the dialog covered by themselves when it's made see-through
/// (`WS_EX_LAYERED`, or `WS_EX_TRANSPARENT` on the entry) or shaped (`SetWindowRgn`), or when
/// the warning is hidden (which also counts as a move at once). Done from another thread
/// of this process, which can change these windows as another process could.
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_checks_for_a_cover_on_keys_and_clicks() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let _hw = KeysAreHardware::on();
    let _clicks = ClicksAreHardware::on();
    let _nt = NoCoverTimer::on();
    let mut seen = Vec::new();
    let (allowed, open, _) = attacked(&desk, |h| {
        let (dlg, e, a) = (h.dialog as HWND, h.entry as HWND, h.allow as HWND);
        let type_fp = || {
            std::thread::sleep(Duration::from_millis(1100));
            send_keys(e, FP);
            imp::typed_len() == 10
        };
        let ex = |w: HWND, bit: u32, on: bool| {
            // SAFETY: a style change on the test's own window.
            unsafe {
                let s = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
                SetWindowLongPtrW(w, GWL_EXSTYLE, (if on { s | bit } else { s & !bit }) as isize);
            }
        };
        let lp = (10 << 16) | 10;
        // SAFETY (all blocks below): plain messages, region and show changes on the test's
        // own windows.
        seen.push(("typed", type_fp()));
        ex(dlg, WS_EX_LAYERED, true);
        std::thread::sleep(Duration::from_millis(300));
        seen.push(("with no timer, nothing clears by itself", imp::typed_len() == 10));
        send_keys(e, "1");
        seen.push(("a key while the dialog is layered clears", imp::typed_len() == 0));
        ex(dlg, WS_EX_LAYERED, false);
        seen.push(("typed again", type_fp()));
        ex(dlg, WS_EX_LAYERED, true);
        unsafe { SendMessageW(a, WM_LBUTTONDOWN, 1, lp) };
        seen.push(("a press while layered clears", imp::typed_len() == 0));
        unsafe { SendMessageW(a, WM_LBUTTONUP, 0, lp) };
        ex(dlg, WS_EX_LAYERED, false);
        seen.push(("typed once more", type_fp()));
        unsafe { SendMessageW(a, WM_LBUTTONDOWN, 1, lp) };
        ex(dlg, WS_EX_LAYERED, true);
        unsafe { SendMessageW(a, WM_LBUTTONUP, 0, lp) };
        seen.push(("an up while layered clears and submits nothing", imp::typed_len() == 0 && unsafe { IsWindow(dlg) } != 0 && !imp::status_text().contains("isn't")));
        ex(dlg, WS_EX_LAYERED, false);
        seen.push(("typed (region)", type_fp()));
        unsafe { windows_sys::Win32::Graphics::Gdi::SetWindowRgn(dlg, windows_sys::Win32::Graphics::Gdi::CreateRectRgn(0, 0, 400, 260), 1) };
        seen.push(("a region alone clears nothing (no timer)", imp::typed_len() == 10));
        send_keys(e, "1");
        seen.push(("a key while shaped clears", imp::typed_len() == 0));
        unsafe { windows_sys::Win32::Graphics::Gdi::SetWindowRgn(dlg, std::ptr::null_mut(), 1) };
        seen.push(("typed (entry click-through)", type_fp()));
        ex(e, WS_EX_TRANSPARENT, true);
        send_keys(e, "1");
        seen.push(("a key while the entry is click-through clears", imp::typed_len() == 0));
        ex(e, WS_EX_TRANSPARENT, false);
        seen.push(("typed (warning)", type_fp()));
        unsafe { ShowWindow(h.warning as HWND, SW_HIDE) };
        seen.push(("hiding the warning clears at once", imp::typed_len() == 0));
        seen.push(("keys type nothing while the warning is hidden", !type_fp()));
        unsafe { ShowWindow(h.warning as HWND, SW_SHOWNA) };
        seen.push(("shown again, keys type", type_fp()));
    });
    for (what, ok) in &seen {
        assert!(*ok, "{what}: {seen:?}");
    }
    assert_eq!(seen.len(), 16);
    assert!(!allowed, "it enrolled");
    assert!(open, "the dialog closed");
}
