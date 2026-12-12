//! The iroh carrier and endpoint end to end: real endpoints on 127.0.0.1 only (never all
//! interfaces: that would raise the Windows Firewall prompt), relay `none` or iroh's own test
//! relay (which binds 127.0.0.1 only too).

use super::endpoint::{self, BindCfg, Link};
use super::frame::{self, FRAME_MAX};
use super::iroh_carrier::{IrohCarrier, ALPN};
use super::session::{Acceptor, Directory, Limits, NodeStatus, Reason, Serve};
use super::wire::{Down, RefuseCode, ReqAuth, Up, V_MAX, V_MIN};
use super::{Carrier, PeerCtx, TransportId};
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::response::Response;
use iroh::endpoint::ConnectOptions;
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::timeout;

/// Every test's overall bound: a hung dial fails the test instead of hanging the run.
const BOUND: Duration = Duration::from_secs(30);

/// Answers 200 `{}`.
struct Ok200;

impl Serve for Ok200 {
    fn serve(&self, _peer: PeerCtx, _req: Request) -> impl Future<Output = Response> + Send {
        async { Response::new(Body::from("{}")) }
    }
}

/// One member: `node`, client `c1`. Records every node id it is asked about.
struct OneMember {
    node: TransportId,
    asked: Arc<Mutex<Vec<TransportId>>>,
}

impl Directory for OneMember {
    fn status(&self, n: &TransportId) -> NodeStatus {
        self.asked.lock().unwrap().push(*n);
        if *n == self.node { NodeStatus::Member } else { NodeStatus::Unknown }
    }
    fn resume(&self, n: &TransportId, client_id: &str) -> Option<PeerCtx> {
        (*n == self.node && client_id == "c1").then(|| PeerCtx { node: *n, client_id: client_id.into(), member_id: "m1".into() })
    }
    fn closed(&self, _n: &TransportId, _why: &Reason) {}
}

fn key() -> SecretKey {
    SecretKey::from_bytes(&rand::random())
}

fn direct() -> BindCfg {
    BindCfg { relay: RelayMode::Disabled, loopback: true, port: 0 }
}

/// A host link whose one member is `guest`, with these limits; brought up.
async fn host(guest: &SecretKey, cfg: BindCfg, limits: Limits) -> (Link<Ok200, OneMember>, Arc<Mutex<Vec<TransportId>>>, SecretKey) {
    let asked = Arc::new(Mutex::new(vec![]));
    let dir = OneMember { node: endpoint::node_id(guest.public()), asked: asked.clone() };
    let link = Link::new(Acceptor::new(Ok200, dir, limits), cfg);
    let hk = key();
    link.sync(true, || Ok(hk.clone())).await.unwrap();
    (link, asked, hk)
}

/// The host's node id and its 127.0.0.1 address (no relay).
async fn addr_of(link: &Link<Ok200, OneMember>) -> EndpointAddr {
    let ep = link.endpoint().await.expect("up");
    let at = ep.bound_sockets().into_iter().find(|s| s.ip().is_loopback()).expect("a loopback socket");
    EndpointAddr::new(ep.id()).with_ip_addr(at)
}

async fn send(c: &mut IrohCarrier, m: &Up) {
    c.send(Bytes::from(frame::encode(m, FRAME_MAX).unwrap())).await.unwrap();
}

/// The next frame, skipping pings; None once the host has closed.
async fn next(c: &mut IrohCarrier) -> Option<Down> {
    loop {
        let f = c.recv().await?.ok()?;
        match frame::decode::<Down>(&f, FRAME_MAX).unwrap() {
            Down::Ping {} => continue,
            d => return Some(d),
        }
    }
}

fn resume() -> Up {
    Up::Resume { v: 1, client_id: "c1".into() }
}

fn get(id: u64) -> Up {
    Up::Req { id, method: "GET".into(), target: "/api/v1".into(), auth: ReqAuth::Sig("x".into()), body_b64: String::new() }
}

/// Dial, resume, a request and its reply, over a real TLS handshake; each side's carrier
/// reports the node id the other's TLS key proves, and that's the id the host's records see.
#[tokio::test]
async fn iroh_dial_frame_round_trip() {
    timeout(BOUND, async {
        let gk = key();
        let (link, asked, hk) = host(&gk, direct(), Limits::default()).await;
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        let mut c = endpoint::dial(&guest, addr_of(&link).await).await.unwrap();
        assert_eq!(c.peer(), endpoint::node_id(hk.public()));
        send(&mut c, &resume()).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }));
        assert_eq!(*asked.lock().unwrap(), vec![endpoint::node_id(gk.public())], "the host saw the guest's TLS-proven id");
        send(&mut c, &get(1)).await;
        assert_eq!(next(&mut c).await, Some(Down::Res { id: 1, status: 200, body_b64: "e30=".into(), retry_after: None }));
        // A frame up to FRAME_MAX crosses whole (several QUIC packets).
        let body_b64 = "a".repeat(FRAME_MAX - 200);
        send(&mut c, &Up::Req { id: 2, method: "POST".into(), target: "/api/v1".into(), auth: ReqAuth::Sig("x".into()), body_b64 }).await;
        assert!(matches!(next(&mut c).await, Some(Down::Res { id: 2, .. })));
    })
    .await
    .expect("bounded");
}

/// A dial pinned to one node id never reaches another key at that address, and a node the
/// host doesn't know is refused on its first frame (a QUIC stream reaches the host with its
/// first bytes), before that frame is read.
#[tokio::test]
async fn pinned_node_id_mismatch_refused() {
    timeout(BOUND, async {
        let gk = key();
        let (link, _asked, _hk) = host(&gk, direct(), Limits::default()).await;
        let at = addr_of(&link).await;
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        let wrong = EndpointAddr::from_parts(key().public(), at.addrs.clone());
        assert!(timeout(Duration::from_secs(10), endpoint::dial(&guest, wrong)).await.map_or(true, |r| r.is_err()), "a dial to the wrong node id connected");
        // Another node's key, dialing the right host: the host refuses it (unknown).
        let stranger = endpoint::bind(&key(), &direct()).await.unwrap();
        let mut c = endpoint::dial(&stranger, at).await.unwrap();
        send(&mut c, &resume()).await;
        assert_eq!(next(&mut c).await, Some(Down::Refused { code: RefuseCode::InviteRefused, min: None, max: None }));
    })
    .await
    .expect("bounded");
}

/// A peer on another protocol version dials with the same `orch-link` ALPN (fixed forever, the
/// literal here, not the constant), completes TLS and gets `refused{update_needed, min, max}`.
#[tokio::test]
async fn old_version_gets_update_needed_over_iroh() {
    timeout(BOUND, async {
        let gk = key();
        let (link, _asked, _hk) = host(&gk, direct(), Limits::default()).await;
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        let conn = guest.connect(addr_of(&link).await, b"orch-link").await.expect("TLS completes for any version");
        let mut c = IrohCarrier::opened(conn).await.unwrap();
        send(&mut c, &Up::Resume { v: V_MAX + 1, client_id: "c1".into() }).await;
        assert_eq!(next(&mut c).await, Some(Down::Refused { code: RefuseCode::UpdateNeeded, min: Some(V_MIN), max: Some(V_MAX) }));
        assert_eq!(next(&mut c).await, None, "then the host closes");
    })
    .await
    .expect("bounded");
}

/// 0-RTT is off: after a full connection, a second dial has no session ticket to offer early
/// data with, and nothing in the link's code takes the 0-RTT / 0.5-RTT path.
#[tokio::test]
async fn zero_rtt_off() {
    timeout(BOUND, async {
        let gk = key();
        let (link, _asked, _hk) = host(&gk, direct(), Limits::default()).await;
        let at = addr_of(&link).await;
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        let mut c = endpoint::dial(&guest, at.clone()).await.unwrap();
        send(&mut c, &resume()).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }));
        // Give any session ticket time to arrive, then dial again.
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(c);
        let again = guest.connect_with_opts(at, ALPN, ConnectOptions::new()).await.unwrap();
        assert!(again.into_0rtt().is_err(), "the dialer could offer 0-RTT early data");
    })
    .await
    .expect("bounded");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("remote");
    for f in ["endpoint.rs", "iroh_carrier.rs", "session.rs"] {
        let src = std::fs::read_to_string(dir.join(f)).unwrap();
        assert!(!src.contains(&["into", "_0rtt"].concat()), "{f} opens the 0-RTT path");
    }
}

/// The endpoint is down (and the node key never read) while nothing needs it; up on demand;
/// down again closes it; a restart on the same fixed port rebinds and is reachable.
#[tokio::test]
async fn endpoint_down_when_nothing_needs_it_and_restart_rebinds() {
    timeout(BOUND, async {
        let gk = key();
        let port = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let cfg = BindCfg { relay: RelayMode::Disabled, loopback: true, port };
        let dir = OneMember { node: endpoint::node_id(gk.public()), asked: Arc::default() };
        let link = Link::new(Acceptor::new(Ok200, dir, Limits::default()), cfg);
        link.sync(false, || panic!("the key is read only to bring the endpoint up")).await.unwrap();
        assert!(link.endpoint().await.is_none());
        let hk = key();
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        for round in 0..2 {
            link.sync(true, || Ok(hk.clone())).await.unwrap();
            link.sync(true, || panic!("already up: not rebound")).await.unwrap();
            let at = addr_of(&link).await;
            assert_eq!(at.ip_addrs().next().unwrap().port(), port, "round {round}");
            let mut c = endpoint::dial(&guest, at.clone()).await.unwrap();
            send(&mut c, &resume()).await;
            assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }), "round {round}");
            link.sync(false, || unreachable!()).await.unwrap();
            assert!(link.endpoint().await.is_none());
            assert_eq!(next(&mut c).await, None, "taking the endpoint down ends its links");
            assert!(timeout(Duration::from_secs(3), endpoint::dial(&guest, at)).await.map_or(true, |r| r.is_err()), "round {round}: reachable while down");
        }
    })
    .await
    .expect("bounded");
}

/// I18 starts in the accept loop: at most `preauth_total` connections between the QUIC
/// handshake and the acceptor; one more is refused at once; each must open its stream within
/// the handshake deadline, after which its slot is free again.
#[tokio::test]
async fn accept_loop_caps_pending_handshakes() {
    timeout(BOUND, async {
        let gk = key();
        let limits = Limits { preauth_total: 2, handshake: Duration::from_secs(2), ..Limits::default() };
        let (link, _asked, _hk) = host(&gk, direct(), limits).await;
        let at = addr_of(&link).await;
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        // Two connections that never open their stream hold both slots.
        let _a = guest.connect(at.clone(), ALPN).await.unwrap();
        let _b = guest.connect(at.clone(), ALPN).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let third = guest.connect(at.clone(), ALPN).await;
        assert!(third.is_err(), "a third pending connection was let in");
        // After the deadline their slots are free.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let mut c = endpoint::dial(&guest, at).await.unwrap();
        send(&mut c, &resume()).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }));
    })
    .await
    .expect("bounded");
}

/// The relay path: the guest dials by node id + the relay URL only (no direct address), through
/// iroh's own test relay on 127.0.0.1.
#[tokio::test]
async fn relay_only_dial() {
    timeout(BOUND, async {
        let (_map, url, _relay) = iroh::test_utils::run_relay_server().await.unwrap();
        let cfg = BindCfg { relay: RelayMode::custom([url.clone()]), loopback: true, port: 0 };
        let gk = key();
        let (link, _asked, hk) = host(&gk, cfg.clone(), Limits::default()).await;
        let ep: Endpoint = link.endpoint().await.unwrap();
        ep.online().await;
        let guest = endpoint::bind(&gk, &cfg).await.unwrap();
        let only_relay = EndpointAddr::new(hk.public()).with_relay_url(url);
        assert_eq!(only_relay.ip_addrs().count(), 0);
        let mut c = endpoint::dial(&guest, only_relay).await.unwrap();
        send(&mut c, &resume()).await;
        assert_eq!(next(&mut c).await, Some(Down::Welcome { v: 1 }));
        send(&mut c, &get(1)).await;
        assert!(matches!(next(&mut c).await, Some(Down::Res { id: 1, status: 200, .. })));
    })
    .await
    .expect("bounded");
}

/// P2 deviation tripwire (docs/plan-shared-workspaces-v2.md §0): P2 kept `mod remote` and the
/// node key `#[cfg(test)]`, because the dialer and every consumer land in V1 (no dead code, no
/// `#[allow]`). This pins exactly those markers, each still on a `#[cfg(test)]`. It fails as
/// soon as one is removed: V1 then removes all of them together, wires `endpoint::Link` in
/// main.rs (with the app's `Directory` and "needed" predicate, `link_node_key` for the key),
/// makes `mem` `#[cfg(test)] pub mod mem`, and deletes this test.
#[test]
fn v1_owns_the_cfg_test_removal() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    const MARK: &str = "// V1 removes this cfg(test)";
    let mut total = 0;
    for (file, want) in [("main.rs", 1), ("api/mod.rs", 3), ("api/auth.rs", 2), ("api/v1.rs", 2), ("app/app_keys.rs", 1), ("vault.rs", 2)] {
        let text = std::fs::read_to_string(src.join(file)).unwrap().replace("\r\n", "\n");
        let lines: Vec<&str> = text.lines().collect();
        let at: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.trim_start().starts_with(MARK)).map(|(i, _)| i).collect();
        assert_eq!(at.len(), want, "{file}: the V1 cfg(test) markers changed; see this test's doc for what V1 does");
        for i in at {
            assert!(lines[i + 1..(i + 3).min(lines.len())].iter().any(|l| l.trim() == "#[cfg(test)]"), "{file}:{}: a V1 marker without its cfg(test)", i + 1);
        }
        total += want;
    }
    assert_eq!(total, 11);
    let main = std::fs::read_to_string(src.join("main.rs")).unwrap().replace("\r\n", "\n");
    assert!(main.contains("#[cfg(test)]\nmod remote;"), "mod remote is non-test: V1's checklist (this test's doc) applies");
}

/// The carrier's reader checks a length prefix against FRAME_MAX before it allocates or waits
/// for the body: an over-cap prefix is an error at once, not a 4 GiB buffer or a stalled read.
#[tokio::test]
async fn reader_refuses_an_over_cap_prefix_before_allocating() {
    timeout(BOUND, async {
        let (hk, gk) = (key(), key());
        let host = endpoint::bind(&hk, &direct()).await.unwrap();
        let guest = endpoint::bind(&gk, &direct()).await.unwrap();
        let at = host.bound_sockets().into_iter().find(|s| s.ip().is_loopback()).unwrap();
        let dial = guest.connect(EndpointAddr::new(hk.public()).with_ip_addr(at), ALPN);
        let accept = async { host.accept().await.unwrap().accept().unwrap().await.unwrap() };
        let (conn, accepted) = tokio::join!(dial, accept);
        let conn = conn.unwrap();
        let (mut tx, _rx) = conn.open_bi().await.unwrap();
        tx.write_all(&((FRAME_MAX + 1) as u32).to_be_bytes()).await.unwrap();
        let mut c = IrohCarrier::accepted(accepted).await.unwrap();
        let got = timeout(Duration::from_secs(3), c.recv()).await.expect("the reader waited for an over-cap body");
        assert!(matches!(got, Some(Err(_))), "{got:?}");
    })
    .await
    .expect("bounded");
}

/// A restart waits for a busy fixed port (the old endpoint letting go of it), up to the wait.
#[tokio::test]
async fn bind_waits_for_a_busy_port() {
    timeout(BOUND, async {
        let held = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let cfg = BindCfg { relay: RelayMode::Disabled, loopback: true, port };
        let freed = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            drop(held);
        });
        let ep = endpoint::bind(&key(), &cfg).await.expect("bound once the port came free");
        freed.await.unwrap();
        assert!(ep.bound_sockets().iter().any(|s| s.port() == port));
    })
    .await
    .expect("bounded");
}
