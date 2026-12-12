//! The link's messages (§2.3), every one `deny_unknown_fields`: an unknown message or field is
//! a protocol error that closes the link. There is no control frame that reaches the Hub: a
//! subscription is a `req` row (`GET /v1/workspaces/{ws}/events`), never a frame of its own.
//! The version travels in `hello`/`resume` (`v`), so the ALPN / subprotocol (P2's carrier) is
//! the versionless `orch-link`, fixed forever.

use serde::{Deserialize, Serialize};

/// Protocol versions this build speaks.
pub const V_MIN: u32 = 1;
pub const V_MAX: u32 = 1;

/// Dialer to acceptor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase", deny_unknown_fields)]
pub enum Up {
    /// Pairing with an invite (V1 adds the bundle and commit-then-reveal).
    Hello { v: u32, invite_id: String },
    /// A paired member reconnecting.
    Resume { v: u32, client_id: String },
    /// One v1 request: the raw target (`/api/v1/...`), its auth header and body.
    Req { id: u64, method: String, target: String, auth: ReqAuth, body_b64: String },
    Ping {},
    Pong {},
}

/// The one v1 auth header a peer request carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum ReqAuth {
    /// `Authorization: Orch-Sig ...`
    Sig(String),
    /// `Orch-Intent: ...`
    Intent(String),
}

/// Acceptor to dialer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase", deny_unknown_fields)]
pub enum Down {
    Welcome { v: u32 },
    /// `min`/`max` are the versions this host speaks, sent with `update_needed`.
    Refused { code: RefuseCode, min: Option<u32>, max: Option<u32> },
    /// `retry_after` is the reply's `Retry-After` in whole seconds: the one HTTP header that
    /// crosses the link (an allowlist of one; any other header, or another form, is dropped).
    Res { id: u64, status: u16, body_b64: String, retry_after: Option<u64> },
    Ping {},
    Pong {},
    /// The session is over for a reason other than a refusal.
    Close { reason: CloseCode },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefuseCode {
    /// Every pairing refusal, one code (no oracle).
    InviteRefused,
    Revoked,
    UpdateNeeded,
    /// Over a pre-auth limit (I18); try again later.
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseCode {
    /// A bad or unexpected frame.
    Protocol,
    /// No handshake within the deadline.
    Timeout,
    /// Nothing heard for the dead interval.
    Dead,
}
