//! The dialer's link state machine (§2.3 table), pure: `step` takes a state and an event and
//! returns the next state and what to do. Time comes in as event data, so the table is
//! tested without clocks. An event a state doesn't list leaves it unchanged with no action.

use super::wire::RefuseCode;
use std::time::Duration;

/// Backoff's first delay and cap.
pub const BACKOFF_FIRST: Duration = Duration::from_secs(1);
pub const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// Backoff resets only after this long Online.
pub const ONLINE_RESET: Duration = Duration::from_secs(60);
/// Not Online this long shows "host offline".
pub const OFFLINE_AFTER: Duration = Duration::from_secs(15);

/// `prev` is the last backoff delay (`None`: no failure since the last reset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Idle,
    Dialing { prev: Option<Duration> },
    Handshaking { prev: Option<Duration> },
    Online { prev: Option<Duration> },
    Backoff { delay: Duration },
    Revoked,
    UpdateNeeded,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    Start,
    DialOk,
    DialErr,
    Welcome,
    Refused(RefuseCode),
    /// The stream ended (or the host closed it) after this long Online.
    StreamEnd { online_for: Duration },
    /// No frame for the dead interval, after this long Online.
    PingDead { online_for: Duration },
    Leave,
    Timer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Dial,
    SendResume,
    MarkOnline,
    FlushOfflineQueue,
    StartTimer(Duration),
    /// Stop forever; UI "revoked", read-only cache, Remove.
    MarkRevoked,
    /// Stop dialing; UI "the host runs another version", Retry/Remove.
    MarkUpdateNeeded,
    /// Send the leave intent (≤ 5 s), then delete the keys locally regardless.
    SendLeave,
    DeleteKeys,
}

fn next_delay(prev: Option<Duration>) -> Duration {
    prev.map_or(BACKOFF_FIRST, |p| (p * 2).min(BACKOFF_MAX))
}

fn backoff(prev: Option<Duration>) -> (LinkState, Vec<Action>) {
    let delay = next_delay(prev);
    (LinkState::Backoff { delay }, vec![Action::StartTimer(delay)])
}

pub fn step(s: LinkState, e: LinkEvent) -> (LinkState, Vec<Action>) {
    use LinkEvent as E;
    use LinkState as S;
    match (s, e) {
        (S::Revoked, _) => (s, vec![]),
        (_, E::Leave) => (S::Left, vec![Action::SendLeave, Action::DeleteKeys]),
        (S::Idle, E::Start) => (S::Dialing { prev: None }, vec![Action::Dial]),
        (S::Dialing { prev }, E::DialOk) => (S::Handshaking { prev }, vec![Action::SendResume]),
        (S::Dialing { prev }, E::DialErr) => backoff(prev),
        (S::Handshaking { prev }, E::Welcome) => (S::Online { prev }, vec![Action::MarkOnline, Action::FlushOfflineQueue]),
        (S::Handshaking { .. } | S::Online { .. }, E::Refused(RefuseCode::Revoked)) => (S::Revoked, vec![Action::MarkRevoked]),
        (S::Handshaking { .. }, E::Refused(RefuseCode::UpdateNeeded)) => (S::UpdateNeeded, vec![Action::MarkUpdateNeeded]),
        (S::Handshaking { prev }, E::Refused(_)) => backoff(prev),
        (S::Online { prev }, E::StreamEnd { online_for } | E::PingDead { online_for }) => {
            backoff(if online_for >= ONLINE_RESET { None } else { prev })
        }
        (S::Backoff { delay }, E::Timer) => (S::Dialing { prev: Some(delay) }, vec![Action::Dial]),
        _ => (s, vec![]),
    }
}

/// The derived row: the UI says "host offline" once the link has not been Online this long.
pub fn host_offline(not_online_for: Duration) -> bool {
    not_online_for >= OFFLINE_AFTER
}

#[cfg(test)]
mod tests {
    use super::*;
    use LinkEvent as E;
    use LinkState as S;

    const fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Every row of the §2.3 table, plus the backoff ladder and its reset rule.
    #[test]
    fn linksm_table() {
        let p = Some(secs(4));
        let rows: Vec<(&str, S, E, S, Vec<Action>)> = vec![
            ("idle start", S::Idle, E::Start, S::Dialing { prev: None }, vec![Action::Dial]),
            ("dial ok", S::Dialing { prev: p }, E::DialOk, S::Handshaking { prev: p }, vec![Action::SendResume]),
            ("first dial err", S::Dialing { prev: None }, E::DialErr, S::Backoff { delay: secs(1) }, vec![Action::StartTimer(secs(1))]),
            ("dial err doubles", S::Dialing { prev: p }, E::DialErr, S::Backoff { delay: secs(8) }, vec![Action::StartTimer(secs(8))]),
            ("dial err caps", S::Dialing { prev: Some(secs(40)) }, E::DialErr, S::Backoff { delay: secs(60) }, vec![Action::StartTimer(secs(60))]),
            ("welcome", S::Handshaking { prev: p }, E::Welcome, S::Online { prev: p }, vec![Action::MarkOnline, Action::FlushOfflineQueue]),
            ("revoked in handshake", S::Handshaking { prev: p }, E::Refused(RefuseCode::Revoked), S::Revoked, vec![Action::MarkRevoked]),
            ("revoked online", S::Online { prev: p }, E::Refused(RefuseCode::Revoked), S::Revoked, vec![Action::MarkRevoked]),
            ("update needed", S::Handshaking { prev: p }, E::Refused(RefuseCode::UpdateNeeded), S::UpdateNeeded, vec![Action::MarkUpdateNeeded]),
            ("refused other", S::Handshaking { prev: p }, E::Refused(RefuseCode::InviteRefused), S::Backoff { delay: secs(8) }, vec![Action::StartTimer(secs(8))]),
            ("refused busy caps", S::Handshaking { prev: Some(secs(60)) }, E::Refused(RefuseCode::Busy), S::Backoff { delay: secs(60) }, vec![Action::StartTimer(secs(60))]),
            ("stream end, short online keeps the ladder", S::Online { prev: p }, E::StreamEnd { online_for: secs(59) }, S::Backoff { delay: secs(8) }, vec![Action::StartTimer(secs(8))]),
            ("stream end, 60 s online resets", S::Online { prev: p }, E::StreamEnd { online_for: secs(60) }, S::Backoff { delay: secs(1) }, vec![Action::StartTimer(secs(1))]),
            ("ping dead, short online", S::Online { prev: p }, E::PingDead { online_for: secs(10) }, S::Backoff { delay: secs(8) }, vec![Action::StartTimer(secs(8))]),
            ("ping dead, long online resets", S::Online { prev: p }, E::PingDead { online_for: secs(600) }, S::Backoff { delay: secs(1) }, vec![Action::StartTimer(secs(1))]),
            ("timer", S::Backoff { delay: secs(8) }, E::Timer, S::Dialing { prev: Some(secs(8)) }, vec![Action::Dial]),
            ("revoked is final", S::Revoked, E::Start, S::Revoked, vec![]),
            ("revoked ignores leave", S::Revoked, E::Leave, S::Revoked, vec![]),
            ("update needed stays", S::UpdateNeeded, E::Timer, S::UpdateNeeded, vec![]),
            ("unlisted event ignored", S::Online { prev: p }, E::DialOk, S::Online { prev: p }, vec![]),
        ];
        for (name, s, e, want, acts) in rows {
            assert_eq!(step(s, e), (want, acts), "{name}");
        }
        // Leave from every state but Revoked.
        for s in [S::Idle, S::Dialing { prev: p }, S::Handshaking { prev: p }, S::Online { prev: p }, S::Backoff { delay: secs(2) }, S::UpdateNeeded, S::Left] {
            assert_eq!(step(s, E::Leave), (S::Left, vec![Action::SendLeave, Action::DeleteKeys]), "leave from {s:?}");
        }
        // A short Online stint between failures never resets the ladder (connect != reset).
        let mut s = S::Idle;
        let mut delays = vec![];
        for _ in 0..8 {
            s = step(s, E::Start).0;
            s = step(s, E::DialOk).0;
            s = step(s, E::Welcome).0;
            let (n, a) = step(s, E::StreamEnd { online_for: secs(5) });
            delays.push(a[0]);
            s = step(n, E::Timer).0;
        }
        let want: Vec<Action> = [1, 2, 4, 8, 16, 32, 60, 60].iter().map(|n| Action::StartTimer(secs(*n))).collect();
        assert_eq!(delays, want);
        assert!(!host_offline(secs(14)) && host_offline(secs(15)));
    }
}
