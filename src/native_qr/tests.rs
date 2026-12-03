//! The QR window (design §1.3.1).
//!
//! The pure tests always run. The window tests never touch the user's screen: each is
//! `#[ignore]` and needs `ORCH_UI_TESTS=hidden`, the window opens on a hidden desktop made for
//! the test (`native_allow`'s `HiddenDesktop`), and the window thread refuses to open on the
//! input desktop under test. Nothing sends input. Run them with:
//! `ORCH_UI_TESTS=hidden cargo test native_qr -- --ignored --test-threads=1`.

use super::*;

const LINE: &str = "orch-pair:v1:0123456789ABCDEFGHJKMNPQRS:7Q2M9KX4AB";

#[test]
fn a_paint_shows_the_code_only_when_everything_allows_it() {
    use Painted::*;
    // (affinity ok, answered, iconic, locked, as text) -> painted
    let cases = [
        ((true, false, false, false, false), Code),
        ((true, false, false, false, true), Text),
        ((false, false, false, false, false), Blank),
        ((false, true, true, true, true), Blank),
        ((true, true, false, false, false), Answered),
        ((true, true, false, false, true), Answered),
        ((true, true, true, false, false), Answered),
        ((true, false, true, false, false), Hidden),
        ((true, false, false, true, false), Hidden),
        ((true, false, true, false, true), Hidden),
        ((true, false, false, true, true), Hidden),
    ];
    for ((a, ans, ic, lk, tx), want) in cases {
        assert_eq!(decide(a, ans, ic, lk, tx), want, "{:?}", (a, ans, ic, lk, tx));
    }
}

#[test]
fn the_manual_code_is_never_shaped_like_a_fingerprint() {
    assert_eq!(manual_code("7Q2M9KX4AB"), "ORCH-7Q2M-9KX4-AB");
}

/// Is (r, c) a function module (finders, separators, format, timing, the alignment pattern
/// of versions 2-4, the dark module)?
fn is_function(w: usize, v: usize, r: usize, c: usize) -> bool {
    if (r <= 8 && c <= 8) || (r <= 8 && c >= w - 8) || (r >= w - 8 && c <= 8) || r == 6 || c == 6 {
        return true;
    }
    let a = w - 7;
    v >= 2 && r + 2 >= a && r <= a + 2 && c + 2 >= a && c <= a + 2
}

fn mask(m: usize, i: usize, j: usize) -> bool {
    match m {
        0 => (i + j).is_multiple_of(2),
        1 => i.is_multiple_of(2),
        2 => j.is_multiple_of(3),
        3 => (i + j).is_multiple_of(3),
        4 => (i / 2 + j / 3).is_multiple_of(2),
        5 => (i * j) % 2 + (i * j) % 3 == 0,
        6 => ((i * j) % 2 + (i * j) % 3).is_multiple_of(2),
        _ => ((i + j) % 2 + (i * j) % 3).is_multiple_of(2),
    }
}

/// An independent reader for a version 1-4, error correction M, byte-mode code: unmask
/// (each mask tried; only the right one gives a well-formed stream), read the zigzag,
/// de-interleave the data codewords, and parse one byte segment, its terminator and pads.
fn decode(w: usize, dark: &[bool]) -> Option<String> {
    let v = (w - 17) / 4;
    let (total, data, blocks) = match v {
        1 => (26, 16, 1),
        2 => (44, 28, 1),
        3 => (70, 44, 1),
        4 => (100, 64, 2),
        _ => return None,
    };
    'masks: for m in 0..8 {
        let mut bits = vec![];
        let (mut col, mut up) = (w - 1, true);
        loop {
            if col == 6 {
                col -= 1;
            }
            for k in 0..w {
                let r = if up { w - 1 - k } else { k };
                for c in [col, col - 1] {
                    if !is_function(w, v, r, c) {
                        bits.push(dark[r * w + c] ^ mask(m, r, c));
                    }
                }
            }
            up = !up;
            if col < 2 {
                break;
            }
            col -= 2;
        }
        let cw: Vec<u8> = bits.chunks(8).take(total).map(|b| b.iter().fold(0u8, |a, &x| a << 1 | x as u8)).collect();
        let per = data / blocks;
        let bytes: Vec<u8> = (0..blocks).flat_map(|b| (0..per).map(move |k| (b, k))).map(|(b, k)| cw[k * blocks + b]).collect();
        let bit = |i: usize| (bytes[i / 8] >> (7 - i % 8)) & 1;
        let read = |from: usize, n: usize| (from..from + n).fold(0usize, |a, i| a << 1 | bit(i) as usize);
        if read(0, 4) != 0b0100 {
            continue;
        }
        let n = read(4, 8);
        if 12 + 8 * n + 4 > data * 8 {
            continue;
        }
        let text: Vec<u8> = (0..n).map(|i| read(12 + 8 * i, 8) as u8).collect();
        let end = 12 + 8 * n;
        if read(end, 4) != 0 {
            continue;
        }
        // Then zero bits to a byte boundary, then pads 0xEC, 0x11, ...
        let first_pad = (end + 4).div_ceil(8);
        for (i, &b) in bytes.iter().enumerate().skip(first_pad) {
            if b != [0xEC, 0x11][(i - first_pad) % 2] {
                continue 'masks;
            }
        }
        return String::from_utf8(text).ok();
    }
    None
}

#[test]
fn the_qr_round_trips_to_the_line_in_byte_mode_m_version_4_or_lower() {
    let (w, dark) = modules(LINE).unwrap();
    assert_eq!(LINE.len(), 50);
    assert!(w <= 33, "version above 4: width {w}");
    assert_eq!(w, 33, "a 50-byte line at M is version 4");
    assert_eq!(dark.len(), w * w);
    assert_eq!(decode(w, &dark).as_deref(), Some(LINE));
    // The decoder isn't trivially agreeable: another line decodes to itself, not LINE.
    let other = LINE.replace("7Q2M9KX4AB", "0000000000");
    let (w2, d2) = modules(&other).unwrap();
    assert_eq!(decode(w2, &d2).as_deref(), Some(other.as_str()));
    // A short line picks a smaller version and still round-trips.
    let (w3, d3) = modules("orch").unwrap();
    assert!(w3 < 33);
    assert_eq!(decode(w3, &d3).as_deref(), Some("orch"));
}

#[cfg(windows)]
mod window {
    use super::super::imp::{self, trace};
    use super::super::Painted;
    use super::LINE;
    use crate::native_allow::tests::{require_opt_in, HiddenDesktop};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static SERIAL: Mutex<()> = Mutex::new(());

    struct Win {
        id: u64,
        hwnd: isize,
        ended: Arc<AtomicUsize>,
    }

    fn open_on(desk: &HiddenDesktop) -> Result<Win, String> {
        require_opt_in();
        let id: u64 = rand::random();
        let ended = Arc::new(AtomicUsize::new(0));
        let e = ended.clone();
        let h = desk.h as isize;
        let hwnd = imp::open(id, LINE.into(), crate::store::now() as i64 + 600, Box::new(move || {
            e.fetch_add(1, Ordering::SeqCst);
        }), move || HiddenDesktop::enter(h))?;
        Ok(Win { id, hwnd, ended })
    }

    fn wait(f: impl Fn() -> bool) -> bool {
        for _ in 0..60 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        f()
    }

    fn alive(h: isize) -> bool {
        // SAFETY: a handle check only.
        unsafe { IsWindow(h as HWND) != 0 }
    }

    fn repaint(h: isize) {
        // SAFETY: our own window.
        unsafe { RedrawWindow(h as HWND, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_UPDATENOW) };
    }

    fn last_paint(h: isize) -> Option<Painted> {
        trace::paints(h).last().copied()
    }

    /// Close (as the App does at the end of a pairing) and wait for it to go.
    fn shut(w: &Win) {
        super::super::close(w.id);
        assert!(wait(|| !alive(w.hwnd)), "the window didn't close");
    }

    #[test]
    #[ignore]
    fn it_is_created_hidden_and_shown_only_after_the_affinity_is_read_back() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).expect("the window opened");
        let steps: Vec<(&str, bool)> = trace::STEPS.lock().unwrap().iter().filter(|s| s.0 == w.hwnd).map(|s| (s.1, s.2)).collect();
        assert_eq!(steps, vec![("created", false), ("excluded", false), ("shown", true)]);
        let mut a = 0u32;
        // SAFETY: our window.
        unsafe { GetWindowDisplayAffinity(w.hwnd as HWND, &mut a) };
        assert_eq!(a, WDA_EXCLUDEFROMCAPTURE);
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)), "no code painted: {:?}", trace::paints(w.hwnd));
        shut(&w);
        assert_eq!(w.ended.load(Ordering::SeqCst), 0, "the App's close told the App again");
    }

    #[test]
    #[ignore]
    fn a_failed_affinity_never_shows_a_code() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        trace::FAIL_AFFINITY.store(true, Ordering::SeqCst);
        let r = open_on(&desk);
        assert_eq!(r.err().as_deref(), Some(super::super::CANT_HIDE));
        let steps = trace::STEPS.lock().unwrap().clone();
        let h = steps.iter().rev().find(|s| s.1 == "created").expect("a window was created").0;
        assert!(!steps.iter().any(|s| s.0 == h && s.1 != "created"), "{steps:?}");
        assert!(!steps.iter().any(|s| s.0 == h && s.2), "it was visible");
        assert!(trace::paints(h).is_empty(), "it painted");
        assert!(wait(|| !alive(h)));
    }

    #[test]
    #[ignore]
    fn a_paint_with_the_affinity_cleared_paints_blank_and_ends_the_offer() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).unwrap();
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)));
        // SAFETY: our own window.
        assert_ne!(unsafe { SetWindowDisplayAffinity(w.hwnd as HWND, WDA_NONE) }, 0);
        repaint(w.hwnd);
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Blank)), "{:?}", trace::paints(w.hwnd));
        assert!(wait(|| !alive(w.hwnd)), "it stayed open");
        assert_eq!(w.ended.load(Ordering::SeqCst), 1, "the offer wasn't ended");
    }

    /// WM_PRINT and WM_PRINTCLIENT (what PrintWindow without PW_RENDERFULLCONTENT sends) into
    /// a memory bitmap: every pixel of the client is white (the bitmap starts grey, so the
    /// handler did paint). PrintWindow's own flags are in the L2 capture probe.
    #[test]
    #[ignore]
    fn print_paths_paint_blank() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).unwrap();
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)));
        // SAFETY: a memory DC and DIB section of our own, freed below.
        unsafe {
            let mut rc = std::mem::zeroed();
            GetClientRect(w.hwnd as HWND, &mut rc);
            let (cw, ch) = (rc.right, rc.bottom);
            for how in ["WM_PRINT", "WM_PRINTCLIENT"] {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let mut bi: BITMAPINFO = std::mem::zeroed();
                bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = cw;
                bi.bmiHeader.biHeight = -ch;
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                assert!(!bmp.is_null());
                let old = SelectObject(dc, bmp);
                let px = std::slice::from_raw_parts_mut(bits as *mut u32, (cw * ch) as usize);
                px.fill(0x0080_8080);
                match how {
                    "WM_PRINT" => SendMessageW(w.hwnd as HWND, WM_PRINT, dc as usize, (PRF_CLIENT | PRF_ERASEBKGND) as isize),
                    _ => SendMessageW(w.hwnd as HWND, WM_PRINTCLIENT, dc as usize, PRF_CLIENT as isize),
                };
                let non_white = px.iter().filter(|&&p| p & 0x00FF_FFFF != 0x00FF_FFFF).count();
                SelectObject(dc, old);
                DeleteObject(bmp);
                DeleteDC(dc);
                assert_eq!(non_white, 0, "{how}: {non_white} pixels aren't blank");
            }
        }
        shut(&w);
    }

    #[test]
    #[ignore]
    fn minimised_or_locked_it_paints_no_code() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).unwrap();
        let h = w.hwnd as HWND;
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)));
        // SAFETY: our own window on a hidden desktop.
        unsafe {
            let from = trace::paints(w.hwnd).len();
            ShowWindow(h, SW_MINIMIZE);
            repaint(w.hwnd);
            std::thread::sleep(Duration::from_millis(300));
            assert!(!trace::paints(w.hwnd)[from..].contains(&Painted::Code), "minimised: {:?}", trace::paints(w.hwnd));
            ShowWindow(h, SW_RESTORE);
            assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)), "not back after restore");
            SendMessageW(h, WM_WTSSESSION_CHANGE, 0x7, 0);
            repaint(w.hwnd);
            assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Hidden)), "locked: {:?}", trace::paints(w.hwnd));
            SendMessageW(h, WM_WTSSESSION_CHANGE, 0x8, 0);
            assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)), "not back after unlock");
        }
        shut(&w);
    }

    #[test]
    #[ignore]
    fn the_first_answer_stops_the_code_for_good() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).unwrap();
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)));
        super::super::answered(w.id);
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Answered)));
        // As text, restored, unlocked: still never the code.
        // SAFETY: our own window.
        unsafe { SendMessageW(w.hwnd as HWND, WM_COMMAND, 2, 0) };
        repaint(w.hwnd);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(last_paint(w.hwnd), Some(Painted::Answered));
        assert!(alive(w.hwnd) && w.ended.load(Ordering::SeqCst) == 0, "an answer ended the pairing");
        shut(&w);
    }

    #[test]
    #[ignore]
    fn show_as_text_cancel_and_close_end_it_once() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        for how in ["cancel", "close"] {
            let w = open_on(&desk).unwrap();
            assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)));
            // SAFETY: our own window.
            unsafe {
                SendMessageW(w.hwnd as HWND, WM_COMMAND, 2, 0);
                assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Text)), "{how}: no text form");
                if how == "cancel" {
                    SendMessageW(w.hwnd as HWND, WM_COMMAND, 1, 0);
                } else {
                    SendMessageW(w.hwnd as HWND, WM_CLOSE, 0, 0);
                }
            }
            assert!(wait(|| !alive(w.hwnd)), "{how}: still open");
            assert_eq!(w.ended.load(Ordering::SeqCst), 1, "{how}: the App wasn't told once");
        }
    }

    /// review-073b-q LOW 3: the window's own messages, posted by anyone without its token,
    /// do nothing; and a window destroyed any way but the App's own close ends the pairing.
    #[test]
    #[ignore]
    fn foreign_messages_do_nothing_and_any_destroy_ends_the_pairing() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).unwrap();
        assert!(wait(|| last_paint(w.hwnd) == Some(Painted::Code)));
        // SAFETY: our own window on a hidden desktop.
        unsafe {
            for wp in [0usize, 1, usize::MAX] {
                PostMessageW(w.hwnd as HWND, imp::MSG_CLOSE, wp, 0);
                PostMessageW(w.hwnd as HWND, imp::MSG_ANSWERED, wp, 0);
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        repaint(w.hwnd);
        assert!(alive(w.hwnd), "a foreign close closed it");
        assert_eq!(last_paint(w.hwnd), Some(Painted::Code), "a foreign answer stopped the code");
        // A WM_DESTROY the App didn't ask for still ends the pairing.
        // SAFETY: our own window.
        unsafe { SendMessageW(w.hwnd as HWND, WM_DESTROY, 0, 0) };
        assert!(wait(|| w.ended.load(Ordering::SeqCst) == 1), "the pairing outlived its window");
    }

    /// review-073b-q LOW 2: when `open` gives up waiting (its 5 s), the window it was making
    /// is never shown and goes away.
    #[test]
    #[ignore]
    fn a_window_open_gave_up_on_is_never_shown() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        require_opt_in();
        let desk = HiddenDesktop::new();
        let from = trace::STEPS.lock().unwrap().len();
        let h = desk.h as isize;
        let r = imp::open(rand::random(), LINE.into(), crate::store::now() as i64 + 600, Box::new(|| {}), move || {
            HiddenDesktop::enter(h);
            std::thread::sleep(Duration::from_millis(5600));
        });
        assert_eq!(r.err().as_deref(), Some(super::super::CANT_HIDE));
        std::thread::sleep(Duration::from_millis(1500));
        let steps: Vec<_> = trace::STEPS.lock().unwrap()[from..].to_vec();
        let made = steps.iter().find(|s| s.1 == "created").expect("the late window was made").0;
        assert!(!steps.iter().any(|s| s.0 == made && (s.1 == "shown" || s.2)), "{steps:?}");
        assert!(trace::paints(made).is_empty(), "it painted");
        assert!(!alive(made), "it's still there");
    }

    /// Open with the hand-off delays (window: before its check, between check and hand-over;
    /// `open`: after it gave up). Open's wait runs out at 5 s. Then the window it gave up on
    /// must be gone, and the App isn't told twice (it has `open`'s error).
    fn handed_over_as_open_gives_up(show: u64, handoff: u64, give_up: u64) {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        require_opt_in();
        let desk = HiddenDesktop::new();
        let from = trace::STEPS.lock().unwrap().len();
        trace::SHOW_DELAY_MS.store(show, Ordering::SeqCst);
        trace::HANDOFF_DELAY_MS.store(handoff, Ordering::SeqCst);
        trace::GIVE_UP_DELAY_MS.store(give_up, Ordering::SeqCst);
        let ended = Arc::new(AtomicUsize::new(0));
        let e = ended.clone();
        let h = desk.h as isize;
        let r = imp::open(rand::random(), LINE.into(), crate::store::now() as i64 + 600, Box::new(move || {
            e.fetch_add(1, Ordering::SeqCst);
        }), move || HiddenDesktop::enter(h));
        for d in [&trace::SHOW_DELAY_MS, &trace::HANDOFF_DELAY_MS, &trace::GIVE_UP_DELAY_MS] {
            d.store(0, Ordering::SeqCst);
        }
        assert_eq!(r.err().as_deref(), Some(super::super::CANT_HIDE));
        let made = trace::STEPS.lock().unwrap()[from..].iter().find(|s| s.1 == "created").expect("a window was made").0;
        assert!(wait(|| !alive(made)), "a window for a pairing `open` gave up on is still there");
        assert_eq!(ended.load(Ordering::SeqCst), 0, "the App already knows (open's error)");
    }

    /// rereview-073b-q LOW 2: the window checks "given up?" (~5.3 s) after `open` gave up.
    #[test]
    #[ignore]
    fn a_window_checking_after_open_gave_up_is_never_kept() {
        handed_over_as_open_gives_up(5300, 0, 1000);
    }

    /// rereview-073b-q LOW 2: the window checks before `open` gives up (~4.7 s) and hands over
    /// its handle after (~5.5 s), while `open` is still holding the channel: closed anyway.
    #[test]
    #[ignore]
    fn a_window_handed_over_as_open_gives_up_is_closed() {
        handed_over_as_open_gives_up(4700, 800, 1000);
    }

    /// WM_GETTEXT gives only the title, WM_SETTEXT changes nothing, and no child control
    /// holds the code.
    #[test]
    #[ignore]
    fn the_window_text_is_only_the_title() {
        let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desk = HiddenDesktop::new();
        let w = open_on(&desk).unwrap();
        let text = |h: HWND| {
            let mut buf = [0u16; 256];
            // SAFETY: a buffer of the stated size.
            let n = unsafe { SendMessageW(h, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize) } as usize;
            String::from_utf16_lossy(&buf[..n])
        };
        assert_eq!(text(w.hwnd as HWND), imp::TITLE);
        let evil: Vec<u16> = "evil".encode_utf16().chain([0]).collect();
        // SAFETY: our own window.
        unsafe { SendMessageW(w.hwnd as HWND, WM_SETTEXT, 0, evil.as_ptr() as isize) };
        assert_eq!(text(w.hwnd as HWND), imp::TITLE);
        let challenge = LINE.rsplit(':').next().unwrap();
        let mut child: HWND = std::ptr::null_mut();
        let mut n = 0;
        loop {
            // SAFETY: walking our own window's children.
            child = unsafe { FindWindowExW(w.hwnd as HWND, child, std::ptr::null(), std::ptr::null()) };
            if child.is_null() {
                break;
            }
            n += 1;
            let t = text(child);
            assert!(!t.contains(challenge) && !t.contains("ORCH-"), "a child holds the code: {t}");
        }
        assert_eq!(n, 2, "Cancel and Show the code as text");
        shut(&w);
    }
}
