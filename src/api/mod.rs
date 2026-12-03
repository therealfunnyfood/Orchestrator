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
pub(crate) mod v1_media;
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

pub use auth::ClientProof;

/// Who is acting when a protected function runs (decide, pause, done, the phone switches).
///
/// `By::Window` is built only in main.rs, from the window's IPC channel, which agents can't
/// reach. `By::Client` carries a `ClientProof`, which only api/auth.rs can build, after a
/// signature check. mcp.rs and web.rs can build neither (a test in this module checks).
#[derive(Clone, Debug)]
pub enum By {
    Window(crate::WindowSeal),
    Client(ClientProof),
}

impl By {
    /// The `via` recorded in audit lines and events: "window", or the proof's "phone:<fp>".
    pub fn via(&self) -> String {
        match self {
            By::Window(_) => "window".into(),
            By::Client(p) => p.via(),
        }
    }

    pub fn is_window(&self) -> bool {
        matches!(self, By::Window(_))
    }

    /// A v1 client's phone-signed intent (the user's own, §1.6).
    pub fn is_intent(&self) -> bool {
        matches!(self, By::Client(p) if p.kind() == auth::ProofKind::Intent)
    }

    /// May this start things again (resume, unpause)? The window, or a phone's signature.
    pub fn may_start(&self) -> bool {
        match self {
            By::Window(_) => true,
            By::Client(p) => matches!(p.kind(), auth::ProofKind::LegacyPhone | auth::ProofKind::Intent),
        }
    }

    /// `by` in pause events and audit lines: "user" for the window or a signing phone,
    /// "agent" for a holder of the shared token.
    pub fn name(&self) -> &'static str {
        match self {
            By::Window(_) => "user",
            By::Client(p) if p.kind() == auth::ProofKind::LegacyPhone => "user",
            // A phone-signed v1 intent: the user's own (§1.6).
            By::Client(p) if p.kind() == auth::ProofKind::Intent => "user",
            // A v1 client's unsigned request: never the user (S7).
            By::Client(p) if p.kind() == auth::ProofKind::Request => "client",
            By::Client(_) => "agent",
        }
    }

    /// For audit lines: "by=user" from the window, "by=<name> via=<via>" otherwise.
    pub fn words(&self) -> String {
        if self.is_window() { "by=user".into() } else { format!("by={} via={}", self.name(), self.via()) }
    }

    /// Who did it, in words for an agent: "the user", or "a paired API client (<name>)"
    /// for a v1 client's unsigned request, never the user's (B1, S7).
    pub fn who(&self) -> String {
        match self {
            By::Client(p) if p.kind() == auth::ProofKind::Request => format!("a paired API client ({})", p.name()),
            By::Client(p) if p.kind() == auth::ProofKind::TokenOnly => "a holder of the shared token".into(),
            _ => "the user".into(),
        }
    }

    /// A v1 client's name, for "via <name>" labels (None for the window and phones).
    pub fn client_name(&self) -> Option<String> {
        match self {
            By::Client(p) if p.kind() == auth::ProofKind::Request => Some(if p.name().is_empty() { p.via() } else { p.name().to_string() }),
            _ => None,
        }
    }

    /// How a note typed with the action is labelled for an agent: the user's own words, or
    /// "(via <name>)" for a client, never as the user's.
    pub fn note_label(&self) -> String {
        match self {
            By::Client(p) if p.kind() == auth::ProofKind::Request => format!("Note (via {})", p.name()),
            By::Client(p) if p.kind() == auth::ProofKind::TokenOnly => "Note (via the shared token)".into(),
            _ => "Their note".into(),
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
    /// The part of a source file before its first test module (`#[cfg(test)]` then `mod`).
    fn body(src: &str) -> &str {
        let mut at = 0;
        while let Some(i) = src[at..].find("#[cfg(test)]") {
            let i = at + i;
            let rest = src[i + 12..].trim_start();
            if rest.starts_with("mod ") || rest.starts_with("pub mod ") {
                return &src[..i];
            }
            at = i + 12;
        }
        src
    }

    /// Every .rs file under src/, with its path relative to src/ ("api/auth.rs").
    fn sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, root, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    out.push((rel, std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n")));
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = vec![];
        walk(&root, &root, &mut out);
        out
    }

    /// `ClientProof` is constructed only in api/auth.rs, and `By::Window` only in main.rs's
    /// window_entry (design §6.1). The compiler enforces both (private fields); this scan
    /// keeps it visible: mcp.rs and web.rs touch neither.
    #[test]
    fn client_proof_is_built_only_in_auth() {
        let files = sources();
        assert!(files.len() >= 30, "found only {} source files", files.len());
        for (name, src) in &files {
            let b = body(src);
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
        const SITES: [&str; 6] = ["legacy", "token_only", "finish", "intent_verify", "intent_consume_chat", "consume_kind_rule_for_test"];
        let files = sources();
        let mut found = vec![];
        for (name, src) in &files {
            let src = body(src);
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
