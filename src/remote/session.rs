//! The acceptor (§2.3): pre-auth caps (I18: slots, node status, hello rate), the handshake
//! (`v` before the hello is acted on: a version this build doesn't speak gets
//! `refused{update_needed}` before any resume or pairing step), then the
//! online loop, where each `req` goes to `Serve` (in the app: `api::v1::dispatch` on
//! `Transport::Peer`, the only entry) with at most 16 in flight and a 30 s timeout.
//!
//! One close path: every exit of `run` is a `Reason`, and `Session::close` is the only place
//! that writes a refusal or close frame, records the close and drops the in-flight requests.

use super::frame::{self, FRAME_MAX, PREAUTH_MAX};
use super::wire::{CloseCode, Down, RefuseCode, ReqAuth, Up, V_MAX, V_MIN};
use super::{Carrier, PeerCtx, TransportId};
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{header, HeaderValue};
use axum::response::Response;
use base64::Engine;
use serde_json::json;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::{timeout, Instant};

/// I18 and the online loop's limits.
#[derive(Clone, Debug)]
pub struct Limits {
    pub preauth_total: usize,
    pub preauth_per_node: usize,
    pub handshake: Duration,
    pub hellos_per_node_per_min: usize,
    pub hellos_per_min: usize,
    pub in_flight: usize,
    pub request_timeout: Duration,
    pub ping_every: Duration,
    pub dead_after: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            preauth_total: 8,
            preauth_per_node: 2,
            handshake: Duration::from_secs(10),
            hellos_per_node_per_min: 5,
            hellos_per_min: 30,
            in_flight: 16,
            request_timeout: Duration::from_secs(30),
            ping_every: Duration::from_secs(20),
            dead_after: Duration::from_secs(45),
        }
    }
}

/// What the host knows about a node id before it says a word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeStatus {
    /// An active member's pinned node id.
    Member,
    /// No member yet, but an invite or a pending pairing exists.
    Pairable,
    /// A revoked member's node id (tombstone, 7 days).
    Revoked,
    Unknown,
}

/// The host's records, as the acceptor sees them.
pub trait Directory: Send + Sync + 'static {
    fn status(&self, node: &TransportId) -> NodeStatus;
    /// The member pinned to `node`, if its client is `client_id`.
    fn resume(&self, node: &TransportId, client_id: &str) -> Option<PeerCtx>;
    /// Every session ends here exactly once, from `Session::close`.
    fn closed(&self, node: &TransportId, why: &Reason);
}

/// Where a peer's request goes.
pub trait Serve: Send + Sync + 'static {
    fn serve(&self, peer: PeerCtx, req: Request) -> impl Future<Output = Response> + Send;
}

/// The app: v1's `dispatch`, on the peer transport. Nothing else is reachable from a carrier.
impl Serve for Arc<crate::app::App> {
    fn serve(&self, peer: PeerCtx, req: Request) -> impl Future<Output = Response> + Send {
        crate::api::v1::dispatch(peer_dispatch(self, peer), req)
    }
}

/// A peer request's `dispatch` context: the peer transport, with what the carrier saw.
fn peer_dispatch(app: &Arc<crate::app::App>, peer: PeerCtx) -> crate::api::v1::DispatchCtx {
    crate::api::v1::DispatchCtx { app: app.clone(), rid: crate::api::v1::request_id(), transport: crate::api::Transport::Peer(peer) }
}

/// Why a session ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    Refused(RefuseCode),
    Protocol,
    Timeout,
    Dead,
    /// The peer closed the carrier.
    PeerClosed,
    /// The carrier failed.
    Carrier,
    /// A request task failed.
    Internal,
}

#[derive(Default)]
struct PreAuth {
    total: usize,
    by_node: HashMap<TransportId, usize>,
    hellos: VecDeque<(Instant, TransportId)>,
}

pub struct Acceptor<S, D> {
    serve: Arc<S>,
    dir: Arc<D>,
    limits: Limits,
    pre: Mutex<PreAuth>,
}

/// A held pre-auth slot, given back when dropped.
struct Slot<'a, S, D> {
    acc: &'a Acceptor<S, D>,
    node: TransportId,
}

impl<S, D> Drop for Slot<'_, S, D> {
    fn drop(&mut self) {
        let mut p = self.acc.pre.lock().unwrap();
        p.total -= 1;
        if let Some(n) = p.by_node.get_mut(&self.node) {
            *n -= 1;
            if *n == 0 {
                p.by_node.remove(&self.node);
            }
        }
    }
}

pub struct Session<C, D: Directory> {
    carrier: C,
    node: TransportId,
    dir: Arc<D>,
    /// In-flight requests (later: subscriptions too), dropped on close.
    tasks: JoinSet<(u64, Down)>,
}

impl<C: Carrier, D: Directory> Session<C, D> {
    async fn send(&mut self, d: &Down) -> Result<(), Reason> {
        let f = frame::encode(d, FRAME_MAX).map_err(|_| Reason::Internal)?;
        self.carrier.send(Bytes::from(f)).await.map_err(|_| Reason::Carrier)
    }

    /// The one close path: the refusal or close frame (best effort, ≤ 2 s), the record, and
    /// every in-flight request dropped.
    async fn close(mut self, why: Reason) {
        self.tasks.abort_all();
        let last = match &why {
            Reason::Refused(code) => {
                let (min, max) = if *code == RefuseCode::UpdateNeeded { (Some(V_MIN), Some(V_MAX)) } else { (None, None) };
                Some(Down::Refused { code: *code, min, max })
            }
            Reason::Protocol | Reason::Internal => Some(Down::Close { reason: CloseCode::Protocol }),
            Reason::Timeout => Some(Down::Close { reason: CloseCode::Timeout }),
            Reason::Dead => Some(Down::Close { reason: CloseCode::Dead }),
            Reason::PeerClosed | Reason::Carrier => None,
        };
        if let Some(d) = last {
            let _ = timeout(Duration::from_secs(2), self.send(&d)).await;
        }
        self.dir.closed(&self.node, &why);
    }
}

/// A peer-facing error body, shaped like v1's.
fn res_err(id: u64, status: u16, code: &str, message: &str) -> Down {
    let b = json!({"error": code, "message": message, "status": status}).to_string();
    Down::Res { id, status, body_b64: base64::engine::general_purpose::STANDARD.encode(b), retry_after: None }
}

/// The one reply header a `res` carries: `Retry-After` as whole seconds (v1 only writes that
/// form); anything else, or no header, is `None`.
fn retry_after(h: &axum::http::HeaderMap) -> Option<u64> {
    h.get(header::RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()
}

/// The largest reply body that still fits a `res` frame once base64'd.
const RES_BODY_MAX: usize = (FRAME_MAX - 256) / 4 * 3;

/// A `req` frame as an HTTP request for `dispatch`. Fail closed: only methods some v1 route
/// uses, only targets under `/api/v1`, only the two auth headers.
fn to_request(method: &str, target: &str, auth: &ReqAuth, body_b64: &str) -> Result<Request, &'static str> {
    if !crate::api::routes::ROUTES.iter().any(|r| r.method == method) {
        return Err("no v1 route takes this method");
    }
    let under = target.strip_prefix("/api/v1").is_some_and(|r| r.is_empty() || r.starts_with('/') || r.starts_with('?'));
    if !under {
        return Err("the target must be under /api/v1");
    }
    let body = base64::engine::general_purpose::STANDARD.decode(body_b64).map_err(|_| "the body isn't base64")?;
    let (name, value) = match auth {
        ReqAuth::Sig(v) => (header::AUTHORIZATION.as_str(), v),
        ReqAuth::Intent(v) => ("orch-intent", v),
    };
    let value = HeaderValue::from_str(value).map_err(|_| "bad auth header")?;
    Request::builder().method(method).uri(target).header(name, value).body(Body::from(body)).map_err(|_| "bad request line")
}

impl<S: Serve, D: Directory> Acceptor<S, D> {
    pub fn new(serve: S, dir: D, limits: Limits) -> Self {
        Acceptor { serve: Arc::new(serve), dir: Arc::new(dir), limits, pre: Mutex::new(PreAuth::default()) }
    }

    /// The limits, for a carrier's accept loop (I18 starts there, before a carrier exists).
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Serve one carrier until it ends. Every way out goes through `Session::close`.
    pub async fn accept<C: Carrier>(&self, carrier: C) {
        let node = carrier.peer();
        let mut s = Session { carrier, node, dir: self.dir.clone(), tasks: JoinSet::new() };
        let why = self.run(&mut s).await;
        s.close(why).await;
    }

    fn admit(&self, node: TransportId) -> Option<Slot<'_, S, D>> {
        let mut p = self.pre.lock().unwrap();
        let mine = p.by_node.get(&node).copied().unwrap_or(0);
        if p.total >= self.limits.preauth_total || mine >= self.limits.preauth_per_node {
            return None;
        }
        p.total += 1;
        *p.by_node.entry(node).or_default() += 1;
        Some(Slot { acc: self, node })
    }

    /// Counts a hello/resume attempt; false over either per-minute limit.
    fn hello_allowed(&self, node: TransportId) -> bool {
        let now = Instant::now();
        let mut p = self.pre.lock().unwrap();
        while p.hellos.front().is_some_and(|(t, _)| now.duration_since(*t) >= Duration::from_secs(60)) {
            p.hellos.pop_front();
        }
        let mine = p.hellos.iter().filter(|(_, n)| *n == node).count();
        if p.hellos.len() >= self.limits.hellos_per_min || mine >= self.limits.hellos_per_node_per_min {
            return false;
        }
        p.hellos.push_back((now, node));
        true
    }

    async fn run<C: Carrier>(&self, s: &mut Session<C, D>) -> Reason {
        let slot = match self.admit(s.node) {
            Some(slot) => slot,
            None => return Reason::Refused(RefuseCode::Busy),
        };
        match self.dir.status(&s.node) {
            NodeStatus::Revoked => return Reason::Refused(RefuseCode::Revoked),
            NodeStatus::Unknown => return Reason::Refused(RefuseCode::InviteRefused),
            NodeStatus::Member | NodeStatus::Pairable => {}
        }
        let peer = match timeout(self.limits.handshake, self.handshake(s)).await {
            Err(_) => return Reason::Timeout,
            Ok(Err(why)) => return why,
            Ok(Ok(peer)) => peer,
        };
        if let Err(why) = s.send(&Down::Welcome { v: V_MAX }).await {
            return why;
        }
        drop(slot);
        self.online(s, peer).await
    }

    async fn handshake<C: Carrier>(&self, s: &mut Session<C, D>) -> Result<PeerCtx, Reason> {
        let f = match s.carrier.recv().await {
            None => return Err(Reason::PeerClosed),
            Some(Err(_)) => return Err(Reason::Carrier),
            Some(Ok(f)) => f,
        };
        let m: Up = frame::decode(&f, PREAUTH_MAX).map_err(|_| Reason::Protocol)?;
        let v = match &m {
            Up::Hello { v, .. } | Up::Resume { v, .. } => *v,
            _ => return Err(Reason::Protocol),
        };
        if !self.hello_allowed(s.node) {
            return Err(Reason::Refused(RefuseCode::Busy));
        }
        if !(V_MIN..=V_MAX).contains(&v) {
            return Err(Reason::Refused(RefuseCode::UpdateNeeded));
        }
        match m {
            // Pairing is V1's; until then every hello is refused, one code, no oracle.
            Up::Hello { .. } => Err(Reason::Refused(RefuseCode::InviteRefused)),
            Up::Resume { client_id, .. } => self.dir.resume(&s.node, &client_id).ok_or(Reason::Refused(RefuseCode::InviteRefused)),
            _ => Err(Reason::Protocol),
        }
    }

    async fn online<C: Carrier>(&self, s: &mut Session<C, D>, peer: PeerCtx) -> Reason {
        let mut in_flight: HashSet<u64> = HashSet::new();
        let mut heard = Instant::now();
        let mut next_ping = heard + self.limits.ping_every;
        loop {
            tokio::select! {
                f = s.carrier.recv() => {
                    let f = match f {
                        None => return Reason::PeerClosed,
                        Some(Err(_)) => return Reason::Carrier,
                        Some(Ok(f)) => f,
                    };
                    heard = Instant::now();
                    let m: Up = match frame::decode(&f, FRAME_MAX) {
                        Ok(m) => m,
                        Err(_) => return Reason::Protocol,
                    };
                    match m {
                        Up::Req { id, method, target, auth, body_b64 } => {
                            if in_flight.contains(&id) {
                                return Reason::Protocol;
                            }
                            if in_flight.len() >= self.limits.in_flight {
                                if let Err(why) = s.send(&res_err(id, 429, "busy", "too many requests in flight on this link")).await {
                                    return why;
                                }
                                continue;
                            }
                            in_flight.insert(id);
                            let (serve, peer, limit) = (self.serve.clone(), peer.clone(), self.limits.request_timeout);
                            s.tasks.spawn(async move {
                                let req = match to_request(&method, &target, &auth, &body_b64) {
                                    Ok(r) => r,
                                    Err(msg) => return (id, res_err(id, 400, "bad_request", msg)),
                                };
                                let reply = async {
                                    let r = serve.serve(peer, req).await;
                                    let status = r.status().as_u16();
                                    let retry_after = retry_after(r.headers());
                                    match axum::body::to_bytes(r.into_body(), RES_BODY_MAX).await {
                                        Ok(b) => Down::Res { id, status, body_b64: base64::engine::general_purpose::STANDARD.encode(b), retry_after },
                                        Err(_) => res_err(id, 500, "response_too_large", "the reply is larger than a link frame"),
                                    }
                                };
                                match timeout(limit, reply).await {
                                    Ok(d) => (id, d),
                                    Err(_) => (id, res_err(id, 504, "timeout", "the request took too long")),
                                }
                            });
                        }
                        Up::Ping {} => {
                            if let Err(why) = s.send(&Down::Pong {}).await {
                                return why;
                            }
                        }
                        Up::Pong {} => {}
                        Up::Hello { .. } | Up::Resume { .. } => return Reason::Protocol,
                    }
                }
                Some(done) = s.tasks.join_next() => {
                    let Ok((id, d)) = done else { return Reason::Internal };
                    in_flight.remove(&id);
                    if let Err(why) = s.send(&d).await {
                        return why;
                    }
                }
                _ = tokio::time::sleep_until(heard + self.limits.dead_after) => return Reason::Dead,
                _ = tokio::time::sleep_until(next_ping) => {
                    next_ping = Instant::now() + self.limits.ping_every;
                    if let Err(why) = s.send(&Down::Ping {}).await {
                        return why;
                    }
                }
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::super::mem::{self, MemCarrier};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const HOST: TransportId = TransportId([0xAA; 32]);

    fn node(n: u8) -> TransportId {
        TransportId([n; 32])
    }

    /// Members `1..=20` (client `c<n>`), revoked `200`, pairable `150`, the rest unknown.
    #[derive(Default)]
    struct Dir {
        closed: Mutex<Vec<(TransportId, Reason)>>,
        resumes: AtomicUsize,
        /// node -> client for tests over the real app.
        members: Mutex<HashMap<TransportId, String>>,
    }

    impl Directory for Dir {
        fn status(&self, n: &TransportId) -> NodeStatus {
            match n.0[0] {
                _ if self.members.lock().unwrap().contains_key(n) => NodeStatus::Member,
                1..=20 => NodeStatus::Member,
                150 => NodeStatus::Pairable,
                200 => NodeStatus::Revoked,
                _ => NodeStatus::Unknown,
            }
        }
        fn resume(&self, n: &TransportId, client_id: &str) -> Option<PeerCtx> {
            self.resumes.fetch_add(1, Ordering::SeqCst);
            let want = self.members.lock().unwrap().get(n).cloned().unwrap_or_else(|| format!("c{}", n.0[0]));
            (self.status(n) == NodeStatus::Member && want == client_id).then(|| PeerCtx { node: *n, client_id: client_id.into(), member_id: format!("m{}", n.0[0]) })
        }
        fn closed(&self, n: &TransportId, why: &Reason) {
            self.closed.lock().unwrap().push((*n, why.clone()));
        }
    }

    /// Answers 200 `{}` once a permit is free (none held back by default).
    struct Fake {
        calls: AtomicUsize,
        gate: tokio::sync::Semaphore,
    }

    impl Fake {
        fn open() -> Self {
            Fake { calls: AtomicUsize::new(0), gate: tokio::sync::Semaphore::new(1000) }
        }
    }

    impl Serve for Fake {
        fn serve(&self, _peer: PeerCtx, _req: Request) -> impl Future<Output = Response> + Send {
            self.calls.fetch_add(1, Ordering::SeqCst);
            async move {
                let _p = self.gate.acquire().await.unwrap();
                Response::new(Body::from("{}"))
            }
        }
    }

    type Acc = Arc<Acceptor<Fake, Dir>>;

    fn acceptor(fake: Fake) -> Acc {
        Arc::new(Acceptor::new(fake, Dir::default(), Limits::default()))
    }

    /// A dialer's end of a new link from `from`, the acceptor serving the other end.
    fn dial<S: Serve, D: Directory>(acc: &Arc<Acceptor<S, D>>, from: TransportId) -> MemCarrier {
        // The host's end sees `from`; the dialer's sees HOST.
        let (host, dialer) = mem::pair(HOST, from);
        let acc = acc.clone();
        tokio::spawn(async move { acc.accept(host).await });
        dialer
    }

    /// Let every spawned session run until it waits again.
    async fn settle() {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    }

    async fn send(c: &mut MemCarrier, m: &Up) {
        c.send(Bytes::from(frame::encode(m, FRAME_MAX).unwrap())).await.unwrap();
    }

    async fn send_raw(c: &mut MemCarrier, json: &str) {
        let mut f = (json.len() as u32).to_be_bytes().to_vec();
        f.extend_from_slice(json.as_bytes());
        c.send(Bytes::from(f)).await.unwrap();
    }

    /// The next frame from the host, skipping pings; None once it has closed.
    async fn next(c: &mut MemCarrier) -> Option<Down> {
        loop {
            let f = timeout(Duration::from_secs(600), c.recv()).await.expect("the host said nothing for 600 s")?.unwrap();
            match frame::decode::<Down>(&f, FRAME_MAX).unwrap() {
                Down::Ping {} => continue,
                d => return Some(d),
            }
        }
    }

    fn refused(code: RefuseCode) -> Option<Down> {
        let (min, max) = if code == RefuseCode::UpdateNeeded { (Some(V_MIN), Some(V_MAX)) } else { (None, None) };
        Some(Down::Refused { code, min, max })
    }

    fn resume(n: u8) -> Up {
        Up::Resume { v: 1, client_id: format!("c{n}") }
    }

    async fn online(acc: &Acc, n: u8) -> MemCarrier {
        let mut c = dial(acc, node(n));
        send(&mut c, &resume(n)).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }));
        c
    }

    fn req(id: u64, target: &str) -> Up {
        Up::Req { id, method: "GET".into(), target: target.into(), auth: ReqAuth::Sig("x".into()), body_b64: String::new() }
    }

    /// I18, each limit.
    #[tokio::test(start_paused = true)]
    async fn preauth_caps() {
        // ≤ 2 unauthenticated per node id; a slot is given back when its session ends.
        let acc = acceptor(Fake::open());
        let (_a1, a2) = (dial(&acc, node(1)), dial(&acc, node(1)));
        settle().await;
        let mut a3 = dial(&acc, node(1));
        assert_eq!(next(&mut a3).await, refused(RefuseCode::Busy), "third pre-auth conn from one node");
        drop(a2);
        settle().await;
        let mut a4 = dial(&acc, node(1));
        send(&mut a4, &resume(1)).await;
        assert_eq!(next(&mut a4).await, Some(Down::Welcome { v: 1 }), "a closed conn gives its slot back");

        // ≤ 8 unauthenticated in total (welcomed ones don't count).
        let acc = acceptor(Fake::open());
        let _held: Vec<MemCarrier> = (1..=8).map(|n| dial(&acc, node(n))).collect();
        settle().await;
        let mut ninth = dial(&acc, node(9));
        assert_eq!(next(&mut ninth).await, refused(RefuseCode::Busy), "ninth pre-auth conn");

        // A 10 s handshake deadline.
        let acc = acceptor(Fake::open());
        let t0 = Instant::now();
        let mut slow = dial(&acc, node(1));
        assert_eq!(next(&mut slow).await, Some(Down::Close { reason: CloseCode::Timeout }));
        assert_eq!(t0.elapsed().as_secs(), 10);

        // ≤ 5 hello/resume attempts per node id per minute.
        let acc = acceptor(Fake::open());
        for i in 0..5 {
            let mut c = dial(&acc, node(2));
            send(&mut c, &Up::Resume { v: 1, client_id: "wrong".into() }).await;
            assert_eq!(next(&mut c).await, refused(RefuseCode::InviteRefused), "attempt {i}");
        }
        let mut c = dial(&acc, node(2));
        send(&mut c, &resume(2)).await;
        assert_eq!(next(&mut c).await, refused(RefuseCode::Busy), "sixth attempt in a minute, even a good one");
        tokio::time::advance(Duration::from_secs(60)).await;
        let mut c = dial(&acc, node(2));
        send(&mut c, &resume(2)).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }), "a minute later");

        // ≤ 30 attempts per minute overall.
        let acc = acceptor(Fake::open());
        for n in 1..=6u8 {
            for _ in 0..5 {
                let mut c = dial(&acc, node(n));
                send(&mut c, &Up::Resume { v: 1, client_id: "wrong".into() }).await;
                assert_eq!(next(&mut c).await, refused(RefuseCode::InviteRefused));
            }
        }
        let mut c = dial(&acc, node(7));
        send(&mut c, &resume(7)).await;
        assert_eq!(next(&mut c).await, refused(RefuseCode::Busy), "31st attempt in a minute");

        // Unknown node ids: invite_refused before a frame is read; revoked: refused{revoked};
        // a pairable one is heard (pairing is V1's, so its hello is refused for now).
        let acc = acceptor(Fake::open());
        let mut c = dial(&acc, node(99));
        assert_eq!(next(&mut c).await, refused(RefuseCode::InviteRefused));
        let mut c = dial(&acc, node(200));
        assert_eq!(next(&mut c).await, refused(RefuseCode::Revoked));
        let mut c = dial(&acc, node(150));
        send(&mut c, &Up::Hello { v: 1, invite_id: "i".into() }).await;
        assert_eq!(next(&mut c).await, refused(RefuseCode::InviteRefused));
        assert_eq!(acc.dir.resumes.load(Ordering::SeqCst), 0);
    }

    /// Before welcome a frame may be at most 64 KiB (after it, 1 MiB).
    #[tokio::test(start_paused = true)]
    async fn preauth_frame_cap_64k() {
        let acc = acceptor(Fake::open());
        let mut c = dial(&acc, node(3));
        send(&mut c, &Up::Resume { v: 1, client_id: "c".repeat(PREAUTH_MAX) }).await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Protocol }));
        assert_eq!(acc.dir.resumes.load(Ordering::SeqCst), 0, "an over-cap frame is never parsed");
        let mut c = dial(&acc, node(3));
        send(&mut c, &Up::Resume { v: 1, client_id: "c".repeat(PREAUTH_MAX - 64) }).await;
        assert_eq!(next(&mut c).await, refused(RefuseCode::InviteRefused), "under the cap is read");
        // Online, a frame up to 1 MiB is read.
        let mut c = online(&acc, 4).await;
        let body_b64 = base64::engine::general_purpose::STANDARD.encode(vec![b'a'; PREAUTH_MAX * 2]);
        let big = Up::Req { id: 1, method: "POST".into(), target: "/api/v1".into(), auth: ReqAuth::Sig("x".into()), body_b64 };
        send(&mut c, &big).await;
        assert!(matches!(next(&mut c).await, Some(Down::Res { id: 1, status: 200, .. })));
    }

    /// Replies with the `Retry-After` and other headers the request's target names
    /// (`/api/v1?ra=<value>`).
    struct Headers;

    impl Serve for Headers {
        fn serve(&self, _peer: PeerCtx, req: Request) -> impl Future<Output = Response> + Send {
            let ra = req.uri().query().and_then(|q| q.strip_prefix("ra=")).map(str::to_string);
            async move {
                let mut b = Response::builder().status(429).header("x-other", "secret").header(header::WWW_AUTHENTICATE, "Orch-Sig");
                if let Some(ra) = ra {
                    b = b.header(header::RETRY_AFTER, ra);
                }
                b.body(Body::from("{}")).unwrap()
            }
        }
    }

    /// Of a reply's headers only `Retry-After` crosses the link, and only as whole seconds
    /// (`res.retry_after`); a reply without one, or with any other form, has `None`.
    #[tokio::test(start_paused = true)]
    async fn res_carries_retry_after_and_no_other_header() {
        let acc = Arc::new(Acceptor::new(Headers, Dir::default(), Limits::default()));
        let mut c = dial(&acc, node(5));
        send(&mut c, &resume(5)).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }));
        let body_b64 = base64::engine::general_purpose::STANDARD.encode("{}");
        for (id, target, want) in [(1, "/api/v1?ra=7", Some(7)), (2, "/api/v1", None), (3, "/api/v1?ra=soon", None), (4, "/api/v1?ra=-1", None)] {
            send(&mut c, &req(id, target)).await;
            assert_eq!(next(&mut c).await, Some(Down::Res { id, status: 429, body_b64: body_b64.clone(), retry_after: want }), "{target}");
        }
        // The frame itself has no room for another header: an unknown field is refused.
        let raw = r#"{"t":"res","id":1,"status":429,"body_b64":"","retry_after":7,"x_other":"secret"}"#;
        let mut f = (raw.len() as u32).to_be_bytes().to_vec();
        f.extend_from_slice(raw.as_bytes());
        assert_eq!(frame::decode::<Down>(&f, FRAME_MAX), Err(frame::FrameError::Bad));
    }

    /// `v` is checked before the hello is acted on (after the pre-auth caps): a member's good
    /// resume with another version gets `refused{update_needed, min, max}` and is never
    /// resumed or served.
    #[tokio::test(start_paused = true)]
    async fn old_version_gets_update_needed() {
        let acc = acceptor(Fake::open());
        for v in [0, 2, u32::MAX] {
            let mut c = dial(&acc, node(5));
            send(&mut c, &Up::Resume { v, client_id: "c5".into() }).await;
            assert_eq!(next(&mut c).await, refused(RefuseCode::UpdateNeeded), "resume v={v}");
            assert_eq!(next(&mut c).await, None);
        }
        let mut c = dial(&acc, node(150));
        send(&mut c, &Up::Hello { v: 9, invite_id: "i".into() }).await;
        assert_eq!(next(&mut c).await, refused(RefuseCode::UpdateNeeded), "hello v=9");
        assert_eq!(acc.dir.resumes.load(Ordering::SeqCst), 0);
        assert_eq!(acc.serve.calls.load(Ordering::SeqCst), 0);
        // And the dialer stops: its state machine goes to UpdateNeeded.
        let (s, _) = super::super::linksm::step(super::super::linksm::LinkState::Handshaking { prev: None }, super::super::linksm::LinkEvent::Refused(RefuseCode::UpdateNeeded));
        assert_eq!(s, super::super::linksm::LinkState::UpdateNeeded);
    }

    /// At most 16 requests in flight per peer; the 17th is answered 429 and never served.
    #[tokio::test(start_paused = true)]
    async fn in_flight_cap_16() {
        let fake = Fake { calls: AtomicUsize::new(0), gate: tokio::sync::Semaphore::new(0) };
        let acc = acceptor(fake);
        let mut c = online(&acc, 6).await;
        for id in 1..=17 {
            send(&mut c, &req(id, "/api/v1")).await;
        }
        match next(&mut c).await {
            Some(Down::Res { id: 17, status: 429, .. }) => {}
            other => panic!("want 429 for the 17th, got {other:?}"),
        }
        settle().await;
        assert_eq!(acc.serve.calls.load(Ordering::SeqCst), 16);
        acc.serve.gate.add_permits(1000);
        let mut done = HashSet::new();
        for _ in 0..16 {
            match next(&mut c).await {
                Some(Down::Res { id, status: 200, .. }) => done.insert(id),
                other => panic!("{other:?}"),
            };
        }
        assert_eq!(done, (1..=16).collect());
        send(&mut c, &req(18, "/api/v1")).await;
        assert!(matches!(next(&mut c).await, Some(Down::Res { id: 18, status: 200, .. })), "room again once they finish");
    }

    /// A request still unanswered after 30 s gets 504; the session stays up.
    #[tokio::test(start_paused = true)]
    async fn request_timeout_30s_is_504() {
        let acc = acceptor(Fake { calls: AtomicUsize::new(0), gate: tokio::sync::Semaphore::new(0) });
        let mut c = online(&acc, 17).await;
        let t0 = Instant::now();
        send(&mut c, &req(1, "/api/v1")).await;
        match next(&mut c).await {
            Some(Down::Res { id: 1, status: 504, .. }) => {}
            other => panic!("want 504, got {other:?}"),
        }
        assert_eq!(t0.elapsed().as_secs(), 30);
        send(&mut c, &Up::Ping {}).await;
        assert_eq!(next(&mut c).await, Some(Down::Pong {}));
    }

    /// The host pings every 20 s, and a dialer that answers stays up past the dead interval.
    #[tokio::test(start_paused = true)]
    async fn host_pings_every_20s() {
        let acc = acceptor(Fake::open());
        let mut c = online(&acc, 18).await;
        let t0 = Instant::now();
        for k in 1..=4u64 {
            let f = timeout(Duration::from_secs(600), c.recv()).await.unwrap().unwrap().unwrap();
            assert_eq!(frame::decode::<Down>(&f, FRAME_MAX).unwrap(), Down::Ping {}, "ping {k}");
            assert_eq!(t0.elapsed().as_secs(), 20 * k, "ping {k}");
            send(&mut c, &Up::Pong {}).await;
        }
        assert!(acc.dir.closed.lock().unwrap().is_empty(), "alive at 80 s, past the 45 s dead interval");
    }

    /// No control frame subscribes or reaches anything: `sub` is an unknown message, before
    /// and after welcome, and closes the link unserved.
    #[tokio::test(start_paused = true)]
    async fn no_control_frame_subscribes() {
        let acc = acceptor(Fake::open());
        let mut c = online(&acc, 7).await;
        send_raw(&mut c, r#"{"t":"sub","ws":"w1"}"#).await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Protocol }));
        let mut c = dial(&acc, node(8));
        send_raw(&mut c, r#"{"t":"sub","ws":"w1"}"#).await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Protocol }));
        // A req before welcome is refused too.
        let mut c = dial(&acc, node(9));
        send(&mut c, &req(1, "/api/v1/workspaces/w1/events")).await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Protocol }));
        assert_eq!(acc.serve.calls.load(Ordering::SeqCst), 0);
    }

    /// Every exit is recorded once, by `close`, with the frame it implies; and only `close`
    /// writes a refusal or close frame or records a close (source scan).
    #[tokio::test(start_paused = true)]
    async fn one_close_path() {
        let acc = acceptor(Fake::open());
        let _hold = (dial(&acc, node(10)), dial(&acc, node(10)));
        settle().await;
        let mut c = dial(&acc, node(10));
        assert_eq!(next(&mut c).await, refused(RefuseCode::Busy));
        drop(_hold);
        let mut c = dial(&acc, node(99));
        assert_eq!(next(&mut c).await, refused(RefuseCode::InviteRefused));
        let mut c = dial(&acc, node(200));
        assert_eq!(next(&mut c).await, refused(RefuseCode::Revoked));
        let mut c = dial(&acc, node(11));
        send_raw(&mut c, "not json").await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Protocol }));
        let mut c = dial(&acc, node(12));
        send(&mut c, &Up::Resume { v: 3, client_id: "c12".into() }).await;
        assert_eq!(next(&mut c).await, refused(RefuseCode::UpdateNeeded));
        let mut c = dial(&acc, node(13));
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Timeout }));
        // Online: a second resume, silence, and the dialer leaving.
        let mut c = online(&acc, 14).await;
        send(&mut c, &resume(14)).await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Protocol }));
        let t0 = Instant::now();
        let mut c = online(&acc, 15).await;
        assert_eq!(next(&mut c).await, Some(Down::Close { reason: CloseCode::Dead }));
        assert_eq!(t0.elapsed().as_secs(), 45);
        let c = online(&acc, 16).await;
        drop(c);
        settle().await;
        let mut got = acc.dir.closed.lock().unwrap().clone();
        got.sort_by_key(|(n, _)| n.0[0]);
        let want = vec![
            (node(10), Reason::Refused(RefuseCode::Busy)),
            (node(10), Reason::PeerClosed),
            (node(10), Reason::PeerClosed),
            (node(11), Reason::Protocol),
            (node(12), Reason::Refused(RefuseCode::UpdateNeeded)),
            (node(13), Reason::Timeout),
            (node(14), Reason::Protocol),
            (node(15), Reason::Dead),
            (node(16), Reason::PeerClosed),
            (node(99), Reason::Refused(RefuseCode::InviteRefused)),
            (node(200), Reason::Refused(RefuseCode::Revoked)),
        ];
        assert_eq!(got, want);

        // Normalised: a CRLF checkout (autocrlf) must scan the same.
        let src = include_str!("session.rs").replace("\r\n", "\n");
        let src = src.split("#[cfg(test)]\nmod tests").next().unwrap();
        let close = &src[src.find("async fn close(").unwrap()..];
        let close = &close[..close.find("\n    }\n").unwrap()];
        for needle in ["Down::Refused {", "Down::Close {", ".closed("] {
            assert_eq!(src.matches(needle).count(), close.matches(needle).count(), "`{needle}` outside Session::close");
            assert!(close.contains(needle), "{needle}");
        }
        assert_eq!(src.matches(".close(").count(), 1, "close is called from one place");
    }

    // ---- over the real app: api::v1::dispatch on Transport::Peer ----

    use crate::api::v1_tests::{nonce, serve, C, T};

    fn sig(t: &T, c: &C, method: &str, target: &str, body: &str) -> ReqAuth {
        let (ts, n) = (crate::store::now() as i64, nonce());
        let msg = crate::api::clients::req_string(&t.install, &c.id, method, target, &crate::phone::sha256_hex(body), &ts.to_string(), &n);
        let s = crate::api::clients::tests::sign(&c.sk, &msg);
        ReqAuth::Sig(format!("Orch-Sig v=1,client={},ts={ts},nonce={n},sig={s}", c.id))
    }

    fn set_kind(t: &T, c: &C, kind: &str) {
        t.app.store.lock().unwrap().clients.iter_mut().find(|x| x.id == c.id).unwrap().kind = kind.into();
    }

    async fn app_link(t: &T, c: &C, n: u8) -> (Arc<Acceptor<Arc<crate::app::App>, Dir>>, MemCarrier) {
        let dir = Dir::default();
        dir.members.lock().unwrap().insert(node(n), c.id.clone());
        let acc = Arc::new(Acceptor::new(t.app.clone(), dir, Limits::default()));
        let mut l = dial(&acc, node(n));
        send(&mut l, &Up::Resume { v: 1, client_id: c.id.clone() }).await;
        assert_eq!(next(&mut l).await, Some(Down::Welcome { v: 1 }));
        (acc, l)
    }

    async fn call(l: &mut MemCarrier, id: u64, method: &str, target: &str, auth: ReqAuth, body: &str) -> (u16, serde_json::Value) {
        let body_b64 = base64::engine::general_purpose::STANDARD.encode(body);
        send(l, &Up::Req { id, method: method.into(), target: target.into(), auth, body_b64 }).await;
        match next(l).await {
            Some(Down::Res { id: got, status, body_b64, .. }) if got == id => {
                let b = base64::engine::general_purpose::STANDARD.decode(body_b64).unwrap();
                (status, serde_json::from_slice(&b).unwrap_or(serde_json::Value::Null))
            }
            other => panic!("{other:?}"),
        }
    }

    /// No client of any kind reaches the pairing or preview special routes over a peer link,
    /// signed or not; the same requests on loopback do reach them.
    #[tokio::test]
    async fn peer_refuses_pairing_and_preview_routes() {
        let t = serve("p1-special").await;
        let ws = t.a.1.clone();
        let preview = format!("/api/v1/preview/{ws}/frame");
        let (lp, _, _) = crate::api::v1_tests::raw(t.port, "GET", "/api/v1/pairing", "", "").await;
        let (lv, _, _) = crate::api::v1_tests::raw(t.port, "GET", &preview, "", "").await;
        assert!(lp != 404 && lv != 404, "loopback reaches both ({lp}, {lv}), so the peer 404 below is the peer rule");
        for (i, kind) in ["pc", "phone", "phone-direct", "guest"].into_iter().enumerate() {
            let c = t.pair(40 + i as u8, &[(&ws, &["read"])], kind == "phone");
            set_kind(&t, &c, kind);
            let (_acc, mut l) = app_link(&t, &c, 40 + i as u8).await;
            let mut id = 0;
            for (m, target) in [("GET", "/api/v1/pairing"), ("POST", "/api/v1/pairing"), ("GET", preview.as_str())] {
                for auth in [sig(&t, &c, m, target, ""), ReqAuth::Intent("x".into())] {
                    id += 1;
                    let (status, body) = call(&mut l, id, m, target, auth, "").await;
                    assert_eq!((status, body["error"].as_str()), (404, Some("not_found")), "{kind} {m} {target}");
                }
            }
        }
    }

    /// The app's `Serve` dispatches on the peer transport, carrying exactly the `PeerCtx` the
    /// session made from what the carrier saw (never loopback, never another peer's).
    #[tokio::test]
    async fn app_serve_dispatches_as_this_peer() {
        let t = serve("p1-ctx").await;
        let peer = PeerCtx { node: node(61), client_id: "c61".into(), member_id: "m61".into() };
        let ctx = peer_dispatch(&t.app, peer.clone());
        match &ctx.transport {
            crate::api::Transport::Peer(p) => assert_eq!(p, &peer),
            crate::api::Transport::Loopback => panic!("a peer request dispatched as loopback"),
        }
        assert!(ctx.rid.starts_with("r_") && Arc::ptr_eq(&ctx.app, &t.app));
    }

    /// A non-guest kind (a test `phone-direct` client) over the mem carrier reaches normal v1
    /// rows as itself.
    #[tokio::test]
    async fn peer_non_guest_kind_passes_other_rows() {
        let t = serve("p1-rows").await;
        let ws = t.a.1.clone();
        let c = t.pair(60, &[(&ws, &["read"])], false);
        set_kind(&t, &c, "phone-direct");
        let (_acc, mut l) = app_link(&t, &c, 60).await;
        let (s, me) = call(&mut l, 1, "GET", "/api/v1/me", sig(&t, &c, "GET", "/api/v1/me", ""), "").await;
        assert_eq!((s, me["id"].as_str()), (200, Some(c.id.as_str())), "{me}");
        let (s, meta) = call(&mut l, 2, "GET", "/api/v1", sig(&t, &c, "GET", "/api/v1", ""), "").await;
        assert_eq!((s, meta["client"].as_str()), (200, Some(c.id.as_str())));
        // Still v1's own auth: a bad signature is 401, a target outside v1 never dispatches.
        let (s, _) = call(&mut l, 3, "GET", "/api/v1/me", ReqAuth::Sig("Orch-Sig v=1".into()), "").await;
        assert_eq!(s, 401);
        let (s, b) = call(&mut l, 4, "GET", "/api/state", sig(&t, &c, "GET", "/api/state", ""), "").await;
        assert_eq!((s, b["error"].as_str()), (400, Some("bad_request")));
    }

    /// Nothing in src/remote/ reaches web.rs, /mcp or a v1 handler other than `dispatch`.
    #[test]
    fn carrier_reaches_only_dispatch() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("remote");
        let mut seen = 0;
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            let full = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
            let src = full.split("#[cfg(test)]\nmod tests").next().unwrap();
            for bad in ["web::", "mcp::", "web.rs", "v1_routes", "v1_intents", "v1_preview", "v1_events", "::handle", "router("] {
                assert!(!src.contains(bad), "{} mentions {bad}", p.display());
            }
            for (at, _) in src.match_indices("api::") {
                let rest = &src[at + 5..];
                let item: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
                let ok = ["v1::dispatch", "v1::DispatchCtx", "v1::request_id", "Transport::Peer", "routes::ROUTES", "clients::GUEST_KIND"];
                assert!(ok.contains(&item.as_str()), "{} uses api::{item}", p.display());
            }
            seen += 1;
        }
        assert_eq!(seen, 10);
    }

    // ---- B2: the guest gate and the kind rule (I4, I9, I15) ----

    use crate::api::clients::GUEST_KIND;

    /// A `guest`-kind client, paired as a phone (so it has a sign key to try intents with).
    fn guest(t: &T, n: u8) -> C {
        let c = t.pair(n, &[(&t.a.1, &["read", "stop", "act", "chat", "decide"])], true);
        set_kind(t, &c, GUEST_KIND);
        c
    }

    /// `c`'s phone-signed Orch-Intent of `kind` (a valid signature over no parts).
    fn intent_auth(t: &T, c: &C, kind: &str, n: &str) -> ReqAuth {
        let ts = crate::store::now() as i64;
        let msg = crate::api::intents::intent_string(kind, &t.install, &c.id, Some(&t.a.1), &[], &ts.to_string(), n);
        let s = crate::api::clients::tests::sign(c.ssk.as_ref().expect("a phone-paired client"), &msg);
        ReqAuth::Intent(format!("v=1,kind={kind},client={},ts={ts},nonce={n},sig={s}", c.id))
    }

    /// A row's target with its parameters filled in (`{ws}` = workspace A).
    fn target_of(t: &T, path: &str) -> String {
        let mut out = String::from("/api/v1");
        for seg in path.split('/').skip(1) {
            out.push('/');
            out.push_str(if seg == "{ws}" { &t.a.1 } else if seg.starts_with('{') { "x1" } else { seg });
        }
        out
    }

    fn header_of(a: &ReqAuth) -> String {
        match a {
            ReqAuth::Sig(v) | ReqAuth::Intent(v) => v.clone(),
        }
    }

    /// I4 (B2: every GUEST cell is `None`): a guest reaches no v1 row over its own carrier,
    /// in either auth form. Signed, every row is 404 like no row at all (the gate's, before
    /// auth); as an intent, every row is the entry gate's `guest_intent` (never the consume
    /// backstop's, never a handler's).
    #[tokio::test]
    async fn guest_kind_reaches_only_guest_rows() {
        let t = serve("b2-rows").await;
        let c = guest(&t, 70);
        let (_acc, mut l) = app_link(&t, &c, 70).await;
        let mut id = 0;
        assert!(crate::api::routes::ROUTES.len() > 20);
        for r in crate::api::routes::ROUTES {
            assert!(r.guest.is_none(), "B2 opens no row: {} {}", r.method, r.path);
            let target = target_of(&t, r.path);
            id += 1;
            let (s, b) = call(&mut l, id, r.method, &target, sig(&t, &c, r.method, &target, ""), "").await;
            assert_eq!((s, b["error"].as_str()), (404, Some("not_found")), "Orch-Sig {} {target}: {b}", r.method);
            id += 1;
            let kind = r.auth.intent().unwrap_or("decide");
            let (s, b) = call(&mut l, id, r.method, &target, intent_auth(&t, &c, kind, &nonce()), "").await;
            assert_eq!((s, b["error"].as_str()), (401, Some("guest_intent")), "Orch-Intent {} {target}: {b}", r.method);
        }
        assert_eq!(t.app.v1.guard.bad_sig_count(&c.id), 0, "no request got as far as a signature check");
    }

    /// A guest's intent is refused by the entry gate, before the intent branch: its own code,
    /// the nonce never used, no signature checked (so nothing the consume backstop says).
    #[tokio::test]
    async fn guest_intent_refused_at_entry() {
        let t = serve("b2-entry").await;
        let c = guest(&t, 71);
        let (_acc, mut l) = app_link(&t, &c, 71).await;
        let target = format!("/api/v1/workspaces/{}/queue/q1/decision", t.a.1);
        let n = nonce();
        let body = r#"{"decision":"approve","reason":"","payload_hash":"x"}"#;
        let (s, b) = call(&mut l, 1, "POST", &target, intent_auth(&t, &c, "decide", &n), body).await;
        assert_eq!((s, b["error"].as_str()), (401, Some("guest_intent")), "{b}");
        assert!(!t.app.v1.guard.intent_nonce_used(&c.id, &n), "the nonce is untouched");
        assert_eq!(t.app.v1.guard.bad_sig_count(&c.id), 0, "no signature was checked");
    }

    /// I15: a guest's signature is valid only over the carrier of its member. On loopback (no
    /// `PeerCtx`) a valid guest signature is the one `bad_signature` an unknown id gets, at
    /// the gate and, behind it, in auth itself.
    #[tokio::test]
    async fn guest_kind_without_peer_ctx_refused() {
        let t = serve("b2-loop").await;
        let c = guest(&t, 72);
        for (m, target) in [("GET", "/api/v1/me"), ("GET", "/api/v1"), ("DELETE", "/api/v1/clients/me")] {
            let (s, _, b) = t.req(&c, m, target, "", "").await;
            assert_eq!(s, 401, "{m} {target}: {b}");
            assert!(b.contains("\"bad_signature\""), "{m} {target}: {b}");
        }
        // Auth itself: the same valid signature on the loopback transport is refused.
        let target = "/api/v1/me";
        let h = header_of(&sig(&t, &c, "GET", target, ""));
        let clients = t.app.store.lock().unwrap().clients.clone();
        let r = t.app.v1.guard.authenticate(&clients, &t.install, 0, &[h.as_bytes()], "GET", target, b"", crate::api::auth::Class::Read, crate::store::now(), &crate::api::Transport::Loopback);
        assert_eq!(r.err().map(|e| (e.refusal.0, e.refusal.1)), Some((401, "bad_signature")));
    }

    /// review LOW 3: a guest refused at the gate is charged at its request's own class in the
    /// unknown-id buckets (a write's), never at the read rate, so its writes can't use up
    /// the reads' allowance and its reads aren't limited at the write rate.
    #[tokio::test]
    async fn gate_refusals_charge_the_requests_class() {
        let t = serve("b2-class").await;
        let c = guest(&t, 78);
        *t.app.v1.guard.bucket_clock.lock().unwrap() = Some(1.0e9);
        let retry = |head: &str| head.to_ascii_lowercase().contains("retry-after");
        // The unknown-id burst is 10: ten writes leave the read bucket full.
        for i in 0..10 {
            let (s, head, _) = t.req(&c, "DELETE", "/api/v1/clients/me", "", "").await;
            assert!(s == 401 && !retry(&head), "write {i}: {s} {head}");
        }
        let (s, head, _) = t.req(&c, "GET", "/api/v1/me", "", "").await;
        assert!(s == 401 && !retry(&head), "a read after ten writes: {head}");
        let (s, head, _) = t.req(&c, "DELETE", "/api/v1/clients/me", "", "").await;
        assert!(s == 401 && retry(&head), "the eleventh write: {head}");
    }

    /// I15: on a member's link, a request signed by any other client (valid signature) is 401.
    #[tokio::test]
    async fn guest_client_id_bound_to_node() {
        let t = serve("b2-bind").await;
        let c = guest(&t, 73);
        let other = t.pair(74, &[(&t.a.1, &["read"])], false);
        let (_acc, mut l) = app_link(&t, &c, 73).await;
        let (s, b) = call(&mut l, 1, "GET", "/api/v1/me", sig(&t, &other, "GET", "/api/v1/me", ""), "").await;
        assert_eq!((s, b["error"].as_str()), (401, Some("bad_signature")), "{b}");
    }

    /// I15: the client's kind decides, never the transport. A `phone-direct`-kind client over
    /// the mem carrier passes a non-GUEST row as itself; a guest over the same carrier
    /// doesn't; a guest over loopback is refused.
    #[tokio::test]
    async fn gating_keys_on_client_kind() {
        let t = serve("b2-kind").await;
        let pd = t.pair(75, &[(&t.a.1, &["read"])], false);
        set_kind(&t, &pd, "phone-direct");
        let (_a1, mut l1) = app_link(&t, &pd, 75).await;
        let (s, me) = call(&mut l1, 1, "GET", "/api/v1/me", sig(&t, &pd, "GET", "/api/v1/me", ""), "").await;
        assert_eq!((s, me["id"].as_str()), (200, Some(pd.id.as_str())), "{me}");
        let g = guest(&t, 76);
        let (_a2, mut l2) = app_link(&t, &g, 76).await;
        let (s, b) = call(&mut l2, 1, "GET", "/api/v1/me", sig(&t, &g, "GET", "/api/v1/me", ""), "").await;
        assert_eq!((s, b["error"].as_str()), (404, Some("not_found")), "{b}");
        let (s, _, b) = t.req(&g, "GET", "/api/v1/me", "", "").await;
        assert_eq!(s, 401, "{b}");
    }

    /// I15: a guest's verified request over its member's carrier is `By::Peer`, never
    /// `By::Client` and never the user's; its intent never runs (the entry gate).
    #[tokio::test]
    async fn guest_intent_is_peer_not_user() {
        let t = serve("b2-peer").await;
        let c = guest(&t, 77);
        let (_acc, mut l) = app_link(&t, &c, 77).await;
        let target = format!("/api/v1/workspaces/{}/pauses/outbound", t.a.1);
        let (s, b) = call(&mut l, 1, "PUT", &target, intent_auth(&t, &c, "control", &nonce()), "{}").await;
        assert_eq!((s, b["error"].as_str()), (401, Some("guest_intent")), "{b}");
        // What auth makes of the guest's valid signature over its carrier.
        let ctx = PeerCtx { node: node(77), client_id: c.id.clone(), member_id: "m77".into() };
        let h = header_of(&sig(&t, &c, "GET", "/api/v1/me", ""));
        let clients = t.app.store.lock().unwrap().clients.clone();
        let authed = t.app.v1.guard.authenticate(&clients, &t.install, 0, &[h.as_bytes()], "GET", "/api/v1/me", b"", crate::api::auth::Class::Read, crate::store::now(), &crate::api::Transport::Peer(ctx))
            .map_err(|e| e.refusal).unwrap();
        let headers = axum::http::HeaderMap::new();
        let v1c = crate::api::v1::Ctx { app: &t.app, route: &crate::api::routes::ROUTES[0], authed: &authed, params: HashMap::new(), query: HashMap::new(), body: b"", headers: &headers };
        let by = v1c.by();
        assert!(matches!(by, crate::api::By::Peer(_)), "{by:?}");
        assert!(!by.is_intent() && !by.is_window() && !by.may_start());
        assert_eq!((by.name(), by.via()), ("guest", "guest:m77".to_string()));
    }
}
