//! Agents ask to change an app setting (request_setting_change); the user approves each one.
//!
//! There is no standing rule and no "always allow": every change is its own Needs you entry
//! (kind "setting", plus a card in the chat) and waits for the user's Approve or Deny, which
//! come only from the window (IPC op "setting_req"), never over HTTP and never from an agent.
//! On Approve the change goes through the same setter the Settings UI uses. A timeout, a
//! stopped turn or a restart changes nothing. An optional revert timer puts the old value
//! back later ("temporarily").

use super::{folder_name, orch_key, App, ORCHESTRATOR};
use crate::config::{check_cloud_backend, check_effort, check_permission, effort_rank, PERMISSIONS};
use crate::needs::Need;
use crate::store::{now, SettingRevert};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

/// How long a request waits for the user before it fails closed (under the 1 h tool timeout).
pub const SET_WAIT: Duration = Duration::from_secs(30 * 60);
/// The longest revert timer: a week.
pub const MAX_REVERT_MIN: f64 = 7.0 * 24.0 * 60.0;

pub enum SetDecision {
    Approve,
    Deny { note: String },
}

pub struct SetPending {
    /// The asking session's key (its turn stopping cancels the request).
    pub key: String,
    pub need_id: String,
    tx: oneshot::Sender<SetDecision>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scope {
    App,
    Ws,
}

struct Spec {
    key: &'static str,
    /// The setting's name in plain words.
    name: &'static str,
    scope: Scope,
    /// Exists only in business workspaces.
    business: bool,
    /// What `value` may be.
    help: &'static str,
}

const fn sp(key: &'static str, name: &'static str, scope: Scope, business: bool, help: &'static str) -> Spec {
    Spec { key, name, scope, business, help }
}

/// Every setting an agent may ask for.
const SPECS: &[Spec] = &[
    sp("orch_backend", "Orchestrator: plan or paid API", Scope::App, false, "plan | api | auto"),
    sp("thread_backend", "Threads: plan or paid API", Scope::App, false, "plan | api | auto"),
    sp("api_mix", "Default plan/API mix for new projects", Scope::App, false, "0 (all plan) to 10 (all API)"),
    sp("plan_api_mix", "This workspace's plan/API mix", Scope::Ws, false, "0 (all plan) to 10 (all API)"),
    sp("max_effort", "Effort cap for threads", Scope::App, false, "low | medium | high | xhigh | max"),
    sp("orch_effort", "Orchestrator's default effort", Scope::App, false, "default | low | medium | high | xhigh | max"),
    sp("thread_effort", "Threads' default effort", Scope::App, false, "default | low | medium | high | xhigh | max"),
    sp("orch_model", "Orchestrator's default model", Scope::App, false, "a model id, or default"),
    sp("thread_model", "Threads' default model", Scope::App, false, "a model id, or default"),
    sp("permission_default", "Default permission level for new projects", Scope::App, false, "bypassPermissions | auto | acceptEdits | manual | plan"),
    sp("permission", "This workspace's permission level", Scope::Ws, false, "bypassPermissions | auto | acceptEdits | manual | plan"),
    sp("auto_handoff_at", "Orchestrator: hand off to a fresh session above this context size", Scope::App, false, "tokens, 0 = off, else 20000 to 10000000 (default 150000)"),
    sp("check_updates", "Check for updates", Scope::App, false, "on | off"),
    sp("theme", "Theme", Scope::App, false, "dark | light | system"),
    sp("busy_mode", "Busy mode (hold notifications)", Scope::App, false, "on | off | a number of minutes"),
    sp("lesson_scope", "Shared lessons for this workspace", Scope::Ws, false, "type | about_me | none"),
    sp("budget_day", "Daily budget cap", Scope::Ws, true, "dollars, 0 = no cap"),
    sp("budget_week", "Weekly budget cap", Scope::Ws, true, "dollars, 0 = no cap"),
    sp("usage_gates", "Usage gates", Scope::Ws, true, "off | default | {five_hour, week, week_stop, share} in percent"),
    sp("gate_five_hour", "Usage gate: 5-hour window", Scope::Ws, true, "percent, 1 to 100"),
    sp("gate_week", "Usage gate: weekly usage", Scope::Ws, true, "percent, 1 to 100"),
    sp("gate_week_stop", "Usage gate: weekly stop point", Scope::Ws, true, "percent, 1 to 100"),
    sp("gate_share", "Usage gate: share of usage committed work may take", Scope::Ws, true, "percent, 1 to 100"),
    sp("paid_api_fallback", "Paid orders may fall back to the paid API", Scope::Ws, true, "on | off"),
    sp("paid_api_cap", "Paid API fallback cap per order", Scope::Ws, true, "dollars, 0 = no cap"),
    sp("notify_events", "Notification events", Scope::Ws, true, "a list of: urgent, schedule, budget, deadline, usage, pipeline_review"),
    sp("notify_phone", "Phone notifications", Scope::Ws, true, "none | ntfy | telegram"),
    sp("digest_times", "Digest times", Scope::Ws, true, "a list of times like 09:00, or off"),
];

/// Settings an agent may never ask for, with the reason it's told.
fn forbidden(k: &str) -> Option<&'static str> {
    let has = |w: &str| k.contains(w);
    if has("api_key") || has("secret") || has("vault") || has("token") || k == "api_workspace_id" {
        Some("secrets and the API key are set only by the user, in Settings")
    } else if has("phone_feed") || has("phone_decide") || has("enrol") || has("device") || k == "phone" {
        Some("phone enrolment and phone access are set only by the user, in Settings")
    } else if has("xws") || has("rule") || k == "message_session" {
        Some("message rules between workspaces are set only by the user, in Settings")
    } else if k == "cli_path" {
        Some("the Claude Code path runs a program, so only the user sets it, in Settings")
    } else if has("image_gen") {
        Some("image generation spends the user's ChatGPT or Google plan, so only the user turns it on, in Settings")
    } else if has("pause") || has("kill") {
        Some("the kill switch and pausing are the user's: ask them (ask_user) instead")
    } else {
        None
    }
}

fn spec_of(k: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.key == k)
}

/// The supported settings, for errors and the tool description.
pub fn supported_list() -> String {
    SPECS.iter().map(|s| format!("{} ({})", s.key, s.help)).collect::<Vec<_>>().join("; ")
}

/// Pick the spec from the setting name and the optional scope.
fn resolve(setting: &str, scope: &str) -> Result<&'static Spec, String> {
    let k = setting.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    if let Some(why) = forbidden(&k) {
        return Err(format!("{setting} can't be changed by request: {why}"));
    }
    let scope = match scope.trim().to_ascii_lowercase().as_str() {
        "" => None,
        "app" | "global" => Some(Scope::App),
        "workspace" | "this workspace" | "ws" | "project" => Some(Scope::Ws),
        other => return Err(format!("scope must be \"app\" or \"workspace\", not \"{other}\"")),
    };
    // Settings that exist both app-wide (the default for new projects) and per workspace.
    let k = match (k.as_str(), scope) {
        ("permission" | "permission_default", Some(Scope::App)) => "permission_default".to_string(),
        ("permission_default", Some(Scope::Ws)) => "permission".to_string(),
        ("mix" | "api_mix" | "plan_api_mix", Some(Scope::App)) => "api_mix".to_string(),
        ("mix" | "plan_api_mix", _) | ("api_mix", Some(Scope::Ws)) => "plan_api_mix".to_string(),
        ("busy" | "busy_mode", _) => "busy_mode".to_string(),
        ("gates", _) => "usage_gates".to_string(),
        ("effort_cap", _) => "max_effort".to_string(),
        _ => k,
    };
    let sp = spec_of(&k).ok_or_else(|| format!("unknown setting '{setting}'. Supported: {}", supported_list()))?;
    if let Some(s) = scope {
        if s != sp.scope {
            return Err(format!("{} is {}: scope must be \"{}\"", sp.key,
                if sp.scope == Scope::App { "app-wide" } else { "per workspace" },
                if sp.scope == Scope::App { "app" } else { "workspace" }));
        }
    }
    Ok(sp)
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "on" } else { "off" }.into()),
        _ => None,
    }
}

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_start_matches('$').trim_end_matches('%').trim().parse().ok(),
        _ => None,
    }.filter(|x: &f64| x.is_finite())
}

fn as_bool(v: &Value) -> Result<bool, String> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => match as_text(v).unwrap_or_default().to_ascii_lowercase().as_str() {
            "on" | "true" | "yes" | "1" => Ok(true),
            "off" | "false" | "no" | "0" => Ok(false),
            _ => Err("value must be on or off".into()),
        },
    }
}

fn as_list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(as_text).filter(|s| !s.is_empty()).collect(),
        _ => as_text(v).unwrap_or_default().split([',', ' ']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
    }
}

fn percent(v: &Value) -> Result<f64, String> {
    let p = as_num(v).ok_or("a gate is a percentage between 1 and 100")?;
    if !(p >= 1.0 && p <= 100.0) {
        return Err("a gate is a percentage between 1 and 100".into());
    }
    Ok(p / 100.0)
}

fn dollars(v: &Value) -> Result<f64, String> {
    let d = as_num(v).ok_or("value must be an amount in dollars (0 = no cap)")?;
    if d < 0.0 {
        return Err("caps must be 0 or more".into());
    }
    Ok((d * 100.0).round() / 100.0)
}

fn effort_or_default(v: &Value) -> Result<String, String> {
    let e = as_text(v).unwrap_or_default().to_ascii_lowercase();
    let e = if e == "default" { String::new() } else { e };
    check_effort(&e)?;
    Ok(e)
}

/// Check and normalise a requested value, the way the Settings UI would.
fn parse(sp: &Spec, v: &Value) -> Result<Value, String> {
    let text = || as_text(v).unwrap_or_default();
    Ok(match sp.key {
        "orch_backend" | "thread_backend" => {
            let b = text().to_ascii_lowercase();
            check_cloud_backend(&b)?;
            json!(b)
        }
        "api_mix" | "plan_api_mix" => {
            let m = as_num(v).filter(|m| m.fract() == 0.0 && (0.0..=10.0).contains(m)).ok_or("the mix is a whole number from 0 (all plan) to 10 (all API)")?;
            json!(m as u64)
        }
        "max_effort" => {
            let e = text().to_ascii_lowercase();
            if e.is_empty() || e == "default" {
                return Err("the effort cap needs a level: low, medium, high, xhigh or max".into());
            }
            check_effort(&e)?;
            json!(e)
        }
        "orch_effort" | "thread_effort" => json!(effort_or_default(v)?),
        "orch_model" | "thread_model" => {
            let m = text();
            let m = if m.eq_ignore_ascii_case("default") { String::new() } else { m };
            check_model_id(&m)?;
            json!(m)
        }
        "permission_default" | "permission" => {
            let p = text();
            let p = PERMISSIONS.iter().find(|x| x.eq_ignore_ascii_case(&p)).map(|x| x.to_string()).unwrap_or(p);
            check_permission(&p)?;
            if p == "bypassPermissions" {
                return Err("full access is set only by you, in Settings".into());
            }
            json!(p)
        }
        "check_updates" | "paid_api_fallback" => json!(as_bool(v)?),
        "auto_handoff_at" => json!(crate::config::auto_handoff_at(as_num(v).unwrap_or(-1.0))?),
        "theme" => {
            let t = text().to_ascii_lowercase();
            if !["dark", "light", "system"].contains(&t.as_str()) {
                return Err("theme must be dark, light or system".into());
            }
            json!(t)
        }
        "busy_mode" => {
            let t = text().to_ascii_lowercase();
            match t.as_str() {
                "on" | "true" => json!("on"),
                "off" | "false" => json!("off"),
                _ => {
                    let m = as_num(v).filter(|m| *m >= 1.0 && *m <= 24.0 * 60.0).ok_or("busy mode is on, off, or a number of minutes (1 to 1440)")?;
                    json!(format!("on:{}", m.round() as u64))
                }
            }
        }
        "lesson_scope" => {
            let s = text().to_ascii_lowercase();
            let s = if s.is_empty() || s == "by type" { "type".to_string() } else { s };
            if !["type", "about_me", "none"].contains(&s.as_str()) {
                return Err("shared lessons: type, about_me or none".into());
            }
            json!(s)
        }
        "budget_day" | "budget_week" | "paid_api_cap" => json!(dollars(v)?),
        "usage_gates" => {
            let g = match v {
                Value::Object(o) => {
                    let f = |k: &str| o.get(k).ok_or(format!("usage_gates needs five_hour, week, week_stop and share (percent); {k} is missing")).and_then(percent);
                    crate::capacity::Gates { five_hour: f("five_hour")?, week: f("week")?, week_stop: f("week_stop")?, share: f("share")? }
                }
                _ => match text().to_ascii_lowercase().as_str() {
                    "off" => crate::capacity::Gates { five_hour: 1.0, week: 1.0, week_stop: 1.0, share: 1.0 },
                    "default" | "on" => crate::capacity::Gates::default(),
                    _ => return Err("usage_gates is off, default, or {five_hour, week, week_stop, share} in percent".into()),
                },
            };
            gates_json(&g)
        }
        "gate_five_hour" | "gate_week" | "gate_week_stop" | "gate_share" => json!(percent(v)?),
        "notify_events" => {
            let mut want = as_list(v);
            if want.len() == 1 && ["none", "off"].contains(&want[0].to_ascii_lowercase().as_str()) {
                want.clear();
            }
            for e in &want {
                if !crate::notify::EVENTS.iter().any(|(k, _)| k == e) {
                    return Err(format!("unknown notification event '{e}': use urgent, schedule, budget, deadline, usage"));
                }
            }
            json!(crate::notify::EVENTS.iter().map(|(k, _)| *k).filter(|k| want.iter().any(|w| w == k)).collect::<Vec<_>>())
        }
        "notify_phone" => {
            let p = text().to_ascii_lowercase();
            let p = if p.is_empty() || p == "off" { "none".to_string() } else { p };
            if !["none", "ntfy", "telegram"].contains(&p.as_str()) {
                return Err("phone must be none, ntfy or telegram".into());
            }
            json!(p)
        }
        "digest_times" => {
            let mut t = as_list(v);
            if t.len() == 1 && ["off", "none"].contains(&t[0].to_ascii_lowercase().as_str()) {
                t.clear();
            }
            json!(crate::digest::parse_times(&t)?)
        }
        _ => return Err(format!("{} isn't supported", sp.key)),
    })
}

/// A model id that may reach the CLI's command line ("" is the default): also the 0.7.3
/// `thread_model` op's rule.
pub(super) fn check_model_id(m: &str) -> Result<(), String> {
    if m.starts_with('-') {
        return Err("a model id can't start with -".into());
    }
    if m.chars().count() > 80 || !m.chars().all(|c| c.is_ascii_alphanumeric() || "-._:[]/".contains(c)) {
        return Err("a model is an id like claude-sonnet-5-5 (letters, digits and -._:[]/), or default".into());
    }
    Ok(())
}

fn gates_json(g: &crate::capacity::Gates) -> Value {
    json!({"five_hour": g.five_hour, "week": g.week, "week_stop": g.week_stop, "share": g.share})
}

fn gates_of(v: &Value) -> crate::capacity::Gates {
    let f = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(1.0);
    crate::capacity::Gates { five_hour: f("five_hour"), week: f("week"), week_stop: f("week_stop"), share: f("share") }
}

fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

fn money(x: f64) -> String {
    if x <= 0.0 { "no cap".into() } else { format!("${x:.2}") }
}

/// A value in plain words.
fn display(sp: &Spec, v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    match sp.key {
        "orch_backend" | "thread_backend" => match s {
            "plan" => "plan (your subscription)".into(),
            "api" => "paid API (pay per use)".into(),
            "auto" => "auto (plan first, then paid API)".into(),
            _ => s.into(),
        },
        "api_mix" | "plan_api_mix" => match v.as_u64().unwrap_or(0) {
            0 => "all plan (0 of 10 to the API)".into(),
            10 => "all paid API (10 of 10)".into(),
            n => format!("{n} of 10 to the paid API"),
        },
        "orch_effort" | "thread_effort" | "orch_model" | "thread_model" => if s.is_empty() { "default".into() } else { s.into() },
        "permission_default" | "permission" => match s {
            "bypassPermissions" => "full access (no approvals)".into(),
            "auto" => "auto (risky actions ask)".into(),
            "acceptEdits" => "accept edits (commands ask)".into(),
            "manual" => "ask for everything".into(),
            "plan" => "plan only (read-only)".into(),
            _ => s.into(),
        },
        "check_updates" | "paid_api_fallback" => if v.as_bool() == Some(true) { "on".into() } else { "off".into() },
        "auto_handoff_at" => match v.as_u64().unwrap_or(0) {
            0 => "off".into(),
            n => format!("{n} tokens"),
        },
        "busy_mode" => match s.strip_prefix("on:") {
            Some(m) => format!("on for {m} min"),
            None => s.into(),
        },
        "lesson_scope" => match s {
            "type" => "shared by workspace type".into(),
            "about_me" => "only lessons about the user".into(),
            "none" => "none".into(),
            _ => s.into(),
        },
        "budget_day" => format!("{} a day", money(v.as_f64().unwrap_or(0.0))).replace("no cap a day", "no cap"),
        "budget_week" => format!("{} a week", money(v.as_f64().unwrap_or(0.0))).replace("no cap a week", "no cap"),
        "paid_api_cap" => money(v.as_f64().unwrap_or(0.0)),
        "usage_gates" => {
            let g = gates_of(v);
            if g.five_hour >= 1.0 && g.week >= 1.0 && g.week_stop >= 1.0 && g.share >= 1.0 {
                "off (all at 100%)".into()
            } else {
                format!("5-hour {}, week {}, stop at {}, share {}", pct(g.five_hour), pct(g.week), pct(g.week_stop), pct(g.share))
            }
        }
        "gate_five_hour" | "gate_week" | "gate_week_stop" | "gate_share" => pct(v.as_f64().unwrap_or(0.0)),
        "notify_events" | "digest_times" => {
            let l: Vec<&str> = v.as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            if l.is_empty() { if sp.key == "digest_times" { "off".into() } else { "none".into() } } else { l.join(", ") }
        }
        _ => if s.is_empty() { v.to_string() } else { s.into() },
    }
}

const QUIET: &str = "You'll hear less from the app.";

/// Can this change spend money or cut safety? Returns the warning line the user sees.
fn careful(sp: &Spec, old: &Value, new: &Value) -> Option<&'static str> {
    let f = |v: &Value| v.as_f64().unwrap_or(0.0);
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let raised_cap = |o: f64, n: f64| o > 0.0 && (n <= 0.0 || n > o);
    match sp.key {
        "orch_backend" | "thread_backend" => {
            let rank = |b: &str| ["plan", "auto", "api"].iter().position(|x| *x == b).unwrap_or(0);
            (rank(&s(new)) > rank(&s(old))).then_some("This can spend money on the paid API.")
        }
        "api_mix" | "plan_api_mix" => (f(new) > f(old)).then_some("More work goes to the paid API: this spends money."),
        "max_effort" => (effort_rank(&s(new)) > effort_rank(&s(old))).then_some("Raises the effort cap: threads can use more of your plan."),
        "orch_effort" | "thread_effort" => {
            let r = |v: &Value| if s(v).is_empty() { effort_rank("medium") } else { effort_rank(&s(v)) };
            (r(new) > r(old)).then_some("Higher effort uses more of your plan.")
        }
        "permission_default" | "permission" => {
            let i = |v: &Value| PERMISSIONS.iter().position(|x| *x == s(v)).unwrap_or(PERMISSIONS.len());
            (i(new) < i(old)).then_some("Gives agents more access, with fewer approvals.")
        }
        "budget_day" | "budget_week" | "paid_api_cap" => raised_cap(f(old), f(new)).then_some("Raises or removes a spending cap."),
        "usage_gates" => {
            let (o, n) = (gates_of(old), gates_of(new));
            (n.five_hour > o.five_hour || n.week > o.week || n.week_stop > o.week_stop || n.share > o.share)
                .then_some("Loosens the usage gates: agents can use more of your plan before they stop.")
        }
        "gate_five_hour" | "gate_week" | "gate_week_stop" | "gate_share" => (f(new) > f(old)).then_some("Loosens a usage gate: agents can use more of your plan."),
        "paid_api_fallback" => (new.as_bool() == Some(true) && old.as_bool() != Some(true)).then_some("Paid orders may spend money on the paid API."),
        "orch_model" | "thread_model" => Some("A different model changes the cost and the quality of the work."),
        "busy_mode" => (s(new) != "off" && s(old) == "off").then_some(QUIET),
        "check_updates" => (new.as_bool() != Some(true) && old.as_bool() == Some(true)).then_some(QUIET),
        "notify_phone" => (s(new) == "none" && s(old) != "none").then_some(QUIET),
        "notify_events" | "digest_times" => {
            let l = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default() };
            let (o, n) = (l(old), l(new));
            let lost = if sp.key == "digest_times" { n.is_empty() && !o.is_empty() } else { o.iter().any(|e| !n.contains(e)) };
            lost.then_some(QUIET)
        }
        _ => None,
    }
}

impl App {
    /// The setting's value now, in the form `parse` returns.
    fn setting_now(&self, sp: &Spec, ws: &str) -> Value {
        let s = self.settings();
        let notes = self.store.lock().unwrap().notes(ws).cloned().unwrap_or_default();
        match sp.key {
            "orch_backend" => json!(s.orch_backend),
            "thread_backend" => json!(s.thread_backend),
            "api_mix" => json!(s.api_mix as u64),
            "plan_api_mix" => json!(self.mix_in(ws) as u64),
            "max_effort" => json!(s.max_effort),
            "orch_effort" => json!(s.orch_effort),
            "thread_effort" => json!(s.thread_effort),
            "orch_model" => json!(s.orch_model),
            "thread_model" => json!(s.thread_model),
            "permission_default" => json!(s.permission_default),
            "permission" => json!(self.permission_in(ws)),
            "check_updates" => json!(s.check_updates),
            "auto_handoff_at" => json!(s.auto_handoff_at),
            "theme" => json!(s.theme),
            "busy_mode" => json!(if self.store.lock().unwrap().busy_on { "on" } else { "off" }),
            "lesson_scope" => json!(if notes.lesson_scope.is_empty() { "type" } else { notes.lesson_scope.as_str() }),
            "budget_day" => json!(notes.budget_day),
            "budget_week" => json!(notes.budget_week),
            "usage_gates" => gates_json(&notes.gates),
            "gate_five_hour" => json!(notes.gates.five_hour),
            "gate_week" => json!(notes.gates.week),
            "gate_week_stop" => json!(notes.gates.week_stop),
            "gate_share" => json!(notes.gates.share),
            "paid_api_fallback" => json!(notes.paid_api_fallback),
            "paid_api_cap" => json!(notes.paid_api_cap_usd),
            "notify_events" => if notes.notify_set { json!(notes.notify_events) } else { json!(crate::notify::EVENTS.iter().map(|(e, _)| *e).collect::<Vec<_>>()) },
            "notify_phone" => json!(if notes.notify_phone.is_empty() { "none" } else { notes.notify_phone.as_str() }),
            "digest_times" => json!(crate::digest::effective_times(notes.digest_set, &notes.digest_times)),
            _ => Value::Null,
        }
    }

    /// Apply through the same setter the Settings window uses.
    fn setting_apply(&self, sp: &Spec, ws: &str, v: &Value) -> Result<(), String> {
        let notes = self.store.lock().unwrap().notes(ws).cloned().unwrap_or_default();
        let f = v.as_f64().unwrap_or(0.0);
        let str_of = |v: &Value| v.as_str().unwrap_or("").to_string();
        match sp.key {
            "orch_backend" | "thread_backend" | "api_mix" | "max_effort" | "orch_effort" | "thread_effort" | "orch_model"
            | "thread_model" | "permission_default" | "check_updates" | "auto_handoff_at" | "theme" => {
                let mut patch = serde_json::Map::new();
                patch.insert(sp.key.to_string(), v.clone());
                self.update_settings(&Value::Object(patch))
            }
            "plan_api_mix" => {
                self.set_mix_in(ws, v.as_u64().unwrap_or(0).min(10) as u8);
                Ok(())
            }
            "permission" => self.set_permission_in(ws, &str_of(v)),
            "busy_mode" => {
                let s = str_of(v);
                let minutes = s.strip_prefix("on:").and_then(|m| m.parse::<f64>().ok()).unwrap_or(0.0);
                let text = self.set_busy(s != "off", minutes, "user (approved request)");
                self.hub.broadcast(json!({"kind": "toast", "text": text}));
                Ok(())
            }
            "lesson_scope" => self.set_lesson_scope_in(ws, &str_of(v)),
            "budget_day" => self.set_budget_in(ws, f, notes.budget_week),
            "budget_week" => self.set_budget_in(ws, notes.budget_day, f),
            "usage_gates" => self.set_capacity_settings_in(ws, gates_of(v), notes.paid_api_fallback, notes.paid_api_cap_usd),
            "gate_five_hour" | "gate_week" | "gate_week_stop" | "gate_share" => {
                let mut g = notes.gates;
                match sp.key {
                    "gate_five_hour" => g.five_hour = f,
                    "gate_week" => g.week = f,
                    "gate_week_stop" => g.week_stop = f,
                    _ => g.share = f,
                }
                self.set_capacity_settings_in(ws, g, notes.paid_api_fallback, notes.paid_api_cap_usd)
            }
            "paid_api_fallback" => self.set_capacity_settings_in(ws, notes.gates, v.as_bool() == Some(true), notes.paid_api_cap_usd),
            "paid_api_cap" => self.set_capacity_settings_in(ws, notes.gates, notes.paid_api_fallback, f),
            "notify_events" | "notify_phone" => {
                let cur_events: Vec<String> = self.setting_now(spec_of("notify_events").unwrap(), ws).as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                if sp.key == "notify_events" {
                    let events = v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    self.set_notify_in(ws, events, &notes.notify_phone)
                } else {
                    let p = str_of(v);
                    self.set_notify_in(ws, cur_events, if p == "none" { "" } else { &p })
                }
            }
            "digest_times" => {
                let t = v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                self.set_digests_in(ws, t)
            }
            other => Err(format!("{other} isn't supported")),
        }
    }

    /// Audit: every line goes into the app's own hash-chained log (in the app's data folder),
    /// and business workspaces also get theirs.
    fn setreq_audit(&self, ws: &str, line: &str) {
        let line = crate::vault::redact(&format!("setting {line}"));
        if self.is_business(ws) {
            self.audit(ws, &line);
        } else {
            let mut st = self.store.lock().unwrap();
            st.audit.push((now(), ws.to_string(), line.clone()));
            let over = st.audit.len().saturating_sub(5000);
            st.audit.drain(..over);
            st.save();
        }
        let mut st = self.store.lock().unwrap();
        let tip = crate::queue::audit_append(&self.paths.data_dir.to_string_lossy(), &st.app_audit_tip, &format!("{ws}: {line}"));
        st.app_audit_tip = tip;
        st.save();
    }

    /// request_setting_change: ask the user to change one setting; waits for their answer.
    pub async fn request_setting_change(self: &Arc<Self>, key: &str, args: &Value) -> Result<String, String> {
        self.request_setting_change_with(key, args, SET_WAIT).await
    }

    pub async fn request_setting_change_with(self: &Arc<Self>, key: &str, args: &Value, wait: Duration) -> Result<String, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let (setting, why, scope_arg) = (s("setting"), s("why"), s("scope"));
        if setting.is_empty() {
            return Err(format!("setting is required. Supported: {}", supported_list()));
        }
        let sp = resolve(&setting, &scope_arg)?;
        let value = args.get("value").filter(|v| !v.is_null()).ok_or("value is required")?;
        if why.is_empty() {
            return Err("why is required: one line the user reads before approving".into());
        }
        let revert = match args.get("revert_after_minutes").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(as_num(v).filter(|m| *m >= 1.0 && *m <= MAX_REVERT_MIN).ok_or(format!("revert_after_minutes must be 1 to {MAX_REVERT_MIN:.0}"))?.round()),
        };
        if sp.key == "busy_mode" && revert.is_some() {
            return Err("busy mode can't have revert_after_minutes: give busy mode a number of minutes as its value and it ends by itself".into());
        }
        let ws = self.ws_of(key);
        if sp.business && !self.is_business(&ws) {
            return Err(format!("{} is for business workspaces only", sp.key));
        }
        let new = parse(sp, value)?;
        let old = self.setting_now(sp, &ws);
        let (old_text, new_text) = (display(sp, &old), display(sp, &new));
        if old == new {
            return Err(format!("{} is already {new_text}: nothing to change", sp.name));
        }
        let warn = careful(sp, &old, &new);
        let (ws_name, session) = (folder_name(&ws), if key.starts_with(ORCHESTRATOR) { ORCHESTRATOR.to_string() } else { key.to_string() });
        let who = format!("{ws_name} / {session}");
        let scope_label = if sp.scope == Scope::App { "the whole app".to_string() } else { format!("workspace {ws_name}") };
        let revert_line = revert.map(|m| format!(", reverts after {}", minutes_text(m))).unwrap_or_default();
        let what = format!("{}: {old_text} → {new_text} ({scope_label}{revert_line})", sp.name);
        self.setreq_audit(&ws, &format!("request by {who}: {} {old} -> {new} scope={scope_label}{revert_line}; why: {why}", sp.key));

        let id = format!("s{}-{:04x}", (now() * 1000.0) as u64, rand::random::<u16>());
        let info = json!({
            "request": id, "setting": sp.key, "name": sp.name,
            "scope": if sp.scope == Scope::App { "app" } else { "workspace" }, "scope_label": scope_label,
            "old": old, "new": new, "old_text": old_text, "new_text": new_text,
            "why": why, "who": who, "from_name": ws_name, "from_session": session,
            "careful": warn, "revert_minutes": revert,
        });
        let need_id = self.need_add(Need {
            workspace: ws.clone(),
            kind: "setting".into(),
            title: format!("Change a setting: {}?", sp.name),
            tldr: format!("{who} asks to change {}: {old_text} → {new_text}", sp.name),
            details: what.clone(),
            why: why.clone(),
            minutes: 1,
            priority: "today".into(),
            source: key.into(),
            ref_id: id.clone(),
            setting: info.clone(),
            ..Default::default()
        });
        let (tx, rx) = oneshot::channel();
        self.setreq_pending.lock().unwrap().insert(id.clone(), SetPending { key: key.into(), need_id: need_id.clone(), tx });
        let mut ev = info.clone();
        ev["kind"] = json!("setting_request");
        ev["id"] = json!(id);
        ev["need_id"] = json!(need_id);
        let ts = self.hub.emit(key, ev);
        if let Some(n) = self.store.lock().unwrap().needs.iter_mut().find(|n| n.id == need_id) {
            n.msg_ts = ts;
        }
        self.needs_changed(&ws);
        self.touch();
        crate::attention();

        // Stopped turn: the CLI hangs up, this future is dropped and nothing changes.
        struct Cleanup(Arc<App>, String, String, String, String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                // Take it out first: the lock must not be held while the entry closes.
                let p = self.0.setreq_pending.lock().unwrap().remove(&self.1);
                if let Some(p) = p {
                    self.0.setreq_closed(&self.1, &self.2, &p.need_id, "cancelled", "the agent stopped waiting: nothing was changed");
                    self.0.setreq_audit(&self.3, &format!("cancelled {} ({}): the agent stopped waiting, not applied", self.1, self.4));
                }
            }
        }
        let _cleanup = Cleanup(self.clone(), id.clone(), key.to_string(), ws.clone(), sp.key.to_string());

        let decision = match tokio::time::timeout(wait, rx).await {
            Ok(Ok(d)) => d,
            Ok(Err(_)) => return Err("the request was cancelled (your turn was stopped); nothing was changed".into()),
            Err(_) => {
                self.setreq_pending.lock().unwrap().remove(&id);
                self.setreq_closed(&id, key, &need_id, "expired", "no answer in time: nothing was changed");
                self.setreq_audit(&ws, &format!("expired {id} ({}): no answer, not applied", sp.key));
                return Err("the user didn't answer in time; nothing was changed. Don't ask again unless it still matters; say so in your summary".into());
            }
        };
        match decision {
            SetDecision::Deny { note } => {
                let n = if note.is_empty() { String::new() } else { format!(": {note}") };
                self.setreq_closed(&id, key, &need_id, "denied", &format!("denied{n}"));
                self.setreq_audit(&ws, &format!("denied {id} ({}) by the user{n}", sp.key));
                Err(format!("the user denied this change; nothing was changed{}", if note.is_empty() { ". Don't ask again the same way".to_string() } else { format!(". Their note: {note}") }))
            }
            SetDecision::Approve => {
                // The user may have taken a while: refuse if the value moved meanwhile.
                let cur = self.setting_now(sp, &ws);
                if cur != old {
                    let now_text = display(sp, &cur);
                    self.setreq_closed(&id, key, &need_id, "stale", &format!("not applied: it changed to {now_text} while waiting"));
                    self.setreq_audit(&ws, &format!("stale {id} ({}): now {cur}, asked from {old}; not applied", sp.key));
                    return Err(format!("not applied: {} changed while you waited (it was {old_text}, it's now {now_text}). Ask again if it still matters", sp.name));
                }
                if let Err(e) = self.setting_apply(sp, &ws, &new) {
                    self.setreq_closed(&id, key, &need_id, "failed", &format!("couldn't apply: {e}"));
                    self.setreq_audit(&ws, &format!("failed {id} ({}): {e}", sp.key));
                    return Err(format!("the user approved it, but it couldn't be applied: {e}"));
                }
                let mut tail = String::new();
                if let Some(m) = revert {
                    let at = now() + m * 60.0;
                    self.store.lock().unwrap().setting_reverts.push(SettingRevert {
                        id: id.clone(), workspace: ws.clone(), setting: sp.key.into(), old: old.clone(), new: new.clone(), at, source: key.into(),
                    });
                    self.store.lock().unwrap().save();
                    tail = format!(" It goes back to {old_text} in {} ({}).", minutes_text(m), clock(at));
                }
                self.setreq_audit(&ws, &format!("approved and applied {id} ({}): {old} -> {new} by the user{}", sp.key,
                    revert.map(|m| format!(", revert in {m:.0} min")).unwrap_or_default()));
                self.setreq_closed(&id, key, &need_id, "applied", &format!("applied: {old_text} → {new_text}.{tail}"));
                Ok(format!("applied: the user approved it. {}: was {old_text}, now {new_text}.{tail}", sp.name))
            }
        }
    }

    /// Mark a resolved request: chat card result, Needs entry closed.
    fn setreq_closed(&self, id: &str, key: &str, need_id: &str, outcome: &str, note: &str) {
        self.hub.emit(key, json!({"kind": "setting_result", "id": id, "outcome": outcome, "note": note}));
        let status = if outcome == "applied" { "done" } else { "dismissed" };
        let by = if matches!(outcome, "applied" | "denied" | "stale" | "failed") { "user" } else { "app" };
        self.close_need(need_id, status, by, note);
        self.touch();
    }

    fn setreq_find(&self, id: &str) -> Option<String> {
        let p = self.setreq_pending.lock().unwrap();
        if p.contains_key(id) {
            return Some(id.to_string());
        }
        p.iter().find(|(_, v)| v.need_id == id).map(|(k, _)| k.clone())
    }

    /// The user's answer to a setting request (IPC only).
    pub fn setreq_decide(&self, id: &str, d: SetDecision) -> Result<(), String> {
        let rid = self.setreq_find(id).ok_or("that setting request is no longer waiting")?;
        let p = self.setreq_pending.lock().unwrap().remove(&rid).ok_or("that setting request is no longer waiting")?;
        p.tx.send(d).map_err(|_| "the agent stopped waiting".to_string())
    }

    /// The window's Approve / Deny (handle_ipc op "setting_req" only, never HTTP).
    pub fn setreq_user(&self, action: &str, v: &Value) -> Result<(), String> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        match action {
            "approve" => self.setreq_decide(&s("id"), SetDecision::Approve),
            "deny" => self.setreq_decide(&s("id"), SetDecision::Deny { note: s("note") }),
            other => Err(format!("unknown setting_req action {other}")),
        }
    }

    pub(super) fn setreq_waiting_ids(&self) -> Vec<String> {
        self.setreq_pending.lock().unwrap().keys().cloned().collect()
    }

    /// A stopped turn drops its waiting requests (the agent then fails closed).
    pub(super) fn setreq_drop_for(&self, key: &str) {
        let dropped: Vec<(String, SetPending)> = {
            let mut m = self.setreq_pending.lock().unwrap();
            let ids: Vec<String> = m.iter().filter(|(_, p)| p.key == key).map(|(k, _)| k.clone()).collect();
            ids.into_iter().filter_map(|k| m.remove(&k).map(|p| (k, p))).collect()
        };
        for (id, p) in dropped {
            let ws = self.ws_of(&p.key);
            self.setreq_closed(&id, &p.key, &p.need_id, "cancelled", "the turn was stopped: nothing was changed");
            self.setreq_audit(&ws, &format!("cancelled {id} (turn stopped): not applied"));
        }
    }

    /// Pending reverts for the window (Settings shows them).
    pub fn setting_reverts_json(&self) -> Value {
        let r = self.store.lock().unwrap().setting_reverts.clone();
        json!(r.iter().map(|r| {
            let name = spec_of(&r.setting).map_or(r.setting.as_str(), |s| s.name);
            let back = spec_of(&r.setting).map(|s| display(s, &r.old)).unwrap_or_default();
            json!({"id": r.id, "ws": r.workspace, "name": name, "back_to": back, "at": r.at})
        }).collect::<Vec<_>>())
    }

    /// The 30 s tick: put back the old value of approved temporary changes that are due.
    pub fn setting_revert_tick(self: &Arc<Self>) {
        self.setting_revert_due(now());
    }

    pub(super) fn setting_revert_due(self: &Arc<Self>, t: f64) {
        // Apply first; an entry leaves the list (and the file) only once it has been handled.
        let due: Vec<SettingRevert> = self.store.lock().unwrap().setting_reverts.iter().filter(|r| r.at <= t).cloned().collect();
        for r in due {
            if !self.store.lock().unwrap().setting_reverts.iter().any(|x| x.id == r.id) {
                continue; // cancelled meanwhile
            }
            let Some(sp) = spec_of(&r.setting) else { continue };
            let cur = self.setting_now(sp, &r.workspace);
            let (old_text, new_text, cur_text) = (display(sp, &r.old), display(sp, &r.new), display(sp, &cur));
            let text = if cur != r.new {
                self.setreq_audit(&r.workspace, &format!("revert skipped {} ({}): changed since, now {cur}", r.id, sp.key));
                format!("{} was not put back to {old_text}: it was changed since (it's now {cur_text}).", sp.name)
            } else if self.is_business(&r.workspace) || !sp.business {
                match self.setting_apply(sp, &r.workspace, &r.old) {
                    Ok(()) => {
                        self.setreq_audit(&r.workspace, &format!("reverted {} ({}): {} -> {} (timer)", r.id, sp.key, r.new, r.old));
                        format!("{} went back to {old_text} (it was {new_text} for a while, as approved).", sp.name)
                    }
                    Err(e) => {
                        self.setreq_audit(&r.workspace, &format!("revert failed {} ({}): {e}", r.id, sp.key));
                        format!("{} could NOT be put back to {old_text}: {e}. Change it in Settings.", sp.name)
                    }
                }
            } else {
                format!("{} could NOT be put back to {old_text}: the workspace isn't a business workspace any more.", sp.name)
            };
            self.hub.broadcast(json!({"kind": "toast", "text": text}));
            let key = if r.source.is_empty() { orch_key(&r.workspace) } else { r.source.clone() };
            self.hub.emit(&key, json!({"kind": "notice", "text": format!("⚙ {text}")}));
            self.tell_agent(&key, &r.workspace, &format!("[setting reverted] {text}"));
            {
                let mut st = self.store.lock().unwrap();
                st.setting_reverts.retain(|x| x.id != r.id);
                st.save();
            }
            self.touch();
        }
    }

    /// The user cancels a pending revert in Settings (IPC only): the setting stays as approved.
    pub fn setreq_revert_cancel(&self, id: &str) -> Result<(), String> {
        let r = {
            let mut st = self.store.lock().unwrap();
            let Some(i) = st.setting_reverts.iter().position(|r| r.id == id) else {
                return Err("that revert is no longer pending".into());
            };
            let r = st.setting_reverts.remove(i);
            st.save();
            r
        };
        let name = spec_of(&r.setting).map_or(r.setting.as_str(), |s| s.name);
        self.setreq_audit(&r.workspace, &format!("revert cancelled {} ({}): stays {} (by the user)", r.id, r.setting, r.new));
        self.hub.broadcast(json!({"kind": "toast", "text": format!("{name} will stay as it is now.")}));
        self.touch();
        Ok(())
    }

    /// The waiting requests of workspace `ws` (by path), with their stored setting entry.
    fn setreq_waiting_in(&self, ws: &str) -> Vec<(String, Value)> {
        let ids: Vec<(String, String, String)> = self.setreq_pending.lock().unwrap().iter().map(|(id, p)| (id.clone(), p.key.clone(), p.need_id.clone())).collect();
        let mut out = vec![];
        for (id, key, need_id) in ids {
            if !crate::store::same_path(&self.ws_of(&key), ws) {
                continue;
            }
            let info = self.store.lock().unwrap().needs.iter().find(|n| n.id == need_id).map(|n| n.setting.clone());
            if let Some(info) = info {
                out.push((id, info));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// A waiting request as the phone answers it (0.7.3 `setreq`): the op it maps to, its
    /// fields now, the fields it asks for, and whether the setting still has the value the
    /// agent saw (else approving changes nothing: `stale_view`). Requests for a setting
    /// with no 0.7.3 op (and timed busy mode, whose end depends on when it's approved)
    /// are `window_only`.
    pub fn setreq_v1(&self, ws: &str, id: &str) -> Result<SetreqV1, crate::api::v1::Err1> {
        use crate::api::v1::err;
        let (_, info) = self.setreq_waiting_in(ws).into_iter().find(|(r, _)| r == id).ok_or_else(|| err(404, "not_found", "no setting request with that id is waiting"))?;
        let key = info["setting"].as_str().unwrap_or("");
        let sp = spec_of(key).ok_or_else(|| err(403, "window_only", "answer this request in the window"))?;
        let op_name = v1_op_of(key).ok_or_else(|| err(403, "window_only", format!("{key} is answered in the window only")))?;
        let op = crate::api::settings_v1::find(op_name).ok_or_else(|| err(403, "window_only", "answer this request in the window"))?;
        let at = if op.at == crate::api::settings_v1::Where::App { None } else { Some(ws) };
        let old = self.settings_fields(op, at, "")?;
        let new = v1_new_fields(key, &info["new"], &old).ok_or_else(|| err(403, "window_only", format!("this {key} request is answered in the window only")))?;
        let fresh = self.setting_now(sp, ws) == info["old"];
        Ok(SetreqV1 { id: id.to_string(), op, target: String::new(), old, new, fresh })
    }

    /// A phone's signed answer (after every check, the nonce used up): the window's own
    /// Approve / Deny, and the `SETTING` audit line.
    pub fn setreq_v1_answer(&self, ws: &str, r: &SetreqV1, by: &crate::api::By, approve: bool) -> Result<(), crate::api::v1::Err1> {
        let d = if approve { SetDecision::Approve } else { SetDecision::Deny { note: String::new() } };
        self.setreq_decide(&r.id, d).map_err(|e| crate::api::v1::err(409, "stale_view", e))?;
        let line = format!("SETTING {} request {} {} {}", r.op.op, r.id, if approve { "approved" } else { "rejected" }, by.words());
        if r.op.at == crate::api::settings_v1::Where::App {
            self.app_audit(&line);
        } else {
            self.audit(ws, &line);
        }
        Ok(())
    }

    /// `GET /workspaces/{ws}/setting-requests`: every waiting request of the workspace.
    pub fn setreq_v1_list(&self, ws: &str) -> Vec<Value> {
        use crate::api::settings_v1::fields_hash;
        self.setreq_waiting_in(ws).into_iter().map(|(id, info)| {
            let base = json!({"id": id, "setting": info["setting"], "name": info["name"], "old_text": info["old_text"], "new_text": info["new_text"],
                "why": info["why"], "who": info["who"], "careful": info["careful"], "revert_minutes": info["revert_minutes"]});
            match self.setreq_v1(ws, &id) {
                Ok(r) => {
                    let mut v = base;
                    v["op"] = json!(r.op.op);
                    v["kind"] = json!(r.op.kind.name());
                    v["app_wide"] = json!(r.op.at == crate::api::settings_v1::Where::App);
                    v["target"] = json!("");
                    v["old_fields"] = r.old.clone();
                    v["new_fields"] = r.new.clone();
                    v["old_hash"] = json!(fields_hash(r.op, &r.old).unwrap_or_default());
                    v["new_hash"] = json!(fields_hash(r.op, &r.new).unwrap_or_default());
                    v["stale"] = json!(!r.fresh);
                    v
                }
                Err(e) => {
                    let mut v = base;
                    v["window_only"] = json!(e.code == "window_only");
                    v
                }
            }
        }).collect()
    }
}

/// A waiting request mapped to its 0.7.3 op.
pub struct SetreqV1 {
    pub id: String,
    pub op: &'static crate::api::settings_v1::Op,
    /// The item the op acts on, from the stored request (empty for every op a request
    /// can map to today); the phone's signature covers it, the body never names it.
    pub target: String,
    /// The op's fields now, and the ones the request asks for.
    pub old: Value,
    pub new: Value,
    /// The setting still has the value the agent saw.
    pub fresh: bool,
}

/// The 0.7.3 op a requestable setting belongs to (None: window only).
pub fn v1_op_of(key: &str) -> Option<&'static str> {
    Some(match key {
        "busy_mode" => "busy",
        "lesson_scope" => "lesson_scope",
        "budget_day" | "budget_week" => "budget",
        "usage_gates" | "gate_five_hour" | "gate_week" | "gate_week_stop" | "gate_share" | "paid_api_fallback" | "paid_api_cap" => "capacity",
        "plan_api_mix" => "mix",
        "notify_events" | "notify_phone" => "notify",
        "digest_times" => "digests",
        "orch_effort" => "user.orch_effort",
        "thread_effort" => "user.thread_effort",
        "auto_handoff_at" => "user.auto_handoff_at",
        "check_updates" => "user.check_updates",
        "theme" => "user.theme",
        _ => return None,
    })
}

/// The op's fields once the request's new value (in `parse`'s form) is applied to `cur`.
fn v1_new_fields(key: &str, new: &Value, cur: &Value) -> Option<Value> {
    let mut f = cur.clone();
    // Dollars to cents and fractions to percent: both are hundredths.
    let hundredths = |v: &Value| v.as_f64().map(|x| json!((x.max(0.0) * 100.0).round() as u64));
    let (cents, pct) = (hundredths, hundredths);
    match key {
        "busy_mode" => match new.as_str()? {
            "on" => f = json!({"on": true, "until": 0}),
            "off" => f = json!({"on": false, "until": 0}),
            _ => return None,
        },
        "lesson_scope" => f["scope"] = new.clone(),
        "budget_day" => f["day"] = cents(new)?,
        "budget_week" => f["week"] = cents(new)?,
        "usage_gates" => {
            for k in ["five_hour", "week", "week_stop", "share"] {
                f[k] = pct(new.get(k)?)?;
            }
        }
        "gate_five_hour" => f["five_hour"] = pct(new)?,
        "gate_week" => f["week"] = pct(new)?,
        "gate_week_stop" => f["week_stop"] = pct(new)?,
        "gate_share" => f["share"] = pct(new)?,
        "paid_api_fallback" => f["fallback"] = json!(new.as_bool()?),
        "paid_api_cap" => f["cap"] = cents(new)?,
        "plan_api_mix" => f["value"] = json!(new.as_u64()?),
        "notify_events" => f["events"] = new.clone(),
        "notify_phone" => f["phone"] = json!(match new.as_str()? { "none" => "", p => p }),
        "digest_times" => f["times"] = new.clone(),
        "orch_effort" | "thread_effort" | "auto_handoff_at" | "check_updates" | "theme" => f["value"] = new.clone(),
        _ => return None,
    }
    Some(f)
}

fn minutes_text(m: f64) -> String {
    if m >= 1440.0 && (m % 1440.0) == 0.0 {
        let d = (m / 1440.0) as u64;
        format!("{d} day{}", if d == 1 { "" } else { "s" })
    } else if m >= 120.0 && (m % 60.0) == 0.0 {
        format!("{:.0} h", m / 60.0)
    } else if m >= 60.0 {
        format!("{:.1} h", m / 60.0).replace(".0 h", " h")
    } else {
        format!("{m:.0} min")
    }
}

fn clock(t: f64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(t as i64, 0).single().map(|d| d.format("%H:%M").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;

    /// biz: a paused business workspace (so nothing starts a CLI turn), shown in the window.
    fn app(name: &str) -> (Arc<App>, String, String) {
        let root = std::env::temp_dir().join(format!("orch-setreq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let biz = root.join("biz");
        std::fs::create_dir_all(&biz).unwrap();
        let biz = biz.to_string_lossy().to_string();
        let state = json!({
            "workspace": biz, "open_workspaces": [biz],
            "projects": {biz.clone(): {"kind": "business", "paused": true}},
            "threads": [{"name": "worker-a", "workspace": biz, "cwd": biz, "status": "idle"}],
        });
        std::fs::write(root.join("state.json"), state.to_string()).unwrap();
        // An installed app has both files (state.json alone is a lost settings.json, a heads-up).
        std::fs::write(root.join("settings.json"), "{}").unwrap();
        let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
        let key = orch_key(&biz);
        (app, biz, key)
    }

    async fn pending(app: &App) -> String {
        for _ in 0..200 {
            if let Some(p) = app.setreq_pending.lock().unwrap().values().next() {
                return p.need_id.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no request became pending");
    }

    fn spawn(app: &Arc<App>, key: &str, args: Value) -> tokio::task::JoinHandle<Result<String, String>> {
        let (a, k) = (app.clone(), key.to_string());
        tokio::spawn(async move { a.request_setting_change(&k, &args).await })
    }

    fn gates(app: &App, ws: &str) -> crate::capacity::Gates {
        app.store.lock().unwrap().notes(ws).unwrap().gates
    }

    fn audit(app: &App) -> String {
        app.store.lock().unwrap().audit.iter().map(|a| a.2.clone()).collect::<Vec<_>>().join("\n")
    }

    fn gates_off() -> Value {
        json!({"setting": "usage_gates", "value": "off", "why": "the user said to ignore the limits for a while"})
    }

    #[tokio::test]
    async fn the_call_blocks_until_approved_and_applies_via_the_normal_path() {
        let (app, biz, key) = app("approve");
        let h = spawn(&app, &key, gates_off());
        let need = pending(&app).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!h.is_finished(), "it waits for the user");
        assert_eq!(gates(&app, &biz).week, 0.60, "nothing changes before the OK");
        let v = app.needs_of(&biz).open.into_iter().find(|v| v.id == need).expect("a Needs you entry");
        assert_eq!(v.kind, "setting");
        assert!(v.waiting && v.careful, "gates off is careful");
        assert_eq!(v.setting["name"], "Usage gates");
        assert_eq!(v.setting["new_text"], "off (all at 100%)");
        assert!(v.setting["old_text"].as_str().unwrap().contains("week 60%"));
        assert!(v.setting["who"].as_str().unwrap().ends_with("/ orchestrator"));
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        let r = h.await.unwrap().unwrap();
        assert!(r.starts_with("applied") && r.contains("was 5-hour 70%") && r.contains("now off"), "{r}");
        let g = gates(&app, &biz);
        assert!(g.five_hour == 1.0 && g.week == 1.0 && g.week_stop == 1.0 && g.share == 1.0);
        let a = audit(&app);
        assert!(a.contains("setting request by") && a.contains("setting approved and applied"), "{a}");
        assert!(a.contains("USAGE GATES SET 5h=100%"), "the Settings path ran and logged: {a}");
        assert!(app.needs_of(&biz).open.iter().all(|v| v.id != need), "the entry closes");
    }

    #[tokio::test]
    async fn app_wide_settings_apply_through_update_settings() {
        let (app, _, key) = app("appwide");
        let h = spawn(&app, &key, json!({"setting": "max_effort", "value": "xhigh", "why": "big refactor", "scope": "app"}));
        let need = pending(&app).await;
        let v = app.needs_of(&app.workspace()).open.into_iter().find(|v| v.id == need).unwrap();
        assert!(v.careful, "raising the effort cap is careful");
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        h.await.unwrap().unwrap();
        assert_eq!(app.settings().max_effort, "xhigh");
        let saved = std::fs::read_to_string(app.paths.settings_file()).unwrap();
        assert!(saved.contains("\"max_effort\": \"xhigh\""), "saved like the Settings tab does");
        // Lowering it is not careful.
        let h = spawn(&app, &key, json!({"setting": "max_effort", "value": "low", "why": "save usage"}));
        let need = pending(&app).await;
        assert!(!app.needs_of(&app.workspace()).open.into_iter().find(|v| v.id == need).unwrap().careful);
        app.setreq_user("deny", &json!({"id": need})).unwrap();
        assert!(h.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn deny_returns_the_note_and_changes_nothing() {
        let (app, biz, key) = app("deny");
        let h = spawn(&app, &key, gates_off());
        let need = pending(&app).await;
        app.setreq_user("deny", &json!({"id": need, "note": "not this week"})).unwrap();
        let e = h.await.unwrap().unwrap_err();
        assert!(e.contains("nothing was changed") && e.contains("not this week"), "{e}");
        assert_eq!(gates(&app, &biz).week, 0.60);
        assert!(audit(&app).contains("setting denied"));
    }

    #[tokio::test]
    async fn dismissing_the_entry_denies_it() {
        let (app, biz, key) = app("dismiss");
        let h = spawn(&app, &key, gates_off());
        let need = pending(&app).await;
        app.need_user(&crate::api::By::window_for_test(), "dismiss", &need, None, &json!({"note": "no"})).unwrap();
        assert!(h.await.unwrap().unwrap_err().contains("nothing was changed"));
        assert_eq!(gates(&app, &biz).week, 0.60);
        assert!(app.need_user(&crate::api::By::window_for_test(), "done", &need, None, &json!({})).is_err());
    }

    #[tokio::test]
    async fn a_timeout_fails_closed() {
        let (app, biz, key) = app("timeout");
        let e = app.request_setting_change_with(&key, &gates_off(), Duration::from_millis(50)).await.unwrap_err();
        assert!(e.contains("nothing was changed"), "{e}");
        assert_eq!(gates(&app, &biz).week, 0.60);
        assert!(app.setreq_pending.lock().unwrap().is_empty());
        assert!(app.needs_of(&biz).open.iter().all(|v| v.kind != "setting"), "the entry closes");
        assert!(app.setreq_user("approve", &json!({"id": "n1"})).is_err(), "a late click finds nothing");
        assert!(audit(&app).contains("setting expired"));
    }

    #[tokio::test]
    async fn a_stopped_turn_fails_closed() {
        let (app, biz, key) = app("stop");
        let h = spawn(&app, &key, gates_off());
        let need = pending(&app).await;
        app.stop(&key);
        let e = h.await.unwrap().unwrap_err();
        assert!(e.contains("nothing was changed"), "{e}");
        assert!(app.setreq_user("approve", &json!({"id": need})).is_err());
        assert_eq!(gates(&app, &biz).week, 0.60);
    }

    #[tokio::test]
    async fn a_dropped_call_fails_closed() {
        let (app, biz, key) = app("drop");
        let h = spawn(&app, &key, gates_off());
        let need = pending(&app).await;
        h.abort();
        let _ = h.await;
        assert!(app.setreq_user("approve", &json!({"id": need})).is_err());
        assert!(app.needs_of(&biz).open.iter().all(|v| v.id != need));
        assert_eq!(gates(&app, &biz).week, 0.60);
    }

    #[tokio::test]
    async fn a_restart_closes_open_requests() {
        let (app, biz, key) = app("restart");
        let h = spawn(&app, &key, gates_off());
        pending(&app).await;
        h.abort();
        // Simulate an entry left open by a crash, then the restart pass.
        app.store.lock().unwrap().needs.push(Need { id: "n99".into(), workspace: biz.clone(), kind: "setting".into(), status: "open".into(), ..Default::default() });
        app.needs_after_restart();
        let n = app.store.lock().unwrap().needs.iter().find(|n| n.id == "n99").cloned().unwrap();
        assert_eq!(n.status, "dismissed");
        assert!(n.note.contains("nothing was changed"));
    }

    #[tokio::test]
    async fn a_stale_request_is_refused() {
        let (app, biz, key) = app("stale");
        let h = spawn(&app, &key, gates_off());
        let need = pending(&app).await;
        // The user changes the gates in Settings while the request waits.
        app.set_capacity_settings_in(&biz, crate::capacity::Gates { five_hour: 0.5, ..Default::default() }, false, 0.0).unwrap();
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        let e = h.await.unwrap().unwrap_err();
        assert!(e.contains("not applied") && e.contains("changed while you waited"), "{e}");
        assert_eq!(gates(&app, &biz).five_hour, 0.5, "the user's own change stays");
        assert!(audit(&app).contains("setting stale"));
    }

    #[tokio::test]
    async fn secrets_and_user_only_things_are_refused() {
        let (app, _, key) = app("secrets");
        for s in ["api_key", "clear_api_key", "api_workspace_id", "vault_secret", "NTFY_TOKEN", "phone_feed", "phone_decide",
            "phone_enrol", "xws_rule", "message_rules", "cli_path", "outbound_paused", "paused", "kill_switch",
            "image_gen", "image_gen_daily_cap", "image_gen_any_provider", "Image gen"] {
            let e = app.request_setting_change(&key, &json!({"setting": s, "value": "x", "why": "y"})).await.unwrap_err();
            assert!(e.contains("can't be changed by request"), "{s}: {e}");
        }
        assert!(app.setreq_pending.lock().unwrap().is_empty());
        assert!(app.needs_of(&app.workspace()).open.is_empty(), "no entry for a refused request");
    }

    #[tokio::test]
    async fn values_are_checked_like_the_settings_tab() {
        let (app, _, key) = app("values");
        for (s, v) in [("orch_backend", json!("cloud")), ("plan_api_mix", json!(11)), ("max_effort", json!("ultra")),
            ("permission", json!("root")), ("gate_week", json!(150)), ("budget_day", json!(-1)), ("digest_times", json!(["9am"])),
            ("notify_events", json!(["everything"])), ("notify_phone", json!("sms")), ("theme", json!("pink")),
            ("busy_mode", json!(0)), ("usage_gates", json!({"week": 90}))] {
            let e = app.request_setting_change(&key, &json!({"setting": s, "value": v, "why": "y"})).await.unwrap_err();
            assert!(!e.contains("unknown setting"), "{s}: {e}");
        }
        assert!(app.request_setting_change(&key, &json!({"setting": "max_effort", "value": "high", "why": "y"})).await.unwrap_err().contains("already"));
        assert!(app.request_setting_change(&key, &json!({"setting": "nope", "value": 1, "why": "y"})).await.unwrap_err().contains("Supported"));
        assert!(app.request_setting_change(&key, &json!({"setting": "max_effort", "value": "max"})).await.unwrap_err().contains("why"));
        assert!(app.request_setting_change(&key, &json!({"setting": "max_effort", "value": "max", "why": "y", "scope": "workspace"})).await.unwrap_err().contains("app-wide"));
        assert!(app.setreq_pending.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn business_only_settings_need_a_business_workspace() {
        let (app, biz, key) = app("devws");
        app.store.lock().unwrap().projects.get_mut(&biz).unwrap().kind = String::new();
        let e = app.request_setting_change(&key, &gates_off()).await.unwrap_err();
        assert!(e.contains("business workspaces only"), "{e}");
    }

    #[tokio::test]
    async fn the_revert_timer_restores_the_old_value() {
        let (app, biz, key) = app("revert");
        let mut args = gates_off();
        args["revert_after_minutes"] = json!(120);
        let h = spawn(&app, &key, args);
        let need = pending(&app).await;
        let v = app.needs_of(&biz).open.into_iter().find(|v| v.id == need).unwrap();
        assert_eq!(v.setting["revert_minutes"], 120.0);
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        let r = h.await.unwrap().unwrap();
        assert!(r.contains("goes back to") && r.contains("2 h"), "{r}");
        assert_eq!(gates(&app, &biz).week, 1.0);
        let at = app.store.lock().unwrap().setting_reverts[0].at;
        app.setting_revert_due(at - 60.0);
        assert_eq!(gates(&app, &biz).week, 1.0, "not before its time");
        app.setting_revert_due(at + 1.0);
        let g = gates(&app, &biz);
        assert!(g.five_hour == 0.70 && g.week == 0.60 && g.week_stop == 0.80 && g.share == 0.50, "back to the old gates");
        assert!(app.store.lock().unwrap().setting_reverts.is_empty());
        assert!(audit(&app).contains("setting reverted"));
        // The agent hears about it (a paused workspace holds it in the queue or news).
        let told = app.queues.lock().unwrap().get(&key).map(|q| q.iter().any(|m| m.text.contains("[setting reverted]"))).unwrap_or(false)
            || app.drain_inbox(&key).is_some_and(|t| t.contains("[setting reverted]"));
        assert!(told, "the agent is told");
    }

    #[tokio::test]
    async fn a_revert_skips_a_value_the_user_changed_since() {
        let (app, biz, key) = app("revert-skip");
        let mut args = json!({"setting": "budget_day", "value": 50, "why": "a big order"});
        args["revert_after_minutes"] = json!(60);
        let h = spawn(&app, &key, args);
        let need = pending(&app).await;
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        h.await.unwrap().unwrap();
        app.set_budget_in(&biz, 80.0, 0.0).unwrap();
        app.setting_revert_due(now() + 7200.0);
        assert_eq!(app.store.lock().unwrap().notes(&biz).unwrap().budget_day, 80.0);
        assert!(audit(&app).contains("revert skipped"));
    }

    #[tokio::test]
    async fn a_thread_asks_for_its_own_workspace() {
        let (app, biz, _) = app("thread");
        let h = spawn(&app, "worker-a", json!({"setting": "permission", "value": "manual", "why": "be safe", "scope": "workspace"}));
        let need = pending(&app).await;
        let v = app.needs_of(&biz).open.into_iter().find(|v| v.id == need).unwrap();
        assert!(v.setting["who"].as_str().unwrap().ends_with("/ worker-a") && !v.careful);
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        h.await.unwrap().unwrap();
        assert_eq!(app.permission_in(&biz), "manual");
    }

    /// Every request asks: approving one leaves nothing behind that lets the next one through.
    #[tokio::test]
    async fn no_always_allow_exists() {
        let (app, _, key) = app("always");
        assert!(app.setreq_user("allow_always", &json!({"id": "x"})).is_err());
        assert!(app.setreq_user("always", &json!({"id": "x"})).is_err());
        let h = spawn(&app, &key, json!({"setting": "theme", "value": "light", "why": "eyes"}));
        let need = pending(&app).await;
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        h.await.unwrap().unwrap();
        // The next request still waits for the user.
        let h = spawn(&app, &key, json!({"setting": "theme", "value": "dark", "why": "eyes"}));
        pending(&app).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!h.is_finished(), "a second change asks again");
        assert_eq!(app.settings().theme, "light");
        let me = include_str!("setreq_app.rs");
        let body = &me[..me.find("#[cfg(test)]").unwrap()];
        for w in ["\"always\"", "\"allow_always\"", "rule_add", "xws_rule", "always_allow"] {
            assert!(!body.contains(w), "no {w} path in setreq_app");
        }
        app.stop(&key);
        let _ = h.await;
    }

    #[tokio::test]
    async fn full_access_models_and_busy_reverts_are_refused() {
        let (app, _, key) = app("refuse");
        for (st, sc) in [("permission", "workspace"), ("permission_default", "app"), ("permission", "app")] {
            let e = app.request_setting_change(&key, &json!({"setting": st, "scope": sc, "value": "bypassPermissions", "why": "y"})).await.unwrap_err();
            assert!(e.contains("full access is set only by you, in Settings"), "{st}: {e}");
        }
        for st in ["orch_model", "thread_model"] {
            let e = app.request_setting_change(&key, &json!({"setting": st, "value": "--dangerous", "why": "y"})).await.unwrap_err();
            assert!(e.contains("can't start with -"), "{e}");
        }
        let e = app.request_setting_change(&key, &json!({"setting": "busy_mode", "value": "on", "revert_after_minutes": 30, "why": "y"})).await.unwrap_err();
        assert!(e.contains("busy mode can't have revert_after_minutes"), "{e}");
        assert!(app.setreq_pending.lock().unwrap().is_empty());
    }

    #[test]
    fn changes_that_quiet_the_app_or_swap_models_are_careful() {
        let c = |k: &str, old: Value, new: Value| careful(spec_of(k).unwrap(), &old, &new);
        let quiet = Some(QUIET);
        assert_eq!(c("busy_mode", json!("off"), json!("on")), quiet);
        assert_eq!(c("busy_mode", json!("off"), json!("on:30")), quiet);
        assert_eq!(c("busy_mode", json!("on"), json!("off")), None);
        assert_eq!(c("notify_events", json!(["urgent", "budget"]), json!(["urgent"])), quiet);
        assert_eq!(c("notify_events", json!(["urgent"]), json!(["urgent", "budget"])), None);
        assert_eq!(c("notify_phone", json!("ntfy"), json!("none")), quiet);
        assert_eq!(c("notify_phone", json!("none"), json!("ntfy")), None);
        assert_eq!(c("digest_times", json!(["09:00"]), json!([])), quiet);
        assert_eq!(c("digest_times", json!([]), json!(["09:00"])), None);
        assert_eq!(c("check_updates", json!(true), json!(false)), quiet);
        assert_eq!(c("check_updates", json!(false), json!(true)), None);
        assert!(c("orch_model", json!(""), json!("claude-sonnet-5-5")).is_some());
        assert!(c("thread_model", json!("a"), json!("")).is_some());
        assert!(QUIET.contains("You'll hear less from the app"));
    }

    /// An agent can't even ask for local as a default backend (the user picks local per thread).
    #[test]
    fn an_agent_cannot_request_local_as_a_default_backend() {
        for k in ["orch_backend", "thread_backend"] {
            assert!(parse(spec_of(k).unwrap(), &json!("local")).is_err(), "{k}");
            assert!(parse(spec_of(k).unwrap(), &json!("Local")).is_err(), "{k}");
            assert_eq!(parse(spec_of(k).unwrap(), &json!("API")).unwrap(), json!("api"), "{k}");
        }
    }

    #[test]
    fn long_times_are_shown_plainly() {
        assert_eq!(minutes_text(MAX_REVERT_MIN), "7 days");
        assert_eq!(minutes_text(1440.0), "1 day");
        assert_eq!(minutes_text(120.0), "2 h");
        assert_eq!(minutes_text(90.0), "1.5 h");
        assert_eq!(minutes_text(30.0), "30 min");
    }

    #[tokio::test]
    async fn app_wide_changes_reach_a_hash_chained_log() {
        let (app, biz, key) = app("chain");
        app.store.lock().unwrap().projects.get_mut(&biz).unwrap().kind = String::new();
        let h = spawn(&app, &key, json!({"setting": "max_effort", "value": "xhigh", "why": "big refactor", "scope": "app"}));
        let need = pending(&app).await;
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        h.await.unwrap().unwrap();
        let log = std::fs::read_to_string(app.paths.data_dir.join("queue").join("audit.log")).unwrap();
        assert!(log.contains("setting request by") && log.contains("setting approved and applied"), "{log}");
        assert!(log.lines().all(|l| l.rsplit_once("  #").is_some_and(|(_, h)| h.len() == 16)), "every line is chained: {log}");
        assert!(!app.store.lock().unwrap().app_audit_tip.is_empty());
    }

    #[tokio::test]
    async fn a_pending_revert_can_be_cancelled_and_stays() {
        let (app, biz, key) = app("revert-cancel");
        let mut args = gates_off();
        args["revert_after_minutes"] = json!(60);
        let h = spawn(&app, &key, args);
        let need = pending(&app).await;
        app.setreq_user("approve", &json!({"id": need})).unwrap();
        h.await.unwrap().unwrap();
        let id = app.store.lock().unwrap().setting_reverts[0].id.clone();
        assert!(app.setreq_revert_cancel("nope").is_err());
        app.setreq_revert_cancel(&id).unwrap();
        assert!(app.store.lock().unwrap().setting_reverts.is_empty());
        app.setting_revert_due(now() + 7200.0);
        assert_eq!(gates(&app, &biz).week, 1.0, "stays as approved");
        assert!(audit(&app).contains("revert cancelled"));
    }

    #[tokio::test]
    async fn a_restart_tells_the_chat_card_it_was_cancelled() {
        let (app, biz, key) = app("restart-card");
        app.store.lock().unwrap().needs.push(Need { id: "n98".into(), workspace: biz, kind: "setting".into(), status: "open".into(), source: key.clone(), ref_id: "s1".into(), ..Default::default() });
        app.needs_after_restart();
        let ev = app.hub.history(&key, 20);
        assert!(ev.iter().any(|e| e["kind"] == "setting_result" && e["id"] == "s1" && e["outcome"] == "cancelled"), "{ev:?}");
    }
}
