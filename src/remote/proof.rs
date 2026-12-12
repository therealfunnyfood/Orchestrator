//! `PeerProof`: who a guest's request is, once its signature verified over the carrier that
//! member's node id is pinned to (docs/plan-shared-workspaces-v2.md §2.3, I9, I15).
//!
//! Its fields are private and `guest` is its only constructor, so a proof exists only for a
//! `guest`-kind client whose signed id is the client of the member the carrier saw. Only
//! api/auth.rs calls `guest`, after the signature check (a source scan checks both).

use super::PeerCtx;

use crate::api::clients::GUEST_KIND;

/// A verified guest: the member pinned to the node its carrier saw, and its client.
#[derive(Clone, Debug)]
pub struct PeerProof {
    member_id: String,
    client_id: String,
    name: String,
}

/// The proof for a verified signature by client `client_id` (of `kind`, named `name`) over
/// the carrier `ctx`: only a `guest`-kind client, and only the client of the member pinned to
/// that node (I15). Anything else is `None` (refused by the caller).
pub(crate) fn guest(ctx: &PeerCtx, client_id: &str, kind: &str, name: &str) -> Option<PeerProof> {
    use subtle::ConstantTimeEq;
    let (a, b) = (ctx.client_id.as_bytes(), client_id.as_bytes());
    let bound = a.len() == b.len() && bool::from(a.ct_eq(b));
    (kind == GUEST_KIND && bound && !ctx.member_id.is_empty())
        .then(|| PeerProof { member_id: ctx.member_id.clone(), client_id: client_id.to_string(), name: name.to_string() })
}

impl PeerProof {
    pub fn member_id(&self) -> &str {
        &self.member_id
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// The guest's display name.
    pub fn name(&self) -> &str {
        &self.name
    }
}
