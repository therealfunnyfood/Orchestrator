//! The 0.7.3 routes (docs/api-design.md "0.7.3: settings, spend and budget from the
//! phone"): the settings views, a change signed as `setting` or `spend`, an agent's
//! setting request answered as `setreq`, and the app-wide switches off.
//!
//! Check order (§1.6): the op and its kind (`pick`), the grant (`settings` / `spend`,
//! on `"*"` for an app-wide op; `chat` too for a schedule), the op's own switch (never the
//! decisions switch), the body, the signature over the string rebuilt from the typed
//! fields (`fields_hash`), the current hash (`409 stale_view`), and only then is the nonce
//! used up and the change made through the window's own function.

use super::auth::ct_eq;
use super::routes::Scope;
use super::settings_v1::{self as sv, Kind, Op, Where};
use super::v1::{err, need, ok, Ctx, Err1, R1};
use super::v1_intents::ICtx;
use crate::app::{stale_view as stale, SettingsOrigin, V1Ws};
use serde::Deserialize;
use serde_json::{json, Value};

fn scope_of(k: Kind) -> Scope {
    match k {
        Kind::Setting => Scope::Settings,
        Kind::Spend => Scope::Spend,
    }
}

/// The op's own switch: the workspace's, or (`ws` None) the app-wide one.
fn switch_on(c: &ICtx, kind: Kind, ws: Option<&V1Ws>) -> Result<(), Err1> {
    if c.app.phone_switch_on(kind, ws.map(|w| w.path.as_str())) {
        return Ok(());
    }
    let place = if ws.is_some() { "this workspace" } else { "app-wide settings" };
    Err(match kind {
        Kind::Setting => err(403, "settings_off", format!("settings changes from phones are off for {place} (turn them on in the window: Settings → Phone)")),
        Kind::Spend => err(403, "spend_off", format!("spending changes from phones are off for {place} (turn them on in the window: Settings → Phone)")),
    })
}

fn hash(op: &Op, fields: &Value) -> Result<String, Err1> {
    sv::fields_hash(op, fields).map_err(|e| err(400, "bad_request", e))
}

/// A body's `fields` without the router's `tainted` list (api/taint.rs marks every object
/// of a v1 body, so the views' `fields` carry one): it's never a field, so a phone that
/// sends back the object it was shown is read as if it hadn't.
fn untainted(mut fields: Value) -> Value {
    if let Value::Object(m) = &mut fields {
        if m.get("tainted").is_some_and(Value::is_array) {
            m.remove("tainted");
        }
    }
    fields
}

/// `GET /settings/v1` (read on `"*"`): the app-wide ops.
pub fn view_app(c: &Ctx) -> R1 {
    need(&c.authed.client, "*", Scope::Read)?;
    ok(c.app.settings_v1_view(None))
}

/// `GET /workspaces/{ws}/settings/v1`: the workspace's ops.
pub fn view_ws(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    ok(c.app.settings_v1_view(Some(&w)))
}

/// `GET /workspaces/{ws}/setting-requests`: the agents' waiting requests, each with the
/// op, fields and hashes a phone signs to answer it (or `window_only`).
pub fn requests(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    ok(json!({"requests": c.app.setreq_v1_list(&w.path)}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhoneAllBody {
    #[serde(default)]
    settings: Option<bool>,
    #[serde(default)]
    spend: Option<bool>,
}

/// `PUT /phone` (stop on `"*"`): the app-wide settings and spending switches, off only.
pub fn phone_all(c: &Ctx) -> R1 {
    need(&c.authed.client, "*", Scope::Stop)?;
    let b: PhoneAllBody = c.body_as()?;
    phone_switches_off(c, None, b.settings, b.spend)?;
    ok(json!({"ok": true, "settings": b.settings, "spend": b.spend}))
}

/// Turn the settings and spending switches off (`ws` None: the app-wide pair). Turning one
/// on is the window's (`403 window_only`).
pub fn phone_switches_off(c: &Ctx, ws: Option<&V1Ws>, settings: Option<bool>, spend: Option<bool>) -> Result<(), Err1> {
    if settings == Some(true) || spend == Some(true) {
        return Err(err(403, "window_only", "settings and spending changes from phones are turned on in the window only"));
    }
    let by = c.by();
    for (kind, v) in [(Kind::Setting, settings), (Kind::Spend, spend)] {
        if v == Some(false) {
            c.app.set_phone_switch(&by, kind, ws.map(|w| w.path.as_str()), false).map_err(|e| err(409, "bad_request", e))?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeBody {
    #[serde(default)]
    target: String,
    #[serde(default)]
    fields: Value,
    /// The `fields_hash` the phone loaded (the current one, or `409 stale_view`).
    old_hash: String,
}

/// `PUT /settings/{op}` (app-wide ops) and `PUT /workspaces/{ws}/settings/{op}`.
pub fn change(c: &ICtx, app_wide: bool) -> R1 {
    let name = c.p("op");
    let op = sv::find(name).filter(|o| (o.at == Where::App) == app_wide).ok_or_else(|| {
        err(404, "not_found", format!("no {} setting {name} (GET {}settings/v1 lists them)", if app_wide { "app-wide" } else { "workspace" }, if app_wide { "/" } else { "/workspaces/{ws}/" }))
    })?;
    // The op picks the kind: a spend op signed as `setting` (or the reverse) is refused.
    c.pick(op.kind.name())?;
    let scope = scope_of(op.kind);
    let w = if app_wide {
        need(c.client, "*", scope)?;
        None
    } else {
        // The decisions switch never gates a settings change: its own switch does.
        let w = c.ws(scope, false)?;
        if crate::app::settings_business_only(op.op) && !c.app.is_business(&w.path) {
            return Err(err(404, "not_found", format!("{} is for business workspaces", op.op)));
        }
        if op.op == "schedule" {
            // A schedule's message is later sent to a thread: it reaches chat.
            need(c.client, &w.id, Scope::Chat)?;
        }
        Some(w)
    };
    switch_on(c, op.kind, w.as_ref())?;
    let mut b: ChangeBody = c.body_as()?;
    b.fields = untainted(b.fields);
    if op.target.is_none() && !b.target.is_empty() {
        return Err(err(400, "bad_request", format!("{} takes no target", op.op)));
    }
    let new = hash(op, &b.fields)?;
    let ws_field = w.as_ref().map_or("*", |w| w.id.as_str());
    let g = c.verify(Some(ws_field), sv::change_parts(op.op, &b.target, &b.old_hash, &new))?;
    let path = w.as_ref().map(|w| w.path.as_str());
    let cur = hash(op, &c.app.settings_fields(op, path, &b.target)?)?;
    if !ct_eq(cur.as_bytes(), b.old_hash.as_bytes()) {
        return Err(stale(op.op));
    }
    if op.op == "schedule" && b.target.is_empty() && sv::all_absent(&b.fields) {
        return Err(err(400, "bad_request", "removing a schedule needs its id as target"));
    }
    let by = c.consume(&g)?;
    c.app.settings_apply(&by, SettingsOrigin { fp: &c.client.fingerprint, name: &c.client.name }, op, path, &b.target, &b.fields)?;
    ok(json!({"ok": true, "op": op.op, "target": b.target}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    decision: String,
    #[serde(default)]
    fields: Value,
    /// The request's `old_hash` the phone loaded (the current one, or `409 stale_view`).
    old_hash: String,
}

/// `POST /workspaces/{ws}/setting-requests/{id}/answer`: approve or reject an agent's
/// setting request. The op and the target come from the stored request, never the body;
/// the scope is the op's own (on `"*"`, with the app-wide switch, for an app-wide op), and
/// the string always signs the route's workspace.
pub fn answer(c: &ICtx) -> R1 {
    let id = c.p("ws");
    let w = c.app.v1_ws(id).filter(|_| c.client.sees(id)).ok_or_else(|| err(404, "no_workspace", "no workspace with that id in this client's grants"))?;
    let r = c.app.setreq_v1(&w.path, c.p("id"))?;
    let op = r.op;
    let scope = scope_of(op.kind);
    let app_wide = op.at == Where::App;
    need(c.client, if app_wide { "*" } else { &w.id }, scope)?;
    if op.op == "schedule" {
        need(c.client, &w.id, Scope::Chat)?;
    }
    switch_on(c, op.kind, if app_wide { None } else { Some(&w) })?;
    let mut b: AnswerBody = c.body_as()?;
    b.fields = untainted(b.fields);
    if b.decision != "approve" && b.decision != "reject" {
        return Err(err(400, "bad_request", "decision is approve or reject"));
    }
    let new = hash(op, &b.fields)?;
    let g = c.verify(Some(&w.id), sv::setreq_parts(&r.id, op.op, &r.target, &b.old_hash, &new, &b.decision))?;
    let (want_old, want_new) = (hash(op, &r.old)?, hash(op, &r.new)?);
    if !r.fresh || !ct_eq(want_old.as_bytes(), b.old_hash.as_bytes()) || !ct_eq(want_new.as_bytes(), new.as_bytes()) {
        return Err(stale("the setting or the request"));
    }
    let by = c.consume(&g)?;
    c.app.setreq_v1_answer(&w.path, &r, &by, b.decision == "approve")?;
    ok(json!({"ok": true, "id": r.id, "decision": b.decision}))
}
