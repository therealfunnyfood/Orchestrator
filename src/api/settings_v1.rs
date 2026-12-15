//! Settings, spend and budget from the phone (docs/api-design.md §8 "0.7.3: settings, spend
//! and budget from the phone"): the committed allowlist `SETTINGS_V1`, the classification of
//! every `settings_user` key, and the `fields_hash` encoding. Everything here is pure, so the
//! vectors, the reference phone and the routes build the same bytes.
//!
//! Anything not listed here is window only. A test fails the build when a window op or a
//! `settings_user` key is added without a classification.

use super::clients::lp;
use crate::phone::sha256_hex_bytes;
use serde_json::Value;

/// The intent kind an op is signed under (its label, §1.4) and the scope it needs (§1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Setting,
    Spend,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Setting => "setting",
            Kind::Spend => "spend",
        }
    }
}

/// App-wide ops are `PUT /settings/{op}` (scope on `"*"`, the app-wide switch); the rest are
/// `PUT /workspaces/{ws}/settings/{op}` (the workspace's switch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    App,
    Ws,
}

/// How a field is encoded inside `lp()` (§1.4 plus the 0.7.3 rules). An absent field is the
/// empty string, whatever its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    /// Raw UTF-8, nothing escaped or normalised (newlines and all).
    Text,
    /// `0` or `1`.
    Bool,
    /// A non-negative integer in decimal (minutes, epoch seconds, a mix 0–10).
    Int,
    /// Money as integer cents, decimal.
    Cents,
    /// A percentage as integer percent, decimal.
    Percent,
    /// `lp(count) ‖ lp(e1) ‖ … ‖ lp(en)`, the whole being one field.
    List,
}

#[derive(Debug)]
pub struct Op {
    /// The path segment: `PUT …/settings/{op}`.
    pub op: &'static str,
    pub kind: Kind,
    pub at: Where,
    /// What `target` is: None when the op takes no target (it must be empty).
    pub target: Option<&'static str>,
    /// The fixed, ordered field list.
    pub fields: &'static [(&'static str, Ty)],
}

const fn op(op: &'static str, kind: Kind, at: Where, target: Option<&'static str>, fields: &'static [(&'static str, Ty)]) -> Op {
    Op { op, kind, at, target, fields }
}

use Kind::*;
use Ty::*;
use Where::*;

/// Every op the API can change (the design's allowlist). `notes`, `lessons` and the never
/// list (permission, xws, workspace kind, the phone switches on, the vault, the API key, CLI
/// and backend paths, anything path- or command-valued) are absent on purpose.
pub const SETTINGS_V1: &[Op] = &[
    // Busy mode: `until` is epoch seconds (0 = until turned off), so a loaded view stays
    // current while time passes.
    op("busy", Setting, App, None, &[("on", Bool), ("until", Int)]),
    op("digests", Setting, Ws, None, &[("times", List)]),
    op("notify", Setting, Ws, None, &[("events", List), ("phone", Text)]),
    // target: the schedule id (empty to add one). Every field absent removes it. `thread`
    // empty is the workspace's orchestrator. Also needs `chat` in the workspace.
    op("schedule", Setting, Ws, Some("schedule id"), &[("time", Text), ("days", Text), ("message", Text), ("thread", Text), ("enabled", Bool)]),
    op("lesson_scope", Setting, Ws, None, &[("scope", Text)]),
    // target: a thread name, or "orchestrator".
    op("thread_model", Setting, Ws, Some("thread name"), &[("backend", Text), ("model", Text), ("effort", Text)]),
    // The phone-safe settings_user keys (SETTINGS_USER_KEYS), one op each.
    op("user.orch_effort", Setting, App, None, &[("value", Text)]),
    op("user.thread_effort", Setting, App, None, &[("value", Text)]),
    op("user.auto_handoff_at", Setting, App, None, &[("value", Int)]),
    op("user.check_updates", Setting, App, None, &[("value", Bool)]),
    op("user.theme", Setting, App, None, &[("value", Text)]),
    op("budget", Spend, Ws, None, &[("day", Cents), ("week", Cents)]),
    op("capacity", Spend, Ws, None, &[("five_hour", Percent), ("week", Percent), ("week_stop", Percent), ("share", Percent), ("fallback", Bool), ("cap", Cents)]),
    op("mix", Spend, Ws, None, &[("value", Int)]),
    // target: the line id (a new id adds the line). The playbook (a path) is never a field.
    op("line", Spend, Ws, Some("line id"), &[("name", Text), ("status", Text), ("weekly_budget", Cents), ("kill_criteria", Text), ("start", Text), ("end", Text)]),
];

pub fn find(name: &str) -> Option<&'static Op> {
    SETTINGS_V1.iter().find(|o| o.op == name)
}

/// Every key `App::update_settings` reads (what the `settings_user` window op can patch),
/// classified: true is phone-safe (it has a `user.<key>` op above), false window only. A key
/// missing here fails `every_settings_user_key_is_classified`.
pub const SETTINGS_USER_KEYS: &[(&str, bool)] = &[
    ("orch_effort", true),
    ("thread_effort", true),
    ("auto_handoff_at", true),
    ("check_updates", true),
    // Brain v2 D10: whether Claude Code keeps its own memory; the user's switch, window only.
    ("keep_claude_memory", false),
    // Whether sessions load the claude.ai account connectors (default off); window only.
    ("claude_ai_connectors", false),
    ("theme", true),
    // Free-form model ids go to the CLI's command line: window only for now.
    ("orch_model", false),
    ("thread_model", false),
    // Gates, secrets, spend defaults, paths and the local-model ladder: never.
    ("api_key", false),
    ("clear_api_key", false),
    ("api_workspace_id", false),
    ("orch_backend", false),
    ("thread_backend", false),
    ("api_mix", false),
    ("max_effort", false),
    ("permission_default", false),
    ("cli_path", false),
    ("setup_done", false),
    ("start_at_login", false),
    ("local_url", false),
    ("local_token", false),
    ("local_models", false),
    ("local_slots", false),
    ("local_enabled", false),
    ("local_model_mode", false),
    ("local_engine", false),
    ("local_model_path", false),
    ("local_levels", false),
    ("local_context", false),
    ("local_uncensored", false),
    ("local_uncensored_ok", false),
    ("local_bash_allow", false),
    // Image generation spends the user's ChatGPT or Google plan: window only.
    ("image_gen", false),
    ("image_gen_daily_cap", false),
    ("image_gen_any_provider", false),
];

/// The `user.<key>` op of a phone-safe settings_user key.
pub fn user_key(op: &Op) -> Option<&'static str> {
    op.op.strip_prefix("user.")
}

/// One field encoded (before its outer `lp`). `None` is an absent field: the empty string.
/// Errors name the field; values are checked for their type only (the window's own function
/// checks ranges when the change runs).
pub fn encode_field(name: &str, ty: Ty, v: Option<&Value>) -> Result<Vec<u8>, String> {
    let v = match v {
        None | Some(Value::Null) => return Ok(vec![]),
        Some(v) => v,
    };
    let bad = |want: &str| format!("field {name} must be {want}");
    Ok(match ty {
        Text => v.as_str().ok_or_else(|| bad("a string"))?.as_bytes().to_vec(),
        Bool => if v.as_bool().ok_or_else(|| bad("true or false"))? { b"1".to_vec() } else { b"0".to_vec() },
        Int | Cents | Percent => {
            let want = match ty {
                Cents => "a whole number of cents",
                Percent => "a whole percent",
                _ => "a whole number",
            };
            v.as_u64().ok_or_else(|| bad(want))?.to_string().into_bytes()
        }
        List => {
            let a = v.as_array().ok_or_else(|| bad("a list of strings"))?;
            let mut out = vec![];
            lp(&mut out, a.len().to_string().as_bytes());
            for e in a {
                lp(&mut out, e.as_str().ok_or_else(|| bad("a list of strings"))?.as_bytes());
            }
            out
        }
    })
}

/// `fields_hash = sha256hex(lp(f1) ‖ … ‖ lp(fn))` over the op's fields in its fixed order,
/// taken from the JSON object `fields` (absent or null is the empty string). A key that
/// isn't one of the op's fields is refused, so nothing unsigned rides along.
pub fn fields_hash(o: &Op, fields: &Value) -> Result<String, String> {
    encode(o, fields).map(|b| sha256_hex_bytes(&b))
}

/// The bytes `fields_hash` hashes: `lp(f1) ‖ … ‖ lp(fn)` (published in the vectors).
pub fn encode(o: &Op, fields: &Value) -> Result<Vec<u8>, String> {
    let empty = serde_json::Map::new();
    let obj = match fields {
        Value::Null => &empty,
        Value::Object(m) => m,
        _ => return Err("fields must be an object".into()),
    };
    if let Some(k) = obj.keys().find(|k| !o.fields.iter().any(|(n, _)| n == k)) {
        return Err(format!("{} has no field {k}", o.op));
    }
    let mut out = vec![];
    for (name, ty) in o.fields {
        lp(&mut out, &encode_field(name, *ty, obj.get(*name))?);
    }
    Ok(out)
}

/// Are all of `fields`' values absent (a schedule's removal)?
pub fn all_absent(fields: &Value) -> bool {
    fields.as_object().is_none_or(|m| m.values().all(Value::is_null))
}

/// The `setting` and `spend` intent fields after `ws` (`"*"` for an app-wide op).
pub fn change_parts(op: &str, target: &str, old_hash: &str, new_hash: &str) -> Vec<String> {
    vec![op.into(), target.into(), old_hash.into(), new_hash.into()]
}

/// The `setreq` intent fields after `ws` (always the route's workspace, the one the request
/// came from, also for an app-wide op).
pub fn setreq_parts(request_id: &str, op: &str, target: &str, old_hash: &str, new_hash: &str, decision: &str) -> Vec<String> {
    vec![request_id.into(), op.into(), target.into(), old_hash.into(), new_hash.into(), decision.into()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeSet;

    /// The keys `update_settings` reads: `get("k")` / `patch.get("k")`, and the
    /// `[("k", &mut s.k), …]` loops; and the keys `update_app_keys` takes out of the patch
    /// before it (`obj.remove("k")`).
    fn update_settings_keys() -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for (src, f) in [(include_str!("../app.rs"), "pub fn update_settings("), (include_str!("../app/app_keys.rs"), "pub fn update_app_keys(")] {
            let src = src.replace("\r\n", "\n");
            let start = src.find(f).unwrap_or_else(|| panic!("{f} not found"));
            let end = start + src[start..].find("\n    }\n").unwrap();
            let body = &src[start..end];
            for (i, _) in body.match_indices('"') {
                let rest = &body[i + 1..];
                let Some(close) = rest.find('"') else { continue };
                let lit = &rest[..close];
                let before = &body[..i];
                let after = &rest[close + 1..];
                let is_key = before.ends_with("get(") || before.ends_with("remove(") || (before.ends_with('(') && after.starts_with(", &mut"));
                if is_key && !lit.is_empty() && lit.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                    keys.insert(lit.to_string());
                }
            }
        }
        keys
    }

    /// An unclassified new settings_user key fails the build (design: the default for
    /// anything new is window only, but it must be decided).
    #[test]
    fn every_settings_user_key_is_classified() {
        let keys = update_settings_keys();
        assert!(keys.len() >= 25, "found only {} keys: the parser broke", keys.len());
        let listed: BTreeSet<String> = SETTINGS_USER_KEYS.iter().map(|(k, _)| k.to_string()).collect();
        assert_eq!(listed.len(), SETTINGS_USER_KEYS.len(), "a key is listed twice in SETTINGS_USER_KEYS");
        let missing: Vec<_> = keys.difference(&listed).collect();
        assert!(missing.is_empty(), "classify these settings_user keys in api::settings_v1::SETTINGS_USER_KEYS: {missing:?}");
        let stale: Vec<_> = listed.difference(&keys).collect();
        assert!(stale.is_empty(), "SETTINGS_USER_KEYS lists keys update_settings doesn't read: {stale:?}");
        for (k, safe) in SETTINGS_USER_KEYS {
            let has_op = find(&format!("user.{k}")).is_some();
            assert_eq!(*safe, has_op, "{k}: phone-safe keys have a user.<key> op, and only they");
            if *safe {
                assert!(!crate::app::USER_ONLY_SETTINGS.contains(k), "{k} is a window-only setting");
            }
        }
    }

    /// The window op (main.rs) that makes the same change as each SETTINGS_V1 op: the
    /// classification this test checks against IPC_COVERAGE (only tests read it, so it
    /// lives here rather than as a field of `Op`).
    fn ipc_of(op: &str) -> &'static str {
        if op.starts_with("user.") {
            return "settings_user";
        }
        match op {
            "busy" => "busy_set",
            "digests" => "set_digests",
            "notify" => "set_notify",
            "schedule" => "schedule",
            "lesson_scope" => "set_lesson_scope",
            "thread_model" => "configure",
            "budget" => "set_budget",
            "capacity" => "set_capacity",
            "mix" => "mix",
            "line" => "line",
            other => panic!("classify {other}: name its window op in settings_v1 tests' ipc_of"),
        }
    }

    /// Every op is classified as a v1 window op, unique, and no never-op is listed; the
    /// window-only ops stay out.
    #[test]
    fn settings_v1_is_well_formed() {
        let mut seen = BTreeSet::new();
        for o in SETTINGS_V1 {
            assert!(seen.insert(o.op), "{} listed twice", o.op);
            let ipc = ipc_of(o.op);
            let cov = super::super::routes::IPC_COVERAGE.iter().find(|(n, _)| *n == ipc).unwrap_or_else(|| panic!("{}: unknown window op {ipc}", o.op)).1;
            assert!(matches!(cov, super::super::routes::Coverage::V1(_)), "{}: IPC_COVERAGE must list {ipc} as v1", o.op);
            assert!(!o.fields.is_empty());
            let names: BTreeSet<_> = o.fields.iter().map(|(n, _)| n).collect();
            assert_eq!(names.len(), o.fields.len(), "{}: a field listed twice", o.op);
            if user_key(o).is_some() {
                assert_eq!((o.at, ipc), (App, "settings_user"));
            }
        }
        for never in ["permission", "xws", "set_workspace_kind", "notes", "lessons", "brief_note_user", "lessons_user", "api_key", "vault", "cli_path", "phone", "settings_user"] {
            assert!(find(never).is_none() && !SETTINGS_V1.iter().any(|o| ipc_of(o.op) == never && never != "settings_user"), "{never} must not be in SETTINGS_V1");
        }
        for ipc in ["permission", "xws", "set_workspace_kind", "brief_note_user", "lessons_user", "vault_set", "vault_remove"] {
            assert!(!SETTINGS_V1.iter().any(|o| ipc_of(o.op) == ipc), "{ipc} is never over the API");
        }
    }

    #[test]
    fn the_encoding_is_length_prefixed_and_typed() {
        let o = find("schedule").unwrap();
        // Absent fields are the empty string; text is raw, newlines and all.
        let h = fields_hash(o, &json!({"time": "09:00", "message": "a\nb"})).unwrap();
        let mut want = vec![];
        for f in ["09:00", "", "a\nb", "", ""] {
            lp(&mut want, f.as_bytes());
        }
        assert_eq!(h, sha256_hex_bytes(&want));
        // Null is absent too; an unknown key is refused.
        assert_eq!(h, fields_hash(o, &json!({"time": "09:00", "message": "a\nb", "days": null})).unwrap());
        assert!(fields_hash(o, &json!({"time": "09:00", "extra": 1})).is_err());
        // A list: lp(count) then each element, all inside the field's lp.
        let d = find("digests").unwrap();
        let mut inner = vec![];
        lp(&mut inner, b"2");
        lp(&mut inner, b"09:00");
        lp(&mut inner, b"17:30");
        let mut want = vec![];
        lp(&mut want, &inner);
        assert_eq!(fields_hash(d, &json!({"times": ["09:00", "17:30"]})).unwrap(), sha256_hex_bytes(&want));
        // An element holding the separator can't shift into the next one.
        assert_ne!(fields_hash(d, &json!({"times": ["a", "b"]})).unwrap(), fields_hash(d, &json!({"times": ["a\0\0\0\u{1}b"]})).unwrap());
        // The empty list differs from an absent list.
        assert_ne!(fields_hash(d, &json!({"times": []})).unwrap(), fields_hash(d, &json!({})).unwrap());
        // Money is whole cents, booleans 0/1; a float or a string is refused.
        let b = find("budget").unwrap();
        assert!(fields_hash(b, &json!({"day": 12.5})).is_err());
        assert!(fields_hash(b, &json!({"day": "1250"})).is_err());
        let mut want = vec![];
        lp(&mut want, b"1250");
        lp(&mut want, b"");
        assert_eq!(fields_hash(b, &json!({"day": 1250})).unwrap(), sha256_hex_bytes(&want));
        assert_eq!(encode_field("x", Bool, Some(&json!(true))).unwrap(), b"1");
        assert!(all_absent(&json!({"time": null})) && all_absent(&Value::Null) && !all_absent(&json!({"time": ""})));
    }
}
