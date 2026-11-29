//! The native Allow refuses every non-hardware press (design §8 0.7.2, X1). Each test opens
//! the real dialog (small, top-most, closed again at once) and attacks it: SendInput, then
//! from another process BM_CLICK, UIA Invoke and the MSAA default action, SendMessage and
//! PostMessage of mouse and key messages, and WM_COMMAND/BN_CLICKED to the parent; and
//! Enter on open. A real click can't be automated: it's a manual step in the checklist.

use super::*;
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn ask_for_test() -> Ask {
    Ask { name: "Test phone".into(), fingerprint: "AAAAA-BBBBB".into(), workspaces: "test".into() }
}

/// Open the dialog on its own thread; run `attack` with its windows; close it; return
/// whether Allow acted, and whether the dialog was still open when the attack ended.
fn attacked(wait_enable: bool, attack: impl FnOnce(Handles)) -> (bool, bool) {
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || ask(&ask_for_test(), |h| tx.send(h).unwrap()).is_some());
    let h = rx.recv_timeout(Duration::from_secs(10)).expect("the dialog opened");
    if wait_enable {
        std::thread::sleep(Duration::from_millis(ALLOW_DELAY_MS as u64 + 400));
        // SAFETY: reading a window's state.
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

fn center(hwnd: isize) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: reading a window's rectangle.
    unsafe { GetWindowRect(hwnd as HWND, &mut r) };
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

fn mouse(flags: u32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } } }
}

/// SendInput: a click on Allow's centre (only if Allow really is the window under that
/// point, so the click can't land anywhere else), and the cursor put back.
#[test]
fn native_allow_refuses_send_input() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (allowed, _) = attacked(true, |h| unsafe {
        let (x, y) = center(h.allow);
        let mut was = POINT { x: 0, y: 0 };
        GetCursorPos(&mut was);
        SetCursorPos(x, y);
        std::thread::sleep(Duration::from_millis(50));
        if WindowFromPoint(POINT { x, y }) == h.allow as HWND {
            let v = [mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)];
            SendInput(2, v.as_ptr(), std::mem::size_of::<INPUT>() as i32);
            std::thread::sleep(Duration::from_millis(200));
        } else {
            eprintln!("native_allow_refuses_send_input: Allow wasn't under the cursor (covered?): click skipped");
        }
        SetCursorPos(was.x, was.y);
        // Injected keys too, if the dialog has the keyboard.
        if GetForegroundWindow() == h.dialog as HWND {
            let v = [key(VK_TAB, false), key(VK_TAB, true), key(VK_SPACE, false), key(VK_SPACE, true), key(VK_RETURN, false), key(VK_RETURN, true)];
            SendInput(v.len() as u32, v.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        }
    });
    assert!(!allowed, "an injected click or key press allowed it");
}

/// Everything another process can send: BM_CLICK, UIA Invoke (and the button has no
/// Invoke pattern), the MSAA default action, SendMessage and PostMessage of the mouse and
/// key messages, WM_COMMAND/BN_CLICKED to the parent.
#[test]
fn native_allow_refuses_other_processes() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("allow_attack.ps1");
    let out = std::sync::Mutex::new(String::new());
    let (allowed, open) = attacked(true, |h| {
        let (x, y) = center(h.allow);
        let _ = (x, y);
        let o = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script)
            .args([h.dialog.to_string(), h.allow.to_string()])
            .output().expect("powershell runs");
        *out.lock().unwrap() = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    });
    let out = out.into_inner().unwrap();
    assert!(!allowed, "a message from another process allowed it:\n{out}");
    assert!(open, "the dialog closed during the attack:\n{out}");
    for step in ["bm_click", "uia", "msaa", "send_mouse", "post_mouse", "send_keys", "post_keys", "bn_clicked"] {
        assert!(out.contains(&format!("ok {step}")), "step {step} didn't run:\n{out}");
    }
    assert!(out.contains("invoke_pattern=False"), "Allow exposes a UIA Invoke pattern:\n{out}");
}

/// Enter on open: focus is on Cancel and Allow is disabled, so Enter only cancels.
#[test]
fn native_allow_enter_on_open_does_not_allow() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (allowed, _) = attacked(false, |h| unsafe {
        if GetForegroundWindow() == h.dialog as HWND {
            let v = [key(VK_RETURN, false), key(VK_RETURN, true)];
            SendInput(2, v.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        }
        // And Enter posted to the focused control, as the dialog's queue would get it.
        let focus = h.cancel as HWND;
        PostMessageW(focus, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
        PostMessageW(focus, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
        PostMessageW(h.allow as HWND, WM_KEYDOWN, VK_RETURN as usize, 0x001C_0001);
        PostMessageW(h.allow as HWND, WM_KEYUP, VK_RETURN as usize, 0xC01C_0001u32 as isize);
    });
    assert!(!allowed, "Enter on open allowed it");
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
