//! The remote-peer layer (docs/plan-shared-workspaces-v2.md §2.3): a carrier delivers frames,
//! a `Session` (acceptor) gates them before auth (I18), handshakes, and hands each `req` to
//! `api::v1::dispatch` on `Transport::Peer`, the only way in. Reusable by any peer kind:
//! the client's kind, not the transport, decides what a request may reach.
//!
//! P1 is the core: frames, wire messages, the acceptor, the dialer's state machine and an
//! in-memory carrier for tests. P2 adds the iroh carrier and the endpoint; pairing is V1's.

pub mod endpoint;
pub mod frame;
pub mod iroh_carrier;
#[cfg(test)]
mod iroh_tests;
pub mod linksm;
pub mod mem;
pub mod proof;
pub mod session;
pub mod wire;

use axum::body::Bytes;
use std::future::Future;

/// The transport identity a carrier verified for the other end (an iroh node id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransportId(pub [u8; 32]);

/// What `dispatch` learns about a peer request: the node id the carrier saw and the client
/// of the member pinned to it (B2 binds a signed `client_id` to it, I15).
#[derive(Clone, Debug, PartialEq)]
pub struct PeerCtx {
    pub node: TransportId,
    pub client_id: String,
    /// The member pinned to `node` (`PeerProof`'s member, I15).
    pub member_id: String,
}

/// One frame-carrying link to a peer. A frame is `u32 BE len ‖ JSON` (`frame`), whole.
///
/// `recv` must be cancel-safe (the session polls it against timers and replies): a carrier
/// over a byte stream reads frames in its own task and hands them over a channel. Each
/// future is `Send`, so a session over any carrier can be spawned.
pub trait Carrier: Send + 'static {
    /// The next whole frame; `None` once the peer has closed.
    fn recv(&mut self) -> impl Future<Output = Option<Result<Bytes, String>>> + Send;
    fn send(&mut self, frame: Bytes) -> impl Future<Output = Result<(), String>> + Send;
    fn peer(&self) -> TransportId;
}
