//! The iroh carrier (§2.4): one QUIC bi-stream per link, ALPN `orch-link`, carrying whole
//! frames (`u32 BE len ‖ JSON`). The transport identity is the node id iroh's TLS verified.
//!
//! `recv` is cancel-safe because the stream is read in a task of its own, which hands whole
//! frames over a channel: a frame is never half-read when the session's `select!` drops a
//! `recv` future. The reader checks each length prefix against `FRAME_MAX` before it
//! allocates the body (the session then applies the tighter pre-auth cap on decode).

use super::frame::{self, FRAME_MAX};
use super::{Carrier, TransportId};
use axum::body::Bytes;
use iroh::endpoint::{Connection, ReadExactError, RecvStream, SendStream};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// The link's ALPN: versionless and fixed forever (the version travels in `hello`/`resume`,
/// so a peer on another version still completes TLS and gets `refused{update_needed}`).
pub const ALPN: &[u8] = b"orch-link";

/// Frames read ahead of the session (backpressure past that: the peer's stream stalls).
const READ_AHEAD: usize = 16;
/// How long a dropped carrier waits for its last frames to be acknowledged before closing.
const LINGER: Duration = Duration::from_secs(2);

pub struct IrohCarrier {
    conn: Connection,
    /// `None` only after `Drop` took it.
    send: Option<SendStream>,
    rx: mpsc::Receiver<Result<Bytes, String>>,
    reader: JoinHandle<()>,
    peer: TransportId,
}

impl IrohCarrier {
    /// The acceptor's side: the stream the dialer opens (it speaks first). `conn` is a
    /// connection whose full handshake has finished (never the 0.5-RTT path).
    pub async fn accepted(conn: Connection) -> Result<IrohCarrier, String> {
        let (send, recv) = conn.accept_bi().await.map_err(|e| e.to_string())?;
        Ok(Self::new(conn, send, recv))
    }

    /// The dialer's side: opens the stream (the peer learns of it with the first frame).
    pub async fn opened(conn: Connection) -> Result<IrohCarrier, String> {
        let (send, recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
        Ok(Self::new(conn, send, recv))
    }

    fn new(conn: Connection, send: SendStream, recv: RecvStream) -> IrohCarrier {
        let peer = TransportId(*conn.remote_id().as_bytes());
        let (tx, rx) = mpsc::channel(READ_AHEAD);
        let reader = tokio::spawn(read_frames(recv, tx));
        IrohCarrier { conn, send: Some(send), rx, reader, peer }
    }
}

/// Whole frames off the stream until it ends (clean end: the channel closes, `recv` gives
/// `None`) or fails (one `Err`, then the channel closes). The prefix is checked against
/// `FRAME_MAX` before the body is allocated.
async fn read_frames(mut recv: RecvStream, tx: mpsc::Sender<Result<Bytes, String>>) {
    loop {
        let mut prefix = [0u8; 4];
        match recv.read_exact(&mut prefix).await {
            Ok(()) => {}
            // The peer finished the stream between frames.
            Err(ReadExactError::FinishedEarly(0)) => return,
            Err(e) => {
                let _ = tx.send(Err(e.to_string())).await;
                return;
            }
        }
        let n = match frame::body_len(prefix, FRAME_MAX) {
            Ok(n) => n,
            Err(_) => {
                let _ = tx.send(Err("a frame over the cap".into())).await;
                return;
            }
        };
        let mut body = vec![0u8; n];
        if let Err(e) = recv.read_exact(&mut body).await {
            let _ = tx.send(Err(e.to_string())).await;
            return;
        }
        let mut whole = Vec::with_capacity(4 + n);
        whole.extend_from_slice(&prefix);
        whole.extend_from_slice(&body);
        if tx.send(Ok(Bytes::from(whole))).await.is_err() {
            return;
        }
    }
}

impl Carrier for IrohCarrier {
    // `mpsc::Receiver::recv` is cancel-safe.
    async fn recv(&mut self) -> Option<Result<Bytes, String>> {
        self.rx.recv().await
    }

    async fn send(&mut self, frame: Bytes) -> Result<(), String> {
        let s = self.send.as_mut().ok_or("the carrier is closed")?;
        s.write_all(&frame).await.map_err(|e| e.to_string())
    }

    fn peer(&self) -> TransportId {
        self.peer
    }
}

impl Drop for IrohCarrier {
    /// Finish the stream, give the peer up to `LINGER` to take the last frames (a refusal or
    /// close frame is written just before the session drops its carrier), then close.
    fn drop(&mut self) {
        self.reader.abort();
        let (conn, send) = (self.conn.clone(), self.send.take());
        let close = async move {
            if let Some(mut s) = send {
                if s.finish().is_ok() {
                    let _ = tokio::time::timeout(LINGER, s.stopped()).await;
                }
            }
            conn.close(0u32.into(), b"");
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn(close);
            }
            Err(_) => self.conn.close(0u32.into(), b""),
        }
    }
}
