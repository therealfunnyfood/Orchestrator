//! The Guest profile's vectors, ported from 0.9.0's egress tests (bc6417a), on `Secrets`.

use super::*;
use serde_json::json;

/// Fake keys, built from parts so no key-shaped literal sits in the source.
fn samples() -> Vec<String> {
    let body = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    vec![
        ["sk-", "ant-", "api03-", body].concat(),
        ["gh", "p_", body].concat(),
        ["github", "_pat_", "11ABCDEFG0123456789_", body].concat(),
        ["AK", "IA", "IOSFODNN7EXAMPLE"].concat(),
        ["xo", "xb-", "123456789012-abcdefghijklmnop"].concat(),
        ["np", "m_", body].concat(),
        ["ey", "JhbGciOiJIUzI1NiJ9.", "eyJzdWIiOiIxMjM0NTY3ODkwIn0.", "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"].concat(),
        ["-----BEGIN RSA ", "PRIVATE KEY-----\n", body, "\n-----END RSA ", "PRIVATE KEY-----"].concat(),
        ["AI", "za", "SyA-", body].concat(),
    ]
}

fn sec() -> Secrets {
    Secrets::fixed(&[("VAULT_KEY", "vault-value-31415926")], Some("api-token-0123456789abcdef"))
}

fn guest(s: &str) -> String {
    sec().text(Profile::Guest, s)
}

/// Every ported pattern, one by one (I7; mutation: drop any one pattern and its case fails).
/// The prefixes are listed here, not read from `PREFIXES`, so a dropped entry is missed.
#[test]
fn guest_profile_patterns() {
    let prefixes: &[(&str, usize)] = &[
        (concat!("sk-", "ant-"), 20), ("sk-proj-", 20), ("sk-", 32), ("ghp_", 30), ("gho_", 30), ("ghu_", 30), ("ghs_", 30),
        ("ghr_", 30), ("github_pat_", 30), ("glpat-", 20), ("xoxb-", 20), ("xoxp-", 20), ("xoxa-", 20), ("xoxr-", 20),
        ("xoxs-", 20), ("xapp-", 20), ("AKIA", 16), ("ASIA", 16), ("AIza", 30), ("npm_", 30), ("pypi-", 30),
        ("sk_live_", 20), ("rk_live_", 20), ("sk_test_", 20), ("hf_", 30), ("dckr_pat_", 20), ("glsa_", 20),
    ];
    for (p, min) in prefixes {
        let key = format!("{p}{}", "Q7".repeat(*min).chars().take(*min).collect::<String>());
        assert_eq!(guest(&format!("before {key} after")), format!("before {REDACTED} after"), "{p}");
        // One character short of the minimum is not a key (the minimum is part of the pattern).
        let short = &key[..key.len() - 1];
        assert_eq!(guest(&format!("x {short} y")), format!("x {short} y"), "{p} short");
    }
    for t in samples() {
        assert_eq!(guest(&format!("before {t} after")), format!("before {REDACTED} after"), "{t}");
    }
    for k in ["token", "secret", "password", "passwd", "api_key", "apikey"] {
        assert_eq!(guest(&format!("{k}=abcdefgh123")), format!("{k}={REDACTED}"), "{k}");
        assert_eq!(guest(&format!("MY_{} : 'abcdefgh123'", k.to_uppercase())), format!("MY_{} : '{REDACTED}'", k.to_uppercase()), "{k}");
    }
    for (input, want) in [
        ("password=hunter22hunter", "password=[redacted]"),
        ("DB_PASSWORD: 'abc12345678'", "DB_PASSWORD: '[redacted]'"),
        ("\"api_key\": \"0123456789abcdef\"", "\"api_key\": \"[redacted]\""),
        ("GITHUB_TOKEN = longtokenvalue1", "GITHUB_TOKEN = [redacted]"),
        ("my secret=12345678", "my secret=[redacted]"),
    ] {
        assert_eq!(guest(input), want, "{input}");
    }
    // Ordinary text stays.
    for keep in ["the token is short: abc", "password reset email", concat!("ta", "sk-", "ant-runner is fine"), "sk-learn", "[secret:VAULT_KEY] ok", "eyJ alone", "see https://example.com/a/b and a/b/c and 1/2"] {
        assert_eq!(guest(keep), keep);
    }
    // An unclosed PEM block is redacted to the end.
    assert_eq!(guest(&["x -----BEGIN PRIVATE", " KEY-----\nMIIabc"].concat()), format!("x {REDACTED}"));
    // Paths, every form.
    for p in [r"C:\Users\someone\proj\a.rs", "C:/Users/someone/proj", r"\\host\share\x", "//host/share/x", "/c/Users/someone", "/mnt/c/Users/someone", "file:///C:/Users/someone/a"] {
        assert_eq!(guest(&format!("see {p} now")), "see [path] now", "{p}");
    }
    // The Local profile's layer comes first and stays: vault values and the API token.
    assert_eq!(guest("v vault-value-31415926 t api-token-0123456789abcdef"), "v [secret:VAULT_KEY] t [redacted]");
    // The Local profile is the secret values only.
    let k = samples().remove(1);
    assert_eq!(sec().text(Profile::Local, &format!("{k} C:\\x vault-value-31415926")), format!("{k} C:\\x [secret:VAULT_KEY]"));
}

#[test]
fn a_secret_split_across_deltas_is_held_until_it_can_be_redacted() {
    let s = sec();
    for t in samples().iter().map(String::as_str).chain(["password=hunter22hunter", "vault-value-31415926", "api-token-0123456789abcdef"]) {
        let text = format!("Here it is: {t} and more text after it, long enough to flush the hold-back window entirely........................................");
        for step in [1, 3, 7, 16] {
            let mut h = GuestHold::default();
            let mut out = String::new();
            let chars: Vec<char> = text.chars().collect();
            for c in chars.chunks(step) {
                out.push_str(&h.push(&s, &c.iter().collect::<String>()));
            }
            out.push_str(&h.finish(&s));
            let core = t.rsplit(['=', '\n']).next().unwrap();
            assert!(!out.contains(&core[..12.min(core.len())]), "step {step}: {t} leaked: {out}");
            assert!((out.contains(REDACTED) || out.contains("[secret:")) && out.ends_with("........"), "step {step}: {out}");
        }
    }
}

/// An absolute path split across deltas is held whole.
#[test]
fn a_path_split_across_deltas_is_scrubbed() {
    let s = sec();
    let pad = ".".repeat(200);
    for p in ["C:/Users/someone/private-proj/notes.txt", r"C:\Users\someone\private-proj\n.txt", "/c/Users/someone/private-proj",
        "/mnt/c/Users/someone/private-proj", "//host/share/private-proj", "file://server/someone/private-proj", r"\\host\share\private-proj"] {
        let text = format!("look at {p} now {pad}");
        for step in [1, 4, 9, 50] {
            let mut h = GuestHold::default();
            let mut out = String::new();
            let chars: Vec<char> = text.chars().collect();
            for c in chars.chunks(step) {
                out.push_str(&h.push(&s, &c.iter().collect::<String>()));
            }
            out.push_str(&h.finish(&s));
            assert!(!out.contains("private-proj") && !out.contains("someone"), "step {step}: {p} leaked: {out}");
            assert!(out.contains("[path]"), "step {step}: {out}");
        }
    }
}

#[test]
fn the_field_strip_and_path_and_workspace_scrub() {
    let others = vec!["w_other1".to_string()];
    let mut v = json!({
        "id": "t1", "kind": "thread", "text": "see C:\\Users\\someone\\proj\\a.rs and \\\\host\\share\\x, key ".to_string() + &["gh", "p_", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"].concat(),
        "email": "a@b.c", "user_email": "x", "subscription": "max", "plan_name": "Max", "cost_usd": 1.2, "total_cost": 3, "money": 1,
        "spend_today": 2, "budget_left": 4, "cwd": "C:\\x", "path": "C:\\x", "file_path": "C:\\x", "attachments": ["a.png"],
        "w_other1": {"x": 1}, "ws": "w_other1", "nested": [{"workspace": "w_other1", "summary": "fine"}],
    });
    sec().guest_value(&mut v, &others);
    let s = v.to_string();
    for gone in ["email", "subscription", "plan_name", "cost", "money", "spend", "budget", "cwd", "\"path\"", "file_path", "attachments", "w_other1", "someone", "host\\\\share", "ghp_"] {
        assert!(!s.contains(gone), "{gone} in {s}");
    }
    assert_eq!(v["text"], format!("see [path] and [path] key {REDACTED}"));
    assert_eq!(v["ws"], "[workspace]");
    assert_eq!(v["nested"][0]["summary"], "fine");
}

/// Object keys are scrubbed like values (a map keyed by a path or a secret).
#[test]
fn object_keys_are_scrubbed() {
    let key = ["gh", "p_", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"].concat();
    let mut v = json!({"files": 1, "by_name": {r"C:\Users\someone\a.rs": 1, "vault-value-31415926": 2}, "tokens": {key.clone(): true}});
    sec().guest_value(&mut v, &[]);
    let s = v.to_string();
    assert!(!s.contains("someone") && !s.contains(&key) && !s.contains("31415926"), "{s}");
}
