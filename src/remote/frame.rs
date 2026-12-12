//! Link frames (§2.3): `u32 BE length ‖ JSON`. The length is checked against the cap before a
//! byte of the body is looked at, then exactly that many bytes are parsed; every message is
//! `deny_unknown_fields` (wire.rs). Ported from the 0.9.0 park branch's share/frame.rs.

use serde::{de::DeserializeOwned, Serialize};

/// Cap on any frame once a peer is authenticated (both directions).
pub const FRAME_MAX: usize = 1024 * 1024;
/// Cap on any frame before `welcome` (I18).
pub const PREAUTH_MAX: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub enum FrameError {
    /// The length prefix is over the cap (nothing past the prefix was read).
    TooBig(usize),
    /// Not one of the messages, a missing or unknown field, or not JSON.
    Bad,
    /// Short, or bytes after the frame (one frame per buffer).
    Truncated,
}

/// The body length a 4-byte prefix announces, refused over `cap`.
pub fn body_len(prefix: [u8; 4], cap: usize) -> Result<usize, FrameError> {
    let n = u32::from_be_bytes(prefix) as usize;
    if n > cap {
        return Err(FrameError::TooBig(n));
    }
    Ok(n)
}

pub fn encode<T: Serialize>(msg: &T, cap: usize) -> Result<Vec<u8>, FrameError> {
    let body = serde_json::to_vec(msg).map_err(|_| FrameError::Bad)?;
    if body.len() > cap {
        return Err(FrameError::TooBig(body.len()));
    }
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&body);
    Ok(out)
}

/// One whole frame: the cap on the prefix first, then exactly that many bytes, then JSON.
pub fn decode<T: DeserializeOwned>(buf: &[u8], cap: usize) -> Result<T, FrameError> {
    let (prefix, body) = buf.split_first_chunk::<4>().ok_or(FrameError::Truncated)?;
    let n = body_len(*prefix, cap)?;
    if body.len() != n {
        return Err(FrameError::Truncated);
    }
    serde_json::from_slice(body).map_err(|_| FrameError::Bad)
}

#[cfg(test)]
mod tests {
    use super::super::wire::{Down, RefuseCode, Up};
    use super::*;
    use rand::{Rng, SeedableRng};

    fn raw(s: &str) -> Vec<u8> {
        let mut v = (s.len() as u32).to_be_bytes().to_vec();
        v.extend_from_slice(s.as_bytes());
        v
    }

    #[test]
    fn frames_round_trip_and_the_cap_is_checked_on_the_prefix() {
        let m = Up::Resume { v: 1, client_id: "c1".into() };
        let f = encode(&m, PREAUTH_MAX).unwrap();
        assert_eq!(decode::<Up>(&f, PREAUTH_MAX).unwrap(), m);
        let huge = ((PREAUTH_MAX + 1) as u32).to_be_bytes();
        assert_eq!(decode::<Up>(&huge, PREAUTH_MAX), Err(FrameError::TooBig(PREAUTH_MAX + 1)));
        assert_eq!(body_len(u32::MAX.to_be_bytes(), FRAME_MAX), Err(FrameError::TooBig(u32::MAX as usize)));
        let big = Up::Resume { v: 1, client_id: "x".repeat(PREAUTH_MAX) };
        assert!(matches!(encode(&big, PREAUTH_MAX), Err(FrameError::TooBig(_))));
    }

    #[test]
    fn unknown_fields_messages_and_trailing_bytes_are_refused() {
        assert_eq!(decode::<Up>(&raw(r#"{"t":"resume","v":1,"client_id":"c","x":1}"#), FRAME_MAX), Err(FrameError::Bad));
        assert_eq!(decode::<Up>(&raw(r#"{"t":"sub","ws":"w"}"#), FRAME_MAX), Err(FrameError::Bad));
        assert_eq!(decode::<Up>(&raw(r#"{"t":"req","id":1,"method":"GET","target":"/api/v1","auth":{"cookie":"x"},"body_b64":""}"#), FRAME_MAX), Err(FrameError::Bad));
        assert_eq!(decode::<Down>(&raw(r#"{"t":"refused","code":"why_not","min":null,"max":null}"#), FRAME_MAX), Err(FrameError::Bad));
        let mut f = raw(r#"{"t":"ping"}"#);
        assert_eq!(decode::<Up>(&f, FRAME_MAX), Ok(Up::Ping {}));
        f.push(b' ');
        assert_eq!(decode::<Up>(&f, FRAME_MAX), Err(FrameError::Truncated));
    }

    /// Fuzz: random buffers and mutations of valid frames never panic, and nothing over the
    /// cap ever parses.
    #[test]
    fn fuzzed_frames_never_panic_or_pass_the_cap() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        let valid = [
            encode(&Up::Resume { v: 1, client_id: "c".repeat(20) }, FRAME_MAX).unwrap(),
            encode(&Up::Hello { v: 1, invite_id: "INV".into() }, FRAME_MAX).unwrap(),
            encode(&Up::Ping {}, FRAME_MAX).unwrap(),
            encode(&Down::Refused { code: RefuseCode::Revoked, min: None, max: None }, FRAME_MAX).unwrap(),
            encode(&Down::Res { id: 3, status: 200, body_b64: "e30=".into(), retry_after: None }, FRAME_MAX).unwrap(),
        ];
        for i in 0..20_000 {
            let buf: Vec<u8> = if i % 2 == 0 {
                let n = rng.random_range(0..64);
                (0..n).map(|_| rng.random()).collect()
            } else {
                let mut b = valid[i % valid.len()].clone();
                for _ in 0..rng.random_range(1..4) {
                    let at = rng.random_range(0..b.len());
                    b[at] = rng.random();
                }
                b
            };
            for cap in [0, 16, PREAUTH_MAX] {
                if decode::<Up>(&buf, cap).is_ok() || decode::<Down>(&buf, cap).is_ok() {
                    assert!(buf.len() - 4 <= cap, "a frame over the cap parsed");
                }
            }
        }
    }
}
