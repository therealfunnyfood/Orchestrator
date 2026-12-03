//! The phone-frame (web) source: device presets and the URL rules (docs/device-preview-design.md
//! §1a, §4).
//!
//! The frame is an iframe in the window's page, so what it may load is decided here, on the
//! backend, never in the page:
//! - `http`/`https` only; no user info, backslash, `%` in the host, spaces or control characters;
//! - loopback (`localhost`, `127.0.0.0/8`, `[::1]`) loads at once; any other host needs the
//!   user's "Load" click (`web_url_approved`, a window-only op);
//! - the app's own origin (any loopback host on the app's port) is refused: a frame there would
//!   be same-origin with the window and could reach its IPC channel;
//! - a URL holding the app's token is refused (the frame must never carry it);
//! - a host the browser would read as an IPv4 number (`2130706433`, `0x7f.1`, `127.1`) must be
//!   written as four plain numbers, so the check and the browser agree on the address.

use std::net::{Ipv4Addr, Ipv6Addr};

/// A device preset (CSS px, portrait).
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub w: u32,
    pub h: u32,
}

/// The presets of §1a. `custom` (any W×H in `CUSTOM_MIN..=CUSTOM_MAX`) is the extra choice.
pub const PRESETS: &[Preset] = &[
    Preset { id: "iphone-se", name: "iPhone SE", w: 375, h: 667 },
    Preset { id: "iphone-61", name: "iPhone 6.1\"", w: 393, h: 852 },
    Preset { id: "iphone-67", name: "iPhone 6.7\"", w: 430, h: 932 },
    Preset { id: "pixel-8", name: "Pixel 8", w: 412, h: 915 },
    Preset { id: "android-small", name: "Small Android", w: 360, h: 780 },
    Preset { id: "ipad-mini", name: "iPad mini", w: 744, h: 1133 },
];

pub const CUSTOM_MIN: u32 = 200;
pub const CUSTOM_MAX: u32 = 3000;
pub const ZOOM_MIN: u32 = 50;
pub const ZOOM_MAX: u32 = 200;
pub const URL_MAX: usize = 2048;

/// The banner the panel always shows for this source (§1a).
pub const BANNER: &str = "Web preview at phone size in this app's browser engine. Not real iOS Safari or a native app.";

/// What a checked URL may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlKind {
    /// A loopback dev server: loads at once.
    Loopback,
    /// Any other host: loads only after the user's "Load <host>" click.
    NeedsLoad { host: String },
}

/// A URL that passed the rules: `url` is the form the frame loads (host lower-cased).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub url: String,
    pub host: String,
    pub kind: UrlKind,
}

/// Check a preview URL against the rules above. `app_port` is the app's own HTTP port and
/// `token` its shared token (both refused).
pub fn check_url(raw: &str, app_port: u16, token: &str) -> Result<Checked, String> {
    if raw.is_empty() || raw.len() > URL_MAX {
        return Err(format!("the URL must be 1 to {URL_MAX} characters"));
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\' || !c.is_ascii()) {
        return Err("the URL has a space, a backslash or a character it can't have".into());
    }
    if !token.is_empty() && raw.contains(token) {
        return Err("the URL has the app's token in it".into());
    }
    let (scheme, rest) = raw.split_once("://").ok_or("the URL must start with http:// or https://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return Err("only http and https URLs can be previewed".into()),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let tail = rest.strip_prefix(authority).unwrap_or("");
    if authority.contains('@') {
        return Err("the URL can't have a user name or password".into());
    }
    // Host and port: `[v6]:port`, `host:port` or a bare host; `port` is the text after ':'.
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (inside, after) = v6.split_once(']').ok_or("bad IPv6 address")?;
            let port = match after {
                "" => None,
                a => Some(a.strip_prefix(':').ok_or("bad IPv6 address")?),
            };
            (format!("[{inside}]"), port)
        }
        None => match authority.split_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (authority.to_string(), None),
        },
    };
    let port = match port {
        None => default_port,
        Some(d) => Some(d).filter(|d| !d.is_empty() && d.len() <= 5 && d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|d| d.parse::<u16>().ok()).filter(|p| *p != 0).ok_or("bad port")?,
    };
    let host = host.to_ascii_lowercase();
    let loopback = host_is_loopback(&host)?;
    if loopback && port == app_port {
        return Err("that's this app's own address; it can't be shown in the preview".into());
    }
    let shown_port = if port == default_port { String::new() } else { format!(":{port}") };
    let url = format!("{scheme}://{host}{shown_port}{tail}");
    let kind = if loopback { UrlKind::Loopback } else { UrlKind::NeedsLoad { host: host.clone() } };
    Ok(Checked { url, host, kind })
}

/// Is a (lower-cased) host loopback? Refuses hosts the browser would read another way.
fn host_is_loopback(host: &str) -> Result<bool, String> {
    if let Some(inside) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        let a: Ipv6Addr = inside.parse().map_err(|_| "bad IPv6 address")?;
        if a.is_unspecified() {
            return Err("use 127.0.0.1 or localhost, not [::]".into());
        }
        return Ok(a.is_loopback() || a.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()));
    }
    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return Err("bad host name".into());
    }
    if !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
        return Err("bad host name".into());
    }
    // The browser reads a host whose last label is a number (decimal, or hex with 0x) as an
    // IPv4 address, in forms like `2130706433` or `127.1`: only the plain four-number form
    // is taken, so this check and the browser see the same address.
    let last = host.rsplit('.').next().unwrap_or("");
    let numeric = last.bytes().all(|b| b.is_ascii_digit()) || last.strip_prefix("0x").is_some_and(|x| x.bytes().all(|b| b.is_ascii_hexdigit()));
    if numeric {
        let a: Ipv4Addr = host.parse().map_err(|_| "write the address as four numbers, like 192.168.1.20")?;
        if a.to_string() != host {
            return Err("write the address as four numbers, like 192.168.1.20".into());
        }
        if a.is_unspecified() {
            return Err("use 127.0.0.1 or localhost, not 0.0.0.0".into());
        }
        return Ok(a.is_loopback());
    }
    Ok(host == "localhost" || host.ends_with(".localhost"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 7420;
    const TOK: &str = "tok_abcdefghijklmnopqrstuvwxyz0123456789";

    fn kind(u: &str) -> Result<UrlKind, String> {
        check_url(u, PORT, TOK).map(|c| c.kind)
    }

    #[test]
    fn loopback_dev_servers_load_at_once() {
        for u in ["http://localhost:5173/", "http://127.0.0.1:3000", "http://127.0.0.2:8080/app?x=1#top", "http://[::1]:19006/", "https://LOCALHOST:8443/", "http://localhost/"] {
            assert_eq!(kind(u), Ok(UrlKind::Loopback), "{u}");
        }
        assert_eq!(check_url("http://LocalHost:5173/a", PORT, TOK).unwrap().url, "http://localhost:5173/a");
    }

    #[test]
    fn other_hosts_need_the_users_click() {
        assert_eq!(kind("https://example.com/app"), Ok(UrlKind::NeedsLoad { host: "example.com".into() }));
        assert_eq!(kind("http://192.168.1.20:8081/"), Ok(UrlKind::NeedsLoad { host: "192.168.1.20".into() }));
        assert_eq!(kind("http://[fe80::1]:80/"), Ok(UrlKind::NeedsLoad { host: "[fe80::1]".into() }));
    }

    /// The app's own origin is never framed, in any spelling of a loopback host.
    #[test]
    fn the_apps_own_origin_is_refused() {
        for u in [
            "http://127.0.0.1:7420/", "http://127.0.0.1:7420", "http://localhost:7420/static/app.js", "http://LOCALHOST:7420/",
            "http://127.9.9.9:7420/", "http://[::1]:7420/", "http://[0:0:0:0:0:0:0:1]:7420/", "http://[::ffff:127.0.0.1]:7420/",
            "https://127.0.0.1:7420/", "http://127.0.0.1:07420/",
        ] {
            assert!(kind(u).is_err(), "{u} must be refused");
        }
        // Another port on loopback is a dev server.
        assert_eq!(kind("http://127.0.0.1:7421/"), Ok(UrlKind::Loopback));
    }

    /// Hosts the browser would read differently from a plain parse are refused.
    #[test]
    fn ambiguous_hosts_are_refused() {
        for u in [
            "http://2130706433:7420/", "http://0x7f000001:7420/", "http://0x7f.1:7420/", "http://127.1:7420/", "http://0177.0.0.1:7420/",
            "http://127.000.000.001:7420/", "http://2130706433/", "http://localhost.:7420/", "http://evil.com@127.0.0.1:7420/",
            "http://127.0.0.1:7420@evil.com/", "http://127.0.0.1\\@evil.com/", "http://127.0.0.1:7420\\static", "http://%31%32%37.0.0.1:7420/",
            "http://127.0.0.1:7420.evil/", "http://127.0.0.1:99999/", "http://127.0.0.1:/", "http:///x", "http://exa mple.com/",
            "http://example.com/\u{0}", "http://ex\u{e4}mple.com/", "http://0.0.0.0:3000/", "http://[::]:3000/", "http://[::1/", "http://foo.1/",
        ] {
            assert!(kind(u).is_err(), "{u:?} must be refused");
        }
    }

    #[test]
    fn only_http_and_https() {
        for u in ["file:///C:/x.html", "javascript:alert(1)", "about:srcdoc", "data:text/html,hi", "ftp://localhost/", "//localhost:3000/", "localhost:3000", "", "ws://localhost:3000/"] {
            assert!(kind(u).is_err(), "{u:?} must be refused");
        }
    }

    #[test]
    fn the_token_never_goes_in_a_frame_url() {
        assert!(kind(&format!("http://localhost:3000/?t={TOK}")).is_err());
        assert!(kind(&format!("https://example.com/{TOK}")).is_err());
        assert!(kind(&format!("http://localhost:3000/{}", "a".repeat(URL_MAX))).is_err(), "too long");
    }
}
