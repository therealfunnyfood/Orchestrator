//! An in-memory carrier: two ends joined by channels, each knowing the other's transport id.
//! Tests drive a session through it exactly as P2's iroh carrier will.

use super::{Carrier, TransportId};
use axum::body::Bytes;
use tokio::sync::mpsc;

pub struct MemCarrier {
    tx: mpsc::UnboundedSender<Bytes>,
    rx: mpsc::UnboundedReceiver<Bytes>,
    peer: TransportId,
}

/// Two joined ends: frames sent on one arrive on the other. `a` sees `b`'s id and back.
pub fn pair(a: TransportId, b: TransportId) -> (MemCarrier, MemCarrier) {
    let (atx, brx) = mpsc::unbounded_channel();
    let (btx, arx) = mpsc::unbounded_channel();
    (MemCarrier { tx: atx, rx: arx, peer: b }, MemCarrier { tx: btx, rx: brx, peer: a })
}

impl Carrier for MemCarrier {
    // `mpsc::UnboundedReceiver::recv` is cancel-safe.
    async fn recv(&mut self) -> Option<Result<Bytes, String>> {
        self.rx.recv().await.map(Ok)
    }

    async fn send(&mut self, frame: Bytes) -> Result<(), String> {
        self.tx.send(frame).map_err(|_| "the other end is gone".to_string())
    }

    fn peer(&self) -> TransportId {
        self.peer
    }
}
