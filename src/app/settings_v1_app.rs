//! 0.7.3 on the app side (docs/api-design.md "0.7.3: settings, spend and budget from the
//! phone"): each op's current fields (what the phone shows and hashes), the change through
//! the window's own function, `settings_changed`, the `SETTING` audit line, and the
//! window-only switches. The routes are in api/v1_settings.rs.

use super::*;
use crate::api::settings_v1::{self as sv, Kind, Op, Where};
use crate::api::v1::{err, Err1};
use crate::api::By;

/// Ops that exist only in business workspaces (their window functions refuse elsewhere).
pub fn business_only(op: &str) -> bool {
    matches!(op, "digests" | "notify" | "schedule" | "budget" | "capacity" | "line")
}

fn cents(x: f64) -> u64 {
    (x.max(0.0) * 100.0).round() as u64
}

fn percent(x: f64) -> u64 {
    (x.max(0.0) * 100.0).round() as u64
}

/// A schedule's days as the phone shows and signs them: day names joined by ",", "" every
/// day (what `schedule::parse_days` reads back).
fn days_text(days: &[u8]) -> String {
    days.iter().map(|i| crate::schedule::DAY_NAMES[*i as usize % 7]).collect::<Vec<_>>().join(",")
}

fn bad(e: impl Into<String>) -> Err1 {
    err(400, "bad_request", e)
}

fn window_only(what: &str) -> Err1 {
    err(403, "window_only", format!("{what} is changed in the window only"))
}

/// Who a phone-made schedule's message is sent as: `client:<fp>` and the client's name.
pub struct Origin<'a> {
    pub fp: &'a str,
    pub name: &'a str,
}

impl App {
    /// A settings or spending switch: app-wide (`ws` None) or the workspace's (by path).
    pub fn phone_switch_on(&self, kind: Kind, ws: Option<&str>) -> bool {
        let st = self.store.lock().unwrap();
        match (kind, ws) {
            (Kind::Setting, None) => st.phone_settings_all,
            (Kind::Spend, None) => st.phone_spend_all,
            (Kind::Setting, Some(w)) => st.notes(w).is_some_and(|n| n.phone_settings),
            (Kind::Spend, Some(w)) => st.notes(w).is_some_and(|n| n.phone_spend),
        }
    }

    /// Turn a settings or spending switch on (the window only) or off (the window, or a
    /// client with stop). `ws` None is the app-wide one.
    pub fn set_phone_switch(&self, by: &By, kind: Kind, ws: Option<&str>, on: bool) -> Result<(), String> {
        let what = match kind {
            Kind::Setting => "SETTINGS",
            Kind::Spend => "SPENDING",
        };
        if on && !by.is_window() {
            return Err(format!("phone {} changes can only be turned on in the window", what.to_lowercase()));
        }
        {
            let mut st = self.store.lock().unwrap();
            let slot = match (kind, ws) {
                (Kind::Setting, None) => &mut st.phone_settings_all,
                (Kind::Spend, None) => &mut st.phone_spend_all,
                (Kind::Setting, Some(w)) => &mut st.notes_mut(w).phone_settings,
                (Kind::Spend, Some(w)) => &mut st.notes_mut(w).phone_spend,
            };
            *slot = on;
            st.save();
        }
        let line = format!("PHONE {what} {}{} {}", if on { "ON" } else { "OFF" }, if ws.is_none() { " (app-wide)" } else { "" }, by.words());
        self.settings_audit(ws, &line);
        self.touch();
        Ok(())
    }

    /// The window's switch op (`set_phone_settings {kind, scope: "ws"|"app", ws?, on}`); `by`
    /// is the window's seal. `ws_id`: a v1 workspace id, or "" for the window's workspace.
    pub fn set_phone_switch_window(&self, by: &By, kind: &str, scope: &str, ws_id: &str, on: bool) -> Result<(), String> {
        let kind = match kind {
            "settings" => Kind::Setting,
            "spend" => Kind::Spend,
            _ => return Err("kind is settings or spend".into()),
        };
        let ws = match scope {
            "app" => None,
            "ws" => Some(self.window_ws(ws_id)?),
            _ => return Err("scope is ws or app".into()),
        };
        self.set_phone_switch(by, kind, ws.as_deref(), on)
    }

    /// The workspace a window switch op names: a v1 workspace id (All permissions turns a
    /// switch on in each open workspace), or "" for the window's own.
    pub fn window_ws(&self, ws_id: &str) -> Result<String, String> {
        if ws_id.is_empty() {
            return Ok(self.workspace());
        }
        self.v1_ws(ws_id).map(|w| w.path).ok_or_else(|| format!("no open workspace {ws_id}"))
    }

    /// An audit line in the workspace's log, or (app-wide) in the app's own hash-chained log.
    fn settings_audit(&self, ws: Option<&str>, line: &str) {
        match ws {
            Some(w) => self.audit(w, line),
            None => self.app_audit(line),
        }
    }

    /// `settings_changed` to `"*"` read clients (api/v1_events.rs sends a workspace-less v1
    /// event to them only). Emitted by the window's own functions, so a change made in the
    /// window and one made from a phone send the same event.
    pub(crate) fn settings_changed(&self, ws: Option<&str>, op: &str, target: &str) {
        let ws = ws.map_or_else(|| "*".to_string(), orch_key);
        self.hub.broadcast(json!({"kind": "v1", "event": "settings_changed", "op": op, "ws": ws, "target": target}));
    }

    /// A thread of workspace `ws` (by path) that `thread_model` may change: never the
    /// orchestrator (its model and backend are app-wide: window only).
    fn thread_of(&self, ws: &str, target: &str) -> Result<ThreadRow, Err1> {
        if target.is_empty() || target.starts_with(ORCHESTRATOR) {
            return Err(window_only("the orchestrator's model and backend (app-wide)"));
        }
        let st = self.store.lock().unwrap();
        st.get(target).filter(|r| same_path(&r.workspace, ws)).cloned().ok_or_else(|| err(404, "not_found", format!("no thread {target} in this workspace")))
    }

    /// The op's current fields as a JSON object (an absent field is null). For a schedule
    /// or line that doesn't exist yet (adding), every field is null.
    pub fn settings_fields(&self, op: &Op, ws: Option<&str>, target: &str) -> Result<Value, Err1> {
        if op.target.is_none() && !target.is_empty() {
            return Err(bad(format!("{} takes no target", op.op)));
        }
        let w = ws.unwrap_or("");
        let notes = || self.store.lock().unwrap().notes(w).cloned().unwrap_or_default();
        Ok(match op.op {
            "busy" => {
                let st = self.store.lock().unwrap();
                json!({"on": st.busy_on, "until": if st.busy_on { st.busy_until.max(0.0) as u64 } else { 0 }})
            }
            "digests" => {
                let n = notes();
                json!({"times": crate::digest::effective_times(n.digest_set, &n.digest_times)})
            }
            "notify" => {
                let n = notes();
                let events = if n.notify_set { n.notify_events.clone() } else { crate::notify::EVENTS.iter().map(|(e, _)| e.to_string()).collect() };
                json!({"events": events, "phone": n.notify_phone})
            }
            "schedule" => {
                if target.is_empty() {
                    json!({})
                } else {
                    let n = notes();
                    let s = n.schedules.iter().find(|s| s.id == target).ok_or_else(|| err(404, "not_found", format!("no schedule {target}")))?;
                    json!({"time": s.time, "days": days_text(&s.days), "message": s.message, "thread": s.thread, "enabled": s.enabled})
                }
            }
            "lesson_scope" => {
                let n = notes();
                json!({"scope": if n.lesson_scope.is_empty() { "type" } else { n.lesson_scope.as_str() }})
            }
            "thread_model" => {
                let r = self.thread_of(w, target)?;
                json!({"backend": r.backend, "model": r.model, "effort": r.effort})
            }
            "budget" => {
                let n = notes();
                json!({"day": cents(n.budget_day), "week": cents(n.budget_week)})
            }
            "capacity" => {
                let n = notes();
                json!({"five_hour": percent(n.gates.five_hour), "week": percent(n.gates.week), "week_stop": percent(n.gates.week_stop),
                    "share": percent(n.gates.share), "fallback": n.paid_api_fallback, "cap": cents(n.paid_api_cap_usd)})
            }
            "mix" => json!({"value": self.mix_in(w)}),
            "line" => {
                if !crate::lines::valid_id(target) {
                    return Err(bad("a line id is 1-32 letters, digits, - or _"));
                }
                match notes().lines.iter().find(|l| l.id == target) {
                    Some(l) => json!({"name": l.name, "status": l.status, "weekly_budget": cents(l.weekly_budget_usd),
                        "kill_criteria": l.kill_criteria, "start": l.start, "end": l.end}),
                    None => json!({}),
                }
            }
            other => match sv::user_key(op) {
                Some(k) => {
                    let s = self.settings();
                    json!({"value": match k {
                        "orch_effort" => json!(s.orch_effort),
                        "thread_effort" => json!(s.thread_effort),
                        "auto_handoff_at" => json!(s.auto_handoff_at),
                        "check_updates" => json!(s.check_updates),
                        "theme" => json!(s.theme),
                        _ => return Err(window_only(other)),
                    }})
                }
                None => return Err(err(404, "not_found", format!("no setting {other}"))),
            },
        })
    }

    /// `GET /settings/v1` (`ws` None: the app-wide ops) and `GET /workspaces/{ws}/settings/v1`:
    /// each op's `{op, kind, target?, fields, fields_hash}`, one entry per schedule, line
    /// and thread for the targeted ops, and the switches that gate them.
    pub fn settings_v1_view(&self, ws: Option<&V1Ws>) -> Value {
        let path = ws.map(|w| w.path.as_str());
        let business = path.is_some_and(|p| self.is_business(p));
        let mut out = vec![];
        for op in sv::SETTINGS_V1 {
            if (op.at == Where::App) != ws.is_none() || (business_only(op.op) && !business) {
                continue;
            }
            let targets: Vec<String> = match op.op {
                "schedule" => self.store.lock().unwrap().notes(path.unwrap_or("")).map(|n| n.schedules.iter().map(|s| s.id.clone()).collect()).unwrap_or_default(),
                "line" => self.store.lock().unwrap().notes(path.unwrap_or("")).map(|n| n.lines.iter().map(|l| l.id.clone()).collect()).unwrap_or_default(),
                "thread_model" => self.thread_names_here(path.unwrap_or("")),
                _ => vec![String::new()],
            };
            for t in targets {
                let Ok(fields) = self.settings_fields(op, path, &t) else { continue };
                let Ok(hash) = sv::fields_hash(op, &fields) else { continue };
                let mut e = json!({"op": op.op, "kind": op.kind.name(), "fields": fields, "fields_hash": hash});
                if op.target.is_some() {
                    e["target"] = json!(t);
                }
                out.push(e);
            }
        }
        let empty: Vec<Value> = sv::SETTINGS_V1.iter().filter(|o| o.op == "schedule" || o.op == "line").map(|o| json!({"op": o.op, "fields_hash": sv::fields_hash(o, &json!({})).unwrap_or_default()})).collect();
        json!({
            "ops": out,
            "switches": {"settings": self.phone_switch_on(Kind::Setting, path), "spend": self.phone_switch_on(Kind::Spend, path)},
            // The old hash of a schedule or line being added (every field absent).
            "absent": empty,
        })
    }

    /// Make the change through the window's own function (after the signature, the switch,
    /// the scopes and the old hash were checked and the nonce used up), then audit it.
    /// `fields` holds every field of the op (only a schedule's removal sends none).
    pub fn settings_apply(self: &Arc<Self>, by: &By, origin: Origin, op: &Op, ws: Option<&str>, target: &str, fields: &Value) -> Result<(), Err1> {
        let f = fields.as_object().cloned().unwrap_or_default();
        let removal = op.op == "schedule" && sv::all_absent(fields);
        if !removal {
            if let Some((n, _)) = op.fields.iter().find(|(n, _)| f.get(*n).is_none_or(Value::is_null)) {
                return Err(bad(format!("{} needs every field: {n} is missing", op.op)));
            }
        }
        let s = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let u = |k: &str| f.get(k).and_then(Value::as_u64).unwrap_or(0);
        let b = |k: &str| f.get(k).and_then(Value::as_bool).unwrap_or(false);
        let list = |k: &str| -> Vec<String> { f.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default() };
        let w = ws.unwrap_or("");
        let r: Result<(), String> = match op.op {
            "busy" => {
                let (on, until) = (b("on"), u("until") as f64);
                let t = now();
                if on && until > 0.0 && until <= t {
                    return Err(bad("until is in the past"));
                }
                let minutes = if on && until > 0.0 { (until - t) / 60.0 } else { 0.0 };
                if minutes > 24.0 * 60.0 {
                    return Err(bad("busy mode lasts at most 24 hours (or until it's turned off: until 0)"));
                }
                let text = self.set_busy(on, minutes, "user");
                self.hub.broadcast(json!({"kind": "toast", "text": text}));
                Ok(())
            }
            "digests" => self.set_digests_in(w, list("times")),
            "notify" => self.set_notify_in(w, list("events"), &s("phone")),
            "schedule" => {
                let o = Some(&origin);
                if removal {
                    self.schedule_user_in(w, "delete", target, "", "", "", "", false, o)
                } else {
                    self.schedule_user_in(w, "save", target, &s("time"), &s("days"), &s("message"), &s("thread"), b("enabled"), o)
                }
            }
            "lesson_scope" => self.set_lesson_scope_in(w, &s("scope")),
            "thread_model" => {
                self.thread_of(w, target)?;
                let (backend, model, effort) = (s("backend"), s("model"), s("effort"));
                // Design clarification (0.7.3): cloud backends only, a checked model id.
                crate::config::check_cloud_backend(&backend).map_err(bad)?;
                super::setreq_app::check_model_id(&model).map_err(bad)?;
                self.configure_thread(target, Some(&backend), Some(&model), Some(&effort))
            }
            "budget" => self.set_budget_in(w, u("day") as f64 / 100.0, u("week") as f64 / 100.0),
            "capacity" => {
                let p = |k: &str| u(k) as f64 / 100.0;
                let gates = crate::capacity::Gates { five_hour: p("five_hour"), week: p("week"), week_stop: p("week_stop"), share: p("share") };
                self.set_capacity_settings_in(w, gates, b("fallback"), u("cap") as f64 / 100.0)
            }
            "mix" => {
                let v = u("value");
                if v > 10 {
                    return Err(bad("the mix is 0 (all plan) to 10 (all API)"));
                }
                self.set_mix_in(w, v as u8);
                Ok(())
            }
            "line" => {
                // The playbook is a path: never a field; an edit keeps it.
                let playbook = self.store.lock().unwrap().notes(w).and_then(|n| n.lines.iter().find(|l| l.id == target).map(|l| l.playbook.clone())).unwrap_or_default();
                let v = json!({"id": target, "name": s("name"), "status": s("status"), "playbook": playbook, "weekly_budget_usd": u("weekly_budget") as f64 / 100.0,
                    "kill_criteria": s("kill_criteria"), "start": s("start"), "end": s("end")});
                self.line_user_in(w, "save", &v)
            }
            other => match sv::user_key(op) {
                Some(k) => {
                    let v = f.get("value").cloned().unwrap_or(Value::Null);
                    if k == "theme" && !["dark", "light", "system"].contains(&s("value").as_str()) {
                        return Err(bad("theme is dark, light or system"));
                    }
                    let mut patch = serde_json::Map::new();
                    patch.insert(k.to_string(), v);
                    self.update_settings(&Value::Object(patch))
                }
                None => return Err(err(404, "not_found", format!("no setting {other}"))),
            },
        };
        r.map_err(bad)?;
        let t = if target.is_empty() { String::new() } else { format!(" {target}") };
        self.settings_audit(ws, &format!("SETTING {}{t} {}", op.op, by.words()));
        Ok(())
    }
}
