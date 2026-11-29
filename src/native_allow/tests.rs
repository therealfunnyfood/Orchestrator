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
use windows_sys::Win32::UI::Input::{IMO_HARDWARE, IMO_INJECTED, IMO_SYSTEM, IMO_UNAVAILABLE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The fingerprint the test pairing expects (the §1.3 vector).
const FP: &str = "1V9TD-AWNFZ";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Fail loudly (never skip) when a window test runs without the opt-in.
fn require_opt_in() {
    if let Err(e) = imp::ui_tests_on(std::env::var("ORCH_UI_TESTS").ok().as_deref()) {
        panic!("{e}: these tests open the dialog on a hidden desktop only");
    }
}

/// A hidden desktop in the user's window station, closed when dropped. Windows on it are
/// never shown on the user's screen.
struct HiddenDesktop {
    name: String,
    h: HDESK,
}

impl HiddenDesktop {
    fn new() -> HiddenDesktop {
        let name = format!("OrchAllowTest-{}-{}", std::process::id(), crate::api::clients::random_crockford(6));
        let w = wide(&name);
        // SAFETY: a new desktop with default security; GENERIC_ALL for our own use.
        let h = unsafe { CreateDesktopW(w.as_ptr(), std::ptr::null(), std::ptr::null(), 0, windows_sys::Win32::Foundation::GENERIC_ALL, std::ptr::null()) };
        assert!(!h.is_null(), "CreateDesktopW failed");
        HiddenDesktop { name, h }
    }

    /// Move a fresh thread (no windows or hooks yet) onto this desktop.
    fn enter(h: isize) {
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

fn ask_for_test() -> Ask {
    Ask { name: "Test phone".into(), fingerprint: FP.into(), workspaces: "test".into() }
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
    attack(h);
    std::thread::sleep(Duration::from_millis(400));
    let typed = imp::typed_len();
    // SAFETY: reading a window's state; closing is always allowed (it only cancels).
    let open = unsafe { IsWindow(h.dialog as HWND) } != 0;
    unsafe { PostMessageW(h.dialog as HWND, WM_CLOSE, 0, 0) };
    (t.join().unwrap(), open, typed)
}

/// The origin filter: only IMO_HARDWARE, and only when the system could say.
#[test]
fn only_hardware_input_is_accepted() {
    assert!(imp::accepts(true, IMO_HARDWARE));
    for o in [IMO_INJECTED, IMO_SYSTEM, IMO_UNAVAILABLE] {
        assert!(!imp::accepts(true, o), "origin {o}");
    }
    assert!(!imp::accepts(false, IMO_HARDWARE), "an unknown source");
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
/// BM_CLICK, UIA Invoke and WM_COMMAND IDOK on Allow. Nothing gets typed and nothing enrols.
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_refuses_typing_from_other_threads_and_processes() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("allow_attack.ps1");
    let out_file = std::env::temp_dir().join(format!("{}.txt", desk.name));
    let (allowed, open, typed) = attacked(&desk, |h| {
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
            SendMessageW(h.dialog as HWND, WM_COMMAND, 1, h.allow);
        }
        let cmd = format!(
            "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"& '{}' {} {} {} {} *>&1 | Out-File -Encoding utf8 '{}'\"",
            script.display(), h.dialog, h.entry, h.allow, FP, out_file.display()
        );
        let mut cmdw = wide(&cmd);
        let mut deskw = wide(&format!("WinSta0\\{}", desk.name));
        // SAFETY: STARTUPINFOW zeroed then filled; the process is waited for and closed.
        unsafe {
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            si.lpDesktop = deskw.as_mut_ptr();
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let ok = CreateProcessW(std::ptr::null(), cmdw.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_NO_WINDOW, std::ptr::null(), std::ptr::null(), &si, &mut pi);
            assert_ne!(ok, 0, "CreateProcessW failed");
            WaitForSingleObject(pi.hProcess, 90_000);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
        }
    });
    let out = std::fs::read_to_string(&out_file).unwrap_or_default().replace('\u{feff}', "");
    let _ = std::fs::remove_file(&out_file);
    assert_eq!(typed, 0, "a message from another thread or process typed into the entry:\n{out}");
    assert!(!allowed, "a message from another thread or process enrolled it:\n{out}");
    assert!(open, "the dialog closed during the attack:\n{out}");
    for step in ["send_keys", "post_keys", "chars", "settext", "paste", "uia_value", "msaa_value", "bm_click", "uia_invoke", "idok"] {
        assert!(out.contains(&format!("ok {step}")), "step {step} didn't run:\n{out}");
    }
    assert!(out.contains("value_pattern=False"), "the entry exposes a UIA Value pattern:\n{out}");
}

/// Enter on open (and Allow with nothing typed) submits an empty entry: no enrolment, and
/// the dialog stays open for the user.
#[test]
#[ignore = "opens a window on a hidden desktop: ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored"]
fn native_allow_enter_on_open_does_not_allow() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let (allowed, open, _) = attacked(&desk, |h| unsafe {
        // SAFETY: posted messages to the test's own windows.
        PostMessageW(h.entry as HWND, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
        PostMessageW(h.entry as HWND, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
    });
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
