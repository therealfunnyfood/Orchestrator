//! The public API at `/api/v1` (docs/api-design.md).
//!
//! 0.7.0 is the foundation only, with no routes: the `By` proof that protected functions
//! take, the route table (empty) and the IPC coverage table, and the checks shared with the
//! legacy phone routes. Clients, pairing and the routes themselves come in 0.7.1.

pub mod auth;
pub mod clients;
pub mod intents;
pub mod routes;
pub mod settings_v1;
pub mod taint;
pub mod v1;
pub(crate) mod v1_events;
mod v1_intents;
mod v1_pipeline_intents;
mod v1_pipelines;
pub(crate) mod v1_media;
pub(crate) mod v1_preview;
mod v1_routes;
mod v1_settings;
mod v1_writes;

#[cfg(test)]
mod legacy_tests;
#[cfg(test)]
mod v073_settings_tests;
#[cfg(test)]
mod v1_intent_tests;
#[cfg(test)]
mod v1b_intent_tests;
#[cfg(test)]
mod v1b2_tests;
#[cfg(test)]
mod v1b2_probe_tests;
#[cfg(test)]
mod v1b2_taint_tests;
#[cfg(test)]
mod v1b2_caps_tests;
#[cfg(test)]
mod v1b2_media_tests;
#[cfg(test)]
mod v1b2_paths_tests;
#[cfg(test)]
mod v1b2_limits_tests;
#[cfg(test)]
mod v1b_review_tests;
#[cfg(test)]
pub(crate) mod v1_tests;
#[cfg(test)]
mod v1_stream_tests;
#[cfg(test)]
mod vectors;
#[cfg(test)]
mod pairing_tests;
#[cfg(test)]
mod grants_edit_tests;
#[cfg(test)]
mod v1_pipelines_tests;
#[cfg(test)]
mod v1_pipeline_intent_tests;

pub use auth::ClientProof;

/// How a v1 request reached `v1::dispatch` (docs/plan-shared-workspaces-v2.md §2.3). It
/// never decides who may reach a row (the client's kind does); the one transport rule is
/// that a peer link never reaches the pairing or preview special routes.
pub(crate) enum Transport {
    /// The HTTP listener on 127.0.0.1, after `v1::gate_http`.
    Loopback,
    /// A remote peer's carrier (`src/remote/`), with what the carrier saw.
    // V1 removes this cfg(test) (its dialer and the endpoint wiring are the first non-test users).
    #[cfg(test)]
    Peer(crate::remote::PeerCtx),
}

impl Transport {
    pub(crate) fn is_peer(&self) -> bool {
        match self {
            Transport::Loopback => false,
            // V1 removes this cfg(test).
            #[cfg(test)]
            Transport::Peer(_) => true,
        }
    }
}

/// Who is acting when a protected function runs (decide, pause, done, the phone switches).
///
/// `By::Window` is built only in main.rs, from the window's IPC channel, which agents can't
/// reach. `By::Client` carries a `ClientProof`, which only api/auth.rs can build, after a
/// signature check. `By::Peer` carries a `PeerProof` (a shared workspace's guest), which only
/// `remote::proof` builds, called only from api/auth.rs. mcp.rs and web.rs can build none
/// (a test in this module checks). A `Peer` never reads as the user (I9): every method below
/// names it explicitly.
#[derive(Clone, Debug)]
pub enum By {
    Window(crate::WindowSeal),
    Client(ClientProof),
    /// A guest's verified request over its member's carrier (§2.3, I15).
    // V1 removes this cfg(test) (`src/remote/` is test-only until then).
    #[cfg(test)]
    Peer(crate::remote::proof::PeerProof),
}

impl By {
    /// The `via` recorded in audit lines and events: "window", the proof's "phone:<fp>", or
    /// "guest:<member_id>".
    pub fn via(&self) -> String {
        match self {
            By::Window(_) => "window".into(),
            By::Client(p) => p.via(),
            #[cfg(test)]
            By::Peer(p) => format!("guest:{}", p.member_id()),
        }
    }

    pub fn is_window(&self) -> bool {
        match self {
            By::Window(_) => true,
            By::Client(_) => false,
            #[cfg(test)]
            By::Peer(_) => false,
        }
    }

    /// A v1 client's phone-signed intent (the user's own, §1.6). A guest never sends one.
    pub fn is_intent(&self) -> bool {
        match self {
            By::Window(_) => false,
            By::Client(p) => p.kind() == auth::ProofKind::Intent,
            #[cfg(test)]
            By::Peer(_) => false,
        }
    }

    /// May this start things again (resume, unpause)? The window, or a phone's signature.
    pub fn may_start(&self) -> bool {
        match self {
            By::Window(_) => true,
            By::Client(p) => matches!(p.kind(), auth::ProofKind::LegacyPhone | auth::ProofKind::Intent),
            #[cfg(test)]
            By::Peer(_) => false,
        }
    }

    /// `by` in pause events and audit lines: "user" for the window or a signing phone,
    /// "agent" for a holder of the shared token, "guest" for a shared workspace's guest.
    pub fn name(&self) -> &'static str {
        match self {
            By::Window(_) => "user",
            By::Client(p) if p.kind() == auth::ProofKind::LegacyPhone => "user",
            // A phone-signed v1 intent: the user's own (§1.6).
            By::Client(p) if p.kind() == auth::ProofKind::Intent => "user",
            // A v1 client's unsigned request: never the user (S7).
            By::Client(p) if p.kind() == auth::ProofKind::Request => "client",
            By::Client(_) => "agent",
            #[cfg(test)]
            By::Peer(_) => "guest",
        }
    }

    /// For audit lines: "by=user" from the window, "by=<name> via=<via>" otherwise.
    pub fn words(&self) -> String {
        match self {
            By::Window(_) => "by=user".into(),
            By::Client(_) => format!("by={} via={}", self.name(), self.via()),
            #[cfg(test)]
            By::Peer(_) => format!("by={} via={}", self.name(), self.via()),
        }
    }

    /// Who did it, in words for an agent: "the user", or "a paired API client (<name>)"
    /// for a v1 client's unsigned request, never the user's (B1, S7); "a guest (<name>)"
    /// for a shared workspace's guest (I9).
    pub fn who(&self) -> String {
        match self {
            By::Window(_) => "the user".into(),
            By::Client(p) if p.kind() == auth::ProofKind::Request => format!("a paired API client ({})", p.name()),
            By::Client(p) if p.kind() == auth::ProofKind::TokenOnly => "a holder of the shared token".into(),
            By::Client(_) => "the user".into(),
            #[cfg(test)]
            By::Peer(p) => format!("a guest ({})", p.name()),
        }
    }

    /// A v1 client's name, for "via <name>" labels (None for the window and phones).
    pub fn client_name(&self) -> Option<String> {
        match self {
            By::Window(_) => None,
            By::Client(p) if p.kind() == auth::ProofKind::Request => Some(if p.name().is_empty() { p.via() } else { p.name().to_string() }),
            By::Client(_) => None,
            #[cfg(test)]
            By::Peer(p) => Some(format!("guest {}", p.name())),
        }
    }

    /// How a note typed with the action is labelled for an agent: the user's own words, or
    /// "(via <name>)" for a client or a guest, never as the user's.
    pub fn note_label(&self) -> String {
        match self {
            By::Window(_) => "Their note".into(),
            By::Client(p) if p.kind() == auth::ProofKind::Request => format!("Note (via {})", p.name()),
            By::Client(p) if p.kind() == auth::ProofKind::TokenOnly => "Note (via the shared token)".into(),
            By::Client(_) => "Their note".into(),
            #[cfg(test)]
            By::Peer(p) => format!("Note (via guest {})", p.name()),
        }
    }

    /// A window proof for tests.
    #[cfg(test)]
    pub fn window_for_test() -> By {
        By::Window(crate::test_seal())
    }
}

/// What a chat function needs to know about who wrote: a `By` (the window, a client's
/// request "via") or a phone's "you" chat proof (`ClientProof<Chat>`). Only chat functions
/// (answering an ordinary question) take `&dyn Actor`; every decision function takes `&By`,
/// which a chat proof can't become.
pub trait Actor {
    fn name(&self) -> &'static str;
    fn via(&self) -> String;
    fn who(&self) -> String;
    fn client_name(&self) -> Option<String>;
    fn words(&self) -> String {
        if self.via() == "window" { "by=user".into() } else { format!("by={} via={}", self.name(), self.via()) }
    }
}

impl Actor for By {
    fn name(&self) -> &'static str {
        By::name(self)
    }
    fn via(&self) -> String {
        By::via(self)
    }
    fn who(&self) -> String {
        By::who(self)
    }
    fn client_name(&self) -> Option<String> {
        By::client_name(self)
    }
    fn words(&self) -> String {
        By::words(self)
    }
}

/// A "you" chat proof: the user's own words, with no "via" label.
impl Actor for ClientProof<auth::Chat> {
    fn name(&self) -> &'static str {
        "user"
    }
    fn via(&self) -> String {
        ClientProof::via(self)
    }
    fn who(&self) -> String {
        "the user".into()
    }
    fn client_name(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use crate::test_scan::{production as body, sources};

    /// I9: a guest (`By::Peer`) never reads as the user, through any `By` method or the
    /// `Actor` view of it.
    #[test]
    fn peer_never_reads_as_user() {
        let ctx = crate::remote::PeerCtx { node: crate::remote::TransportId([7; 32]), client_id: "cg".into(), member_id: "m1".into() };
        let p = crate::remote::proof::guest(&ctx, "cg", super::clients::GUEST_KIND, "Sam").expect("a guest of this node");
        assert_eq!(p.client_id(), "cg");
        let by = super::By::Peer(p);
        assert!(!by.is_window() && !by.is_intent() && !by.may_start());
        assert_eq!(by.name(), "guest");
        assert_eq!(by.via(), "guest:m1");
        assert_eq!(by.words(), "by=guest via=guest:m1");
        assert_eq!(by.who(), "a guest (Sam)");
        assert_eq!(by.client_name().as_deref(), Some("guest Sam"));
        assert_eq!(by.note_label(), "Note (via guest Sam)");
        let a: &dyn super::Actor = &by;
        assert_eq!((a.name(), a.via(), a.who(), a.words()), ("guest", "guest:m1".to_string(), "a guest (Sam)".to_string(), "by=guest via=guest:m1".to_string()));
        // Only a guest of this very node gets a proof.
        assert!(crate::remote::proof::guest(&ctx, "cg", "phone-direct", "Sam").is_none(), "another kind");
        assert!(crate::remote::proof::guest(&ctx, "cx", super::clients::GUEST_KIND, "Sam").is_none(), "another member's client");
        let no_member = crate::remote::PeerCtx { member_id: String::new(), ..ctx };
        assert!(crate::remote::proof::guest(&no_member, "cg", super::clients::GUEST_KIND, "Sam").is_none(), "no member");
    }

    /// I9: a `PeerProof` is built only in src/remote/proof.rs, and its constructor is called
    /// only from api/auth.rs (after the signature check). Test code is left out.
    #[test]
    fn peer_proof_only_in_remote() {
        let files = sources();
        let mut calls = 0;
        for (name, src) in &files {
            let b = src.split("#[cfg(test)]\nmod tests").next().unwrap();
            if name.ends_with("_tests.rs") || name == "test_scan.rs" {
                continue;
            }
            if name != "remote/proof.rs" {
                assert!(!b.contains("PeerProof {") && !b.contains("PeerProof{"), "{name} builds a PeerProof");
            }
            let n = b.matches("proof::guest(").count();
            if name == "api/auth.rs" {
                calls += n;
            } else {
                assert_eq!(n, 0, "{name} calls remote::proof::guest");
            }
        }
        assert_eq!(calls, 1, "auth.rs maps a verified guest to its proof in one place");
    }

    /// `ClientProof` is constructed only in api/auth.rs, and `By::Window` only in main.rs's
    /// window_entry (design §6.1). The compiler enforces both (private fields); this scan
    /// keeps it visible: mcp.rs and web.rs touch neither.
    #[test]
    fn client_proof_is_built_only_in_auth() {
        let files = sources();
        assert!(files.len() >= 30, "found only {} source files", files.len());
        for (name, src) in &files {
            let b = &body(name, src);
            if name != "api/auth.rs" {
                assert!(!b.contains("ClientProof {"), "{name} constructs a ClientProof");
            }
            if name != "main.rs" {
                assert!(!b.contains("WindowSeal(())"), "{name} builds a WindowSeal");
            }
            if name == "mcp.rs" || name == "web.rs" {
                assert!(!b.contains("By::") && !b.contains("ClientProof") && !b.contains("WindowSeal"), "{name} must not touch By, ClientProof or WindowSeal");
            }
        }
        let main = &files.iter().find(|(n, _)| n == "main.rs").unwrap().1;
        let entry = &main[main.find("mod window_entry {").expect("main.rs has window_entry")..];
        let entry = &entry[..entry.find("\n}\n").unwrap()];
        assert_eq!(main.matches("WindowSeal(())").count(), entry.matches("WindowSeal(())").count(), "WindowSeal is built only inside window_entry");
    }

    /// review-072s2a X7: every `ClientProof { … }` literal (with or without a turbofish)
    /// is one of the six known sites in api/auth.rs, no impl of ClientProof builds one as
    /// `Self { … }` and nothing names it another way (review-072b2-s2b LOW 5), nothing in
    /// src converts a proof (`From`/`Into` for `ClientProof`, a method on every `K`
    /// returning a proof), and the only `transmute` in src is native_allow.rs's window
    /// procedure. With
    /// `chat_proof_compile_fail` this keeps a `ClientProof<Chat>` from becoming a decision
    /// proof.
    #[test]
    fn client_proof_literals_are_only_the_known_sites() {
        // (the function holding the literal) in api/auth.rs.
        const SITES: [&str; 6] = ["legacy", "token_only", "finish", "intent_verify", "intent_consume_chat", "grant_for_test"];
        let files = sources();
        let mut found = vec![];
        for (name, src) in &files {
            let src = &body(name, src);
            let mut at = 0;
            while let Some(i) = src[at..].find("ClientProof") {
                let i = at + i;
                at = i + "ClientProof".len();
                let mut rest = &src[at..];
                if let Some(r) = rest.strip_prefix("::") {
                    rest = r;
                }
                if rest.starts_with('<') {
                    let Some(close) = rest.find('>') else { continue };
                    rest = &rest[close + 1..];
                }
                if !rest.trim_start().starts_with('{') {
                    continue;
                }
                // `impl … ClientProof<…> {`, `struct ClientProof<…> {`, `-> ClientProof {`
                // and `for ClientProof<…> {` open a block, not a literal.
                let line = &src[src[..i].rfind('\n').map_or(0, |n| n + 1)..i];
                let t = line.trim();
                if t.starts_with("impl") || t.starts_with("//") || t.ends_with("struct") || t.ends_with("->") || t.ends_with(" for") {
                    continue;
                }
                assert_eq!(name, "api/auth.rs", "{name} builds a ClientProof: {line}");
                let f = src[..i].rfind("fn ").map(|f| &src[f + 3..]).unwrap();
                found.push(f[..f.find(['(', '<']).unwrap()].to_string());
            }
            let b = src;
            let code = |at: usize| !b[b[..at].rfind('\n').map_or(0, |n| n + 1)..at].contains("//");
            let word = |at: usize, w: &str| {
                let before = b[..at].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                let after = b[at + w.len()..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                before && after && code(at)
            };
            // review-072b2-s2b LOW 5: inside an impl of ClientProof (inherent or a trait,
            // any `<…>`), `Self { … }` is a literal the scan above can't see. There is
            // none: every literal is spelled `ClientProof {` at a known site. The block is
            // read up to the next `}` in column 0 (an item's end; a one-line impl reads
            // further, which only makes the check stricter).
            for (i, _) in b.match_indices("impl").filter(|(i, _)| word(*i, "impl")) {
                let Some(open) = b[i..].find('{').map(|o| i + o) else { continue };
                if !b[i..open].contains("ClientProof") {
                    continue;
                }
                let block = &b[open..open + b[open..].find("\n}").unwrap_or(b.len() - open)];
                for (j, _) in block.match_indices("Self") {
                    let at = open + j;
                    let literal = word(at, "Self") && b[at + 4..].trim_start().starts_with('{') && !b[..at].trim_end().ends_with("->");
                    let line = &b[b[..at].rfind('\n').map_or(0, |n| n + 1)..];
                    assert!(!literal, "{name} builds a ClientProof as `Self {{ … }}` in `{}`: {}", b[i..open].trim(), &line[..line.find('\n').unwrap_or(line.len())]);
                }
            }
            // review-072b2-s2b-rr1 LOW (mutation O6): a `Self { … }` built by a macro sits
            // outside any impl block. So auth.rs has no `Self { … }` literal anywhere, and
            // no source defines a macro (one defined elsewhere could still be called in
            // auth.rs, where the private fields are visible).
            if name == "api/auth.rs" {
                for (at, _) in b.match_indices("Self").filter(|(at, _)| word(*at, "Self")) {
                    let literal = b[at + 4..].trim_start().starts_with('{') && !b[..at].trim_end().ends_with("->");
                    let line = &b[b[..at].rfind('\n').map_or(0, |n| n + 1)..];
                    assert!(!literal, "api/auth.rs has a `Self {{ … }}` literal: {}", &line[..line.find('\n').unwrap_or(line.len())]);
                }
            }
            for (at, _) in b.match_indices("macro_rules!").filter(|(at, _)| code(*at)) {
                let line = &b[b[..at].rfind('\n').map_or(0, |n| n + 1)..];
                panic!("{name} defines a macro, which could build a ClientProof out of sight: {}", &line[..line.find('\n').unwrap_or(line.len())]);
            }
            // No other name for ClientProof: `type X = …ClientProof…;` or `… ClientProof as X`
            // in a `use`, whose `X { … }` neither scan would see.
            for (i, _) in b.match_indices("type").filter(|(i, _)| word(*i, "type")) {
                let stmt = &b[i..i + b[i..].find(';').unwrap_or(b.len() - i)];
                assert!(!(stmt.contains('=') && stmt.contains("ClientProof")), "{name} names ClientProof another way: {stmt}");
            }
            for (i, _) in b.match_indices("use").filter(|(i, _)| word(*i, "use")) {
                let stmt = &b[i..i + b[i..].find(';').unwrap_or(b.len() - i)];
                let renamed = stmt.split("ClientProof").skip(1).any(|r| r.trim_start().starts_with("as") && r.trim_start()[2..].starts_with(char::is_whitespace));
                assert!(!renamed, "{name} names ClientProof another way: {stmt}");
            }
            // An `impl From<…>`/`impl Into<…>` from or for a ClientProof, on one line or
            // split (the impl header up to its `{`).
            for (i, _) in b.match_indices("impl") {
                let head = &b[i..];
                let head = &head[..head.find('{').unwrap_or(head.len())];
                if (head.contains("From<") || head.contains("Into<")) && head.contains("ClientProof") {
                    panic!("{name} converts a ClientProof: {head}");
                }
            }
            for (i, _) in b.match_indices("transmute") {
                let line = &b[b[..i].rfind('\n').map_or(0, |n| n + 1)..];
                assert!(name == "native_allow.rs" && line.contains("transmute::<isize, WNDPROC>"), "{name} has a transmute: {}", &line[..line.find('\n').unwrap_or(line.len())]);
            }
        }
        found.sort();
        let mut want: Vec<String> = SITES.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(found, want, "ClientProof literals in api/auth.rs");
        // No method on every K hands back a proof of another use.
        let auth = &files.iter().find(|(n, _)| n == "api/auth.rs").unwrap().1;
        let generic = &auth[auth.find("impl<K> ClientProof<K> {").expect("auth.rs has impl<K> ClientProof<K>")..];
        let generic = &generic[..generic.find("\n}").unwrap()];
        assert!(!generic.contains("-> ClientProof") && !generic.contains("-> Self") && !generic.contains("PhantomData"), "a method on every ClientProof<K> returns a proof");
    }
}
