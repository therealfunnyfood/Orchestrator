//! The public API at `/api/v1` (docs/api-design.md).
//!
//! 0.7.0 is the foundation only, with no routes: the `By` proof that protected functions
//! take, the route table (empty) and the IPC coverage table, and the checks shared with the
//! legacy phone routes. Clients, pairing and the routes themselves come in 0.7.1.

pub mod auth;
// The tables are read by tests in 0.7.0, and by the router from 0.7.1.
#[allow(dead_code)]
pub mod routes;

#[cfg(test)]
mod legacy_tests;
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
    Window,
    Client(ClientProof),
}

impl By {
    /// The `via` recorded in audit lines and events: "window", or the proof's "phone:<fp>".
    pub fn via(&self) -> String {
        match self {
            By::Window => "window".into(),
            By::Client(p) => p.via(),
        }
    }

    pub fn is_window(&self) -> bool {
        matches!(self, By::Window)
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

    /// `ClientProof` is constructed only in api/auth.rs, and `By::Window` only in main.rs
    /// (design §6.1). mcp.rs and web.rs can build neither.
    #[test]
    fn client_proof_is_built_only_in_auth() {
        let files: &[(&str, &str)] = &[
            ("main.rs", include_str!("../main.rs")),
            ("app.rs", include_str!("../app.rs")),
            ("app/digest_app.rs", include_str!("../app/digest_app.rs")),
            ("app/needs_app.rs", include_str!("../app/needs_app.rs")),
            ("app/setreq_app.rs", include_str!("../app/setreq_app.rs")),
            ("app/xws_app.rs", include_str!("../app/xws_app.rs")),
            ("api/mod.rs", include_str!("mod.rs")),
            ("api/auth.rs", include_str!("auth.rs")),
            ("api/routes.rs", include_str!("routes.rs")),
            ("budget.rs", include_str!("../budget.rs")),
            ("business.rs", include_str!("../business.rs")),
            ("capacity.rs", include_str!("../capacity.rs")),
            ("claude_projects.rs", include_str!("../claude_projects.rs")),
            ("config.rs", include_str!("../config.rs")),
            ("digest.rs", include_str!("../digest.rs")),
            ("events.rs", include_str!("../events.rs")),
            ("inbox.rs", include_str!("../inbox.rs")),
            ("lines.rs", include_str!("../lines.rs")),
            ("mcp.rs", include_str!("../mcp.rs")),
            ("needs.rs", include_str!("../needs.rs")),
            ("notify.rs", include_str!("../notify.rs")),
            ("phone.rs", include_str!("../phone.rs")),
            ("queue.rs", include_str!("../queue.rs")),
            ("runner.rs", include_str!("../runner.rs")),
            ("schedule.rs", include_str!("../schedule.rs")),
            ("store.rs", include_str!("../store.rs")),
            ("updates.rs", include_str!("../updates.rs")),
            ("vault.rs", include_str!("../vault.rs")),
            ("web.rs", include_str!("../web.rs")),
            ("migrate.rs", include_str!("../migrate.rs")),
            ("setup.rs", include_str!("../setup.rs")),
            ("uninstall.rs", include_str!("../uninstall.rs")),
        ];
        for &(name, src) in files {
            let b = body(src);
            // The struct literal: `ClientProof {` (the type's own definition is in auth.rs).
            if name != "api/auth.rs" {
                assert!(!b.contains("ClientProof {"), "{name} constructs a ClientProof");
            }
            // Match arms (`By::Window =>`) name the variant without building it; api/mod.rs
            // defines it.
            let windows = b.matches("By::Window").count() - b.matches("By::Window =>").count();
            if name != "main.rs" && name != "api/mod.rs" {
                assert_eq!(windows, 0, "{name} builds By::Window");
            }
            if name == "mcp.rs" || name == "web.rs" {
                assert!(!b.contains("By::") && !b.contains("ClientProof"), "{name} must not touch By or ClientProof");
            }
        }
        assert!(body(include_str!("../main.rs")).contains("By::Window"), "main.rs passes By::Window from IPC");
    }
}
