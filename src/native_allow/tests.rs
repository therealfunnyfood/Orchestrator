//! The native Allow refuses every non-hardware press (design §8 0.7.2, X1).
//!
//! These tests never touch the user's screen. The dialog runs on a separate, hidden desktop
//! made for the test (`CreateDesktopW`, then `SetThreadDesktop` on the dialog's own
//! thread), and the attacking PowerShell process is started on that same hidden desktop.
//! Nothing is shown, nothing takes focus on the user's desktop, and nothing calls
//! SendInput: injected input can only target the user's real input desktop, so the
//! SendInput case is covered by the origin filter's own test (`accepts`: IMO_INJECTED is
//! refused) and by the release checklist's manual step. A real click is manual too.

use super::*;
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, SetThreadDesktop, HDESK};
use windows_sys::Win32::System::Threading::{CreateProcessW, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW};
use windows_sys::Win32::UI::Input::{IMO_HARDWARE, IMO_INJECTED, IMO_SYSTEM, IMO_UNAVAILABLE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_RETURN, VK_SPACE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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
}

impl Drop for HiddenDesktop {
    fn drop(&mut self) {
        // SAFETY: our own desktop; no thread of ours is left on it.
        unsafe { CloseDesktop(self.h) };
    }
}

fn ask_for_test() -> Ask {
    Ask { name: "Test phone".into(), fingerprint: "AAAAA-BBBBB".into(), workspaces: "test".into() }
}

/// Open the dialog on its own thread on `desk`; run `attack` with its windows; close it.
/// Returns whether Allow acted, and whether the dialog was still open after the attack.
fn attacked(desk: &HiddenDesktop, wait_enable: bool, attack: impl FnOnce(Handles)) -> (bool, bool) {
    let (tx, rx) = mpsc::channel();
    let h = desk.h as isize;
    let t = std::thread::spawn(move || {
        // SAFETY: a fresh thread with no windows or hooks yet, so it may change desktop.
        let ok = unsafe { SetThreadDesktop(h as HDESK) } != 0;
        assert!(ok, "SetThreadDesktop failed: the dialog would open on the user's desktop");
        ask(&ask_for_test(), |h| tx.send(h).unwrap()).is_some()
    });
    let h = rx.recv_timeout(Duration::from_secs(10)).expect("the dialog opened");
    // SAFETY: reading a window's state.
    if wait_enable {
        std::thread::sleep(Duration::from_millis(ALLOW_DELAY_MS as u64 + 400));
        assert_ne!(unsafe { IsWindowEnabled(h.allow as HWND) }, 0, "Allow is enabled after the delay");
    } else {
        assert_eq!(unsafe { IsWindowEnabled(h.allow as HWND) }, 0, "Allow starts disabled");
    }
    attack(h);
    std::thread::sleep(Duration::from_millis(400));
    // SAFETY: closing is always allowed (WM_CLOSE only cancels).
    let open = unsafe { IsWindow(h.dialog as HWND) } != 0;
    unsafe { PostMessageW(h.dialog as HWND, WM_CLOSE, 0, 0) };
    (t.join().unwrap(), open)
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

/// Everything another process can do, from a PowerShell process on the same hidden
/// desktop: BM_CLICK, UIA Invoke (and Allow has no Invoke pattern), the MSAA default
/// action, SendMessage and PostMessage of the mouse and key messages, and WM_COMMAND /
/// BN_CLICKED (and IDOK) to the parent. Also messages from another thread of this process.
#[test]
fn native_allow_refuses_other_processes() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("allow_attack.ps1");
    let out_file = std::env::temp_dir().join(format!("{}.txt", desk.name));
    let (allowed, open) = attacked(&desk, true, |h| {
        // Another thread of this process first.
        // SAFETY: plain messages to the test's own windows.
        unsafe {
            let a = h.allow as HWND;
            SendMessageW(a, 0x00F5, 0, 0); // BM_CLICK
            SendMessageW(a, WM_LBUTTONDOWN, 1, 0x000A_000A);
            SendMessageW(a, WM_LBUTTONUP, 0, 0x000A_000A);
            PostMessageW(a, WM_KEYDOWN, VK_SPACE as usize, 0x0039_0001);
            PostMessageW(a, WM_KEYUP, VK_SPACE as usize, 0xC039_0001u32 as isize);
            SendMessageW(h.dialog as HWND, WM_COMMAND, 101, a as isize);
        }
        let cmd = format!(
            "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"& '{}' {} {} *>&1 | Out-File -Encoding utf8 '{}'\"",
            script.display(), h.dialog, h.allow, out_file.display()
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
    assert!(!allowed, "a message from another thread or process allowed it:\n{out}");
    assert!(open, "the dialog closed during the attack:\n{out}");
    for step in ["bm_click", "uia", "msaa", "send_mouse", "post_mouse", "send_keys", "post_keys", "bn_clicked"] {
        assert!(out.contains(&format!("ok {step}")), "step {step} didn't run:\n{out}");
    }
    assert!(out.contains("invoke_pattern=False"), "Allow exposes a UIA Invoke pattern:\n{out}");
}

/// Enter on open: focus is on Cancel and Allow is disabled, so Enter (as the dialog's
/// queue gets it) only cancels; and Enter sent to Allow does nothing.
#[test]
fn native_allow_enter_on_open_does_not_allow() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let (allowed, _) = attacked(&desk, false, |h| unsafe {
        // SAFETY: posted messages to the test's own windows.
        PostMessageW(h.cancel as HWND, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
        PostMessageW(h.cancel as HWND, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
        PostMessageW(h.allow as HWND, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
        PostMessageW(h.allow as HWND, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
    });
    assert!(!allowed, "Enter on open allowed it");
}

/// The dialog really is on the hidden desktop, not the user's (a guard for the guard).
#[test]
fn the_test_dialog_is_not_on_the_users_desktop() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let desk = HiddenDesktop::new();
    let cls = wide("OrchestratorAllowDialog");
    let mut found = std::ptr::null_mut();
    let _ = attacked(&desk, false, |_| {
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
