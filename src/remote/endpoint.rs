//! The link endpoint (§2.4): one iroh endpoint per install, up only while something needs it
//! (a share, an invite, a joined share or a tombstone; none exists before V1), ALPN
//! `orch-link`.
//!
//! - Discovery is never configured (`presets::Minimal` sets only the crypto provider), so no
//!   address goes to a third party; peers dial by node id + relay URL + direct addresses.
//! - 0-RTT is off: iroh has no setting for its TLS server's session tickets, so it is kept out
//!   from both ends we control. Our dialer keeps no tickets (`max_tls_tickets(0)`: it never
//!   offers early data), and the accept loop reads a connection only after its full handshake
//!   (`incoming.accept()` awaited; the 0.5-RTT path is never taken).
//! - Pre-auth (I18): at most `preauth_total` incoming connections may be between the QUIC
//!   handshake and the acceptor (more are refused before their handshake), and each must open
//!   its stream within the handshake deadline. The acceptor then applies its own caps.

use super::iroh_carrier::{IrohCarrier, ALPN};
use super::session::{Acceptor, Directory, Serve};
use super::TransportId;
use iroh::endpoint::{presets, BindError, Incoming};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::timeout;

/// How to bind.
#[derive(Clone, Debug)]
pub struct BindCfg {
    /// iroh's public relays (`Default`), a self-hosted one (`custom`), or none (`Disabled`:
    /// direct only). V1 sets it from the relay setting.
    pub relay: RelayMode,
    /// 127.0.0.1 only (tests): nothing else is bound, so nothing can raise a firewall prompt.
    pub loopback: bool,
    /// UDP port; 0 = any free one.
    pub port: u16,
}

/// How long a restart waits for the old endpoint's port to come free.
const PORT_WAIT: Duration = Duration::from_secs(3);

/// Bind an endpoint with this node key. A busy fixed port (the old endpoint still letting go
/// of it on a restart) is retried for up to `PORT_WAIT`.
pub async fn bind(key: &SecretKey, cfg: &BindCfg) -> Result<Endpoint, String> {
    let deadline = tokio::time::Instant::now() + PORT_WAIT;
    loop {
        let mut b = Endpoint::builder(presets::Minimal).secret_key(key.clone()).alpns(vec![ALPN.to_vec()]).relay_mode(cfg.relay.clone())
            // No session tickets kept: this side never offers 0-RTT when it dials.
            .max_tls_tickets(0);
        if cfg.loopback {
            b = b.clear_ip_transports().bind_addr((Ipv4Addr::LOCALHOST, cfg.port)).map_err(|e| e.to_string())?;
        } else if cfg.port != 0 {
            b = b.bind_addr((Ipv4Addr::UNSPECIFIED, cfg.port)).map_err(|e| e.to_string())?;
        }
        #[cfg(test)]
        let b = b.ca_tls_config(iroh::tls::CaTlsConfig::insecure_skip_verify());
        match b.bind().await {
            Ok(ep) => return Ok(ep),
            // Only a busy port is waited for; any other bind error fails at once.
            Err(BindError::Sockets { source, .. }) if source.kind() == std::io::ErrorKind::AddrInUse && cfg.port != 0 && tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(e) => return Err(format!("couldn't open the link endpoint: {e}")),
        }
    }
}

/// Dial a peer pinned by node id; iroh's TLS refuses any other key at that address.
pub async fn dial(ep: &Endpoint, addr: EndpointAddr) -> Result<IrohCarrier, String> {
    let conn = ep.connect(addr, ALPN).await.map_err(|e| e.to_string())?;
    IrohCarrier::opened(conn).await
}

/// The node id of a key, as the carrier reports it.
pub fn node_id(id: EndpointId) -> TransportId {
    TransportId(*id.as_bytes())
}

/// Accept connections until the endpoint closes, each into the acceptor.
pub async fn accept_loop<S: Serve, D: Directory>(ep: Endpoint, acc: Arc<Acceptor<S, D>>) {
    let (cap, deadline) = (acc.limits().preauth_total, acc.limits().handshake);
    let pending = Arc::new(Semaphore::new(cap));
    while let Some(inc) = ep.accept().await {
        let Ok(permit) = pending.clone().try_acquire_owned() else {
            inc.refuse();
            continue;
        };
        let acc = acc.clone();
        tokio::spawn(async move {
            let Ok(Some(carrier)) = timeout(deadline, handshake(inc)).await else { return };
            drop(permit);
            acc.accept(carrier).await;
        });
    }
}

/// An incoming connection, once its full handshake has finished and its stream is open.
async fn handshake(inc: Incoming) -> Option<IrohCarrier> {
    let conn = inc.accept().ok()?.await.ok()?;
    IrohCarrier::accepted(conn).await.ok()
}

/// The endpoint's lifecycle: `sync(true)` brings it up (bind + accept loop), `sync(false)`
/// takes it down (every link closes). Idempotent; the app calls it on every tick.
pub struct Link<S, D> {
    acc: Arc<Acceptor<S, D>>,
    cfg: BindCfg,
    up: Mutex<Option<(Endpoint, JoinHandle<()>)>>,
}

impl<S: Serve, D: Directory> Link<S, D> {
    pub fn new(acc: Acceptor<S, D>, cfg: BindCfg) -> Self {
        Link { acc: Arc::new(acc), cfg, up: Mutex::new(None) }
    }

    /// Up while `needed`, with this node key (asked for only when the endpoint comes up).
    pub async fn sync(&self, needed: bool, key: impl FnOnce() -> Result<SecretKey, String>) -> Result<(), String> {
        let mut up = self.up.lock().await;
        match (needed, up.is_some()) {
            (true, false) => {
                let ep = bind(&key()?, &self.cfg).await?;
                let task = tokio::spawn(accept_loop(ep.clone(), self.acc.clone()));
                *up = Some((ep, task));
            }
            (false, true) => {
                if let Some((ep, task)) = up.take() {
                    task.abort();
                    ep.close().await;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The running endpoint, if up.
    pub async fn endpoint(&self) -> Option<Endpoint> {
        self.up.lock().await.as_ref().map(|(ep, _)| ep.clone())
    }
}
