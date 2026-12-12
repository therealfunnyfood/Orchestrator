//! v1 clients on the App: pairing (window only), revoke, the startup check of enrolment
//! records, and the workspace ids clients are granted (design §1.1–1.3, §1.8).

use super::*;
use crate::api::clients::{self, Client, CHALLENGE_TTL_S};
use std::collections::BTreeMap;

/// The pairing in progress (memory only; one at a time). The challenge is never stored,
/// logged or sent on the hub: it reaches the pairing view only by `evaluate_script` (B3).
pub struct Pairing {
    pub name: String,
    pub kind: String,
    pub challenge: String,
    pub expires: i64,
    pub checked: Option<clients::Checked>,
    /// Replace (§1.3 step 7): the live phone client this pairing replaces, picked at the
    /// start and checked again at Allow.
    pub replaces: Option<String>,
    /// A QR pairing (§1.3.1): the challenge is never in the webview, the bundle comes on
    /// `POST /api/v1/pairing` only, and every enrolment needs the native Allow.
    pub qr: bool,
    /// Tells this pairing from the next one (the QR window's callbacks carry it).
    pub id: u64,
}

/// How a QR pairing ended, kept `QR_ENDED_KEEP_S` for the companion's resends (§1.3.1).
/// The challenge is kept only to verify a resend of the held bundle; the QR window is
/// closed, and nothing else reads it.
pub struct QrEnded {
    /// The ended pairing's id (the wipe timer checks it's still this end).
    id: u64,
    challenge: String,
    held: clients::Checked,
    state: &'static str,
    client: Option<String>,
    at: i64,
}

/// QR pairing's memory besides the live pairing: the last end, the offers made (at most
/// `QR_OFFERS` in `QR_OFFER_WINDOW_S`), and bundles that didn't verify (the heads-up).
#[derive(Default)]
pub struct QrState {
    ended: Option<QrEnded>,
    offers: std::collections::VecDeque<i64>,
    failures: std::collections::VecDeque<i64>,
    headsup_at: Option<i64>,
}

/// What `POST /api/v1/pairing` answers (§1.3.1).
#[derive(Debug, PartialEq)]
pub enum PairAnswer {
    /// The first valid bundle: held, waiting for the user's Allow.
    Held,
    /// A resend of the held bundle: the pairing's state, and the client id once enrolled.
    State(&'static str, Option<String>),
    /// A second device's valid bundle: the offer burned.
    Contested,
    /// Anything else: the one uniform `410`.
    Gone,
}

impl QrState {
    /// Tests: forget the offers made (the 5-in-10-minutes cap).
    #[cfg(test)]
    pub fn offers_clear_for_test(&mut self) {
        self.offers.clear();
    }
}

pub const QR_OFFERS: usize = 5;
pub const QR_OFFER_WINDOW_S: i64 = 600;
/// An end state is kept this long after it's reached, then `410`.
pub const QR_ENDED_KEEP_S: i64 = 60;
/// Bundles that parse but don't verify: this many in `QR_FAIL_WINDOW_S` raise a heads-up,
/// at most once an hour.
pub const QR_FAIL_HEADSUP: usize = 50;
pub const QR_FAIL_WINDOW_S: i64 = 600;
/// Pop checks that may run at once, and how long a request waits for a slot (then `503`).
pub const QR_SLOTS: usize = 2;
pub const QR_SLOT_WAIT_MS: u64 = 2000;

/// The v1 API's memory: the request guard, the pairing, when suspect heads-ups were raised.
pub struct V1 {
    pub guard: crate::api::auth::Guard,
    pub pairing: Mutex<Option<Pairing>>,
    /// The second the app started: v1 nonces are in memory only, so a signed request's ts
    /// must always be later (§1.7).
    pub started_s: i64,
    headsups: Mutex<HashMap<String, f64>>,
    /// Each client's last turn ids and the thread they went to (dedup, §4).
    pub turns: Mutex<HashMap<String, std::collections::VecDeque<(String, String)>>>,
    /// When each rate-limited action last ran (`<action>:<workspace>`).
    once: Mutex<HashMap<String, f64>>,
    /// Open event streams per client id (S4).
    pub streams: Mutex<HashMap<String, usize>>,
    /// Uploads, daily upload bytes and media ETags (0.7.2b media).
    pub media: crate::api::v1_media::Media,
    /// QR pairing (§1.3.1): its end state, offers and failures; the pop-check slots.
    pub qr: Arc<Mutex<QrState>>,
    pub qr_slots: tokio::sync::Semaphore,
    /// Held for a whole QR start (pairing and window): one start at a time, so two quick
    /// starts can't open two windows at once (rereview-073b-q LOW 1).
    qr_start: Mutex<()>,
    /// Held for a whole Edit access change (client_grants_app.rs): its state write and its
    /// record land together, in order.
    pub(super) grants_edit: Mutex<()>,
    /// Pop checks the route ran (tests: the work doesn't depend on what's live).
    #[cfg(test)]
    pub qr_checks: std::sync::atomic::AtomicUsize,
    /// What reached the pairing view (tests scan it for the challenge).
    #[cfg(test)]
    pub view_log: Mutex<Vec<Value>>,
}

impl Default for V1 {
    fn default() -> V1 {
        V1 {
            guard: Default::default(),
            pairing: Mutex::new(None),
            started_s: now() as i64 - if cfg!(test) { 5 } else { 0 },
            headsups: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
            once: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            media: Default::default(),
            qr: Arc::new(Mutex::new(QrState::default())),
            qr_slots: tokio::sync::Semaphore::new(QR_SLOTS),
            qr_start: Mutex::new(()),
            grants_edit: Mutex::new(()),
            #[cfg(test)]
            qr_checks: Default::default(),
            #[cfg(test)]
            view_log: Mutex::new(vec![]),
        }
    }
}

/// Event streams one client may hold open, and all clients together (S4).
pub const STREAMS_PER_CLIENT: usize = 4;
pub const STREAMS_TOTAL: usize = 32;

impl V1 {
    /// May `what` run now? At most once per `secs`; otherwise the seconds to wait.
    pub fn once_per(&self, what: &str, secs: f64) -> Result<(), u64> {
        let mut m = self.once.lock().unwrap();
        let t = now();
        if let Some(last) = m.get(what) {
            if t - last < secs {
                return Err((secs - (t - last)).ceil().max(1.0) as u64);
            }
        }
        m.insert(what.to_string(), t);
        Ok(())
    }

    /// Take a stream slot for client `id`, or false if it (or everyone) has too many.
    pub fn stream_open(&self, id: &str) -> bool {
        let mut m = self.streams.lock().unwrap();
        let total: usize = m.values().sum();
        let mine = m.get(id).copied().unwrap_or(0);
        if total >= STREAMS_TOTAL || mine >= STREAMS_PER_CLIENT {
            return false;
        }
        m.insert(id.to_string(), mine + 1);
        true
    }

    pub fn stream_close(&self, id: &str) {
        let mut m = self.streams.lock().unwrap();
        if let Some(n) = m.get_mut(id) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(id);
            }
        }
    }
}

/// The app's own records in the app audit log: what follows `<stamp>  *: ` on each line,
/// without its `  #<hash>`. A line is a record only by its structure (B3, §1.8).
fn app_records(log: &str) -> Vec<&str> {
    log.lines().filter_map(|l| {
        let (body, h) = l.rsplit_once("  #")?;
        if h.len() != 16 || body.len() < 21 || !body.is_char_boundary(19) {
            return None;
        }
        let (stamp, rest) = body.split_at(19);
        let stamp_ok = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").is_ok();
        rest.strip_prefix("  *: ").filter(|_| stamp_ok)
    }).collect()
}

/// The audit line recording a client's "chat by intent only" flag (at pairing, and at each
/// change in the window).
fn chat_intent_line(id: &str, on: bool) -> String {
    format!("CLIENT_CHAT_INTENT {id} {} by=user", if on { "on" } else { "off" })
}

/// The record the startup migration writes for a phone paired before 0.7.2b.
fn chat_intent_migrated_line(id: &str) -> String {
    format!("CLIENT_CHAT_INTENT {id} on by=migration")
}

/// The flag as the last `CLIENT_CHAT_INTENT` record for `id` sets it, if any.
fn chat_intent_record(records: &[&str], id: &str) -> Option<bool> {
    records.iter().rev().find_map(|r| {
        if *r == chat_intent_line(id, true) || *r == chat_intent_migrated_line(id) {
            Some(true)
        } else if *r == chat_intent_line(id, false) {
            Some(false)
        } else {
            None
        }
    })
}

/// A client "chat by intent only" defaults on for: a phone (companion app), or any client
/// holding a sign_key (it can sign a chat intent, so the flag costs it nothing).
fn phone_like(c: &Client) -> bool {
    c.kind == "phone" || c.sign_key.is_some()
}

/// The grants an enrolment record names (its last `grants=` field).
fn record_grants(r: &str) -> Option<BTreeMap<String, Vec<String>>> {
    let (_, g) = r.rsplit_once(" grants=")?;
    serde_json::from_str(g).ok()
}

/// The last record binding client `id` to its keys and grants: its `CLIENT_ENROLLED` or a
/// later `CLIENT_GRANTS` (Edit access).
fn last_binding<'a>(records: &[&'a str], id: &str) -> Option<&'a str> {
    let (e, g) = (format!("CLIENT_ENROLLED {id} "), format!("CLIENT_GRANTS {id} "));
    records.iter().rev().find(|r| r.starts_with(&e) || r.starts_with(&g)).copied()
}

/// A workspace as v1 names it: `{id, path, name, kind}`.
#[derive(Clone, Debug)]
pub struct V1Ws {
    pub id: String,
    pub path: String,
    pub name: String,
    pub kind: String,
}

/// The pairing line `orch-pair:v1:<install_id>:<challenge>` (§1.3 step 2, §1.3.1): what the
/// pairing view shows for paste, and what the QR window encodes.
fn pairing_line(install: &str, challenge: &str) -> String {
    format!("orch-pair:v1:{install}:{challenge}")
}

/// A Replace target: a live, verified, not revoked v1 client of kind `phone`; its id and name.
fn replace_target(clients: &[Client], id: &str) -> Result<(String, String), String> {
    clients.iter()
        .find(|c| c.id == id && c.kind == "phone" && c.revoked_at.is_none() && !c.unverified)
        .map(|c| (c.id.clone(), c.name.clone()))
        .ok_or_else(|| "Replace needs a paired phone that isn't revoked: pick it again, or Add another".into())
}

/// The native Allow dialog's words for a scope in `clients::NATIVE_ALLOW_SCOPES`.
fn power_wording(scope: &str) -> Option<&'static str> {
    match scope {
        "decide" => Some("approve, reject and resume things"),
        "settings" => Some("change settings"),
        "spend" => Some("spend"),
        _ => None,
    }
}

/// What the client may do for the user (decide, settings, spend), per workspace, for the
/// native Allow dialog: one sentence per set of those powers, naming only the powers granted
/// ("It can approve, reject and resume things in: Work. It can change settings and spend in:
/// Home."). Empty when it gets none of them.
fn acts_for_user(grants: &BTreeMap<String, Vec<String>>, ws_name: impl Fn(&String) -> String) -> String {
    let mut groups: BTreeMap<Vec<&str>, Vec<String>> = BTreeMap::new();
    for (w, s) in grants {
        // Every scope that opens the dialog is named: by its wording, or (a scope added
        // without one, which a test refuses) by its own name, never left out.
        let powers: Vec<&str> = clients::NATIVE_ALLOW_SCOPES.iter().filter(|k| s.iter().any(|x| x == *k)).map(|k| power_wording(k).unwrap_or(k)).collect();
        if !powers.is_empty() {
            groups.entry(powers).or_default().push(ws_name(w));
        }
    }
    groups.into_iter().map(|(powers, mut wss)| {
        wss.sort();
        let what = match powers.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => powers.join(""),
        };
        format!("It can {what} in: {}.", wss.join(", "))
    }).collect::<Vec<_>>().join(" ")
}

/// The pairing waiting for Allow, if it's live and its checked bundle has this fingerprint.
fn pending_for<'a>(p: &'a Option<Pairing>, fingerprint: &str) -> Result<&'a Pairing, String> {
    p.as_ref()
        .filter(|x| now() as i64 <= x.expires && x.checked.as_ref().is_some_and(|c| crate::api::auth::ct_eq(c.fingerprint.as_bytes(), fingerprint.as_bytes())))
        .ok_or_else(|| "nothing to allow: paste the bundle again".into())
}

impl App {
    fn app_audit_log(&self) -> std::path::PathBuf {
        self.paths.data_dir.join("queue").join("audit.log")
    }

    /// A line in the app's own hash-chained audit log (the data folder's queue/audit.log).
    pub(crate) fn app_audit(&self, line: &str) {
        let line = crate::vault::redact(line);
        let mut st = self.store.lock().unwrap();
        let tip = crate::queue::audit_append(&self.paths.data_dir.to_string_lossy(), &st.app_audit_tip, &format!("*: {line}"));
        st.app_audit_tip = tip;
        st.save();
    }

    /// At startup: a client with no matching CLIENT_ENROLLED line in the app audit log was
    /// added outside the app (state.json edited while it was closed, §1.8). Flag it; it's
    /// refused until paired again.
    pub(crate) fn clients_verify(&self) {
        let log = std::fs::read_to_string(self.app_audit_log()).unwrap_or_default();
        let records = app_records(&log);
        let mut st = self.store.lock().unwrap();
        let mut flagged = vec![];
        let mut migrated = vec![];
        let mut changed = false;
        for c in st.clients.iter_mut() {
            // The record must be the line itself, not text inside another line (an agent
            // can put words in a setting request's reason), and bind the grants.
            // The last record for this id wins (its pairing, or a later Edit access), so a
            // grant the window took away can't come back by editing state.json.
            let enrolled = last_binding(&records, &c.id).is_some_and(|r| {
                [c.enrolled_line(), c.grants_line()].iter().any(|l| r.starts_with(&format!("{l} "))) && record_grants(r).is_some_and(|g| g == c.grants)
            });
            c.unverified = !enrolled;
            // A revoke survives restarts, whatever state.json says now.
            let revoked = records.iter().any(|r| r.starts_with(&format!("CLIENT_REVOKED {} ", c.id)));
            if revoked && c.revoked_at.is_none() {
                c.revoked_at = Some(now() as i64);
                changed = true;
            }
            // "Chat by intent only": the last window change (or the pairing's) wins over
            // whatever state.json says now.
            match chat_intent_record(&records, &c.id) {
                Some(on) => {
                    if c.chat_intent_only != on {
                        c.chat_intent_only = on;
                        changed = true;
                    }
                }
                // Paired before 0.7.2b (no record, and state.json had no flag, so it read
                // as off): a phone gets the flag on once, with a record (review-072s2a
                // MED 3). The user can turn it off in the window as for any client.
                None if phone_like(c) && c.revoked_at.is_none() => {
                    c.chat_intent_only = true;
                    changed = true;
                    migrated.push(c.id.clone());
                }
                None => {}
            }
            if c.unverified && c.revoked_at.is_none() {
                flagged.push(c.name.clone());
            }
        }
        if changed {
            st.save();
        }
        drop(st);
        for id in migrated {
            self.app_audit(&chat_intent_migrated_line(&id));
            crate::config::log_line(&self.paths.data_dir, &format!("client {id}: paired before 0.7.2b; \"chat by phone signature only\" turned on (it can be turned off in Settings -> Clients)"));
        }
        for name in flagged {
            self.hub.broadcast(json!({"kind": "toast", "text": format!("API client \"{name}\" has no enrolment record and is refused: pair it again in Settings → Clients")}));
        }
    }

    /// Every workspace v1 can name, by its id (`orchestrator-…`).
    pub fn v1_workspaces(&self) -> Vec<V1Ws> {
        let st = self.store.lock().unwrap();
        let mut seen = std::collections::BTreeSet::new();
        let mut out = vec![];
        for o in st.orchestrators.values() {
            if o.workspace.is_empty() || !seen.insert(orch_key(&o.workspace)) {
                continue;
            }
            out.push(V1Ws {
                id: orch_key(&o.workspace),
                path: o.workspace.clone(),
                name: Path::new(&o.workspace).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                kind: st.projects.get(&o.workspace).map(|n| n.kind.clone()).filter(|k| !k.is_empty()).unwrap_or_else(|| "dev".into()),
            });
        }
        out
    }

    pub fn v1_ws(&self, id: &str) -> Option<V1Ws> {
        self.v1_workspaces().into_iter().find(|w| w.id == id)
    }

    /// The Clients pane: every client (no keys), and the workspaces scopes can be ticked for.
    pub fn clients_json(&self) -> Value {
        let clients: Vec<Value> = self.store.lock().unwrap().clients.iter().map(|c| {
            let mut v = c.public_json();
            v["replaces"] = json!(c.replaces);
            v
        }).collect();
        // Each workspace's phone switches, for All permissions' confirm (what it turns on).
        let wss: Vec<Value> = self.v1_workspaces().into_iter().map(|w| {
            let st = self.store.lock().unwrap();
            let n = st.notes(&w.path);
            let on = |f: fn(&crate::store::ProjectNotes) -> bool| n.is_some_and(f);
            json!({"id": w.id, "name": w.name, "kind": w.kind, "phone_decide": on(|n| n.phone_decide), "phone_decide_pipelines": on(super::v1_intents_app::decide_pipelines), "phone_settings": on(|n| n.phone_settings), "phone_spend": on(|n| n.phone_spend)})
        }).collect();
        let (settings_all, spend_all) = {
            let st = self.store.lock().unwrap();
            (st.phone_settings_all, st.phone_spend_all)
        };
        let ids: Vec<String> = wss.iter().filter_map(|w| w["id"].as_str().map(str::to_string)).collect();
        let all = json!({"phone": clients::all_grants(&ids, true), "pc": clients::all_grants(&ids, false)});
        json!({"clients": clients, "workspaces": wss, "scopes": clients::SCOPES, "all_grants": all, "phone_settings_all": settings_all, "phone_spend_all": spend_all})
    }

    /// Start a pairing (window only): a name, a kind, an optional Replace target. A new start
    /// replaces any pairing in progress (one at a time, N7). Returns the install id, the
    /// challenge, the expiry and the pairing's id.
    fn start_pairing(&self, name: &str, kind: &str, replaces: Option<&str>, qr: bool) -> Result<(String, String, i64, u64), String> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).collect();
        let name = crate::vault::redact_clip(&name, crate::vault::Shape::AsIs, crate::vault::Cut::Chars(60)).0;
        if name.is_empty() {
            return Err("type a name for the client".into());
        }
        if kind != "pc" && kind != "phone" {
            return Err("pick Program on this PC or Phone (companion app)".into());
        }
        if qr && kind != "phone" {
            return Err("QR pairing is for phones: pair a program on this PC by paste".into());
        }
        let replaces = match replaces {
            Some(_) if kind != "phone" => return Err("Replace is for a phone (companion app)".into()),
            Some(id) => Some(replace_target(&self.store.lock().unwrap().clients, id)?.0),
            None => None,
        };
        let t = now() as i64;
        if qr {
            let mut q = self.v1.qr.lock().unwrap();
            while q.offers.front().is_some_and(|&at| t - at >= QR_OFFER_WINDOW_S) {
                q.offers.pop_front();
            }
            if q.offers.len() >= QR_OFFERS {
                return Err("Too many pairing codes: wait a few minutes".into());
            }
            q.offers.push_back(t);
        }
        let challenge = clients::random_crockford(10);
        let install = self.store.lock().unwrap().install_id.clone();
        let (expires, id) = (t + CHALLENGE_TTL_S, rand::random::<u64>());
        let old = self.v1.pairing.lock().unwrap().replace(Pairing { name, kind: kind.into(), challenge: challenge.clone(), expires, checked: None, replaces, qr, id });
        if let Some(old) = old {
            self.pairing_ended(old, "cancelled", None, t);
        }
        Ok((install, challenge, expires, id))
    }

    /// Pair a client by paste, step 1 (window only): returns the challenge line
    /// `orch-pair:v1:<install_id>:<challenge>` for the pairing view. `replaces`: Replace
    /// that phone client (only when pairing a phone).
    pub fn client_enroll_begin(&self, name: &str, kind: &str, replaces: Option<&str>) -> Result<String, String> {
        let (install, challenge, _, _) = self.start_pairing(name, kind, replaces, false)?;
        Ok(pairing_line(&install, &challenge))
    }

    /// Pair a phone by QR (§1.3.1, window only): the challenge goes only to the native QR
    /// window, never to the webview; this returns only when it expires. If the window can't
    /// be excluded from capture, the offer is dropped (fails closed).
    pub fn client_enroll_begin_qr(self: &Arc<Self>, name: &str, kind: &str, replaces: Option<&str>) -> Result<i64, String> {
        let _one = self.v1.qr_start.lock().unwrap_or_else(|e| e.into_inner());
        let (install, challenge, expires, id) = self.start_pairing(name, kind, replaces, true)?;
        let app = Arc::downgrade(self);
        let on_end = Box::new(move || {
            if let Some(app) = app.upgrade() {
                app.qr_window_ended(id);
            }
        });
        match crate::native_qr::open(id, pairing_line(&install, &challenge), expires, on_end) {
            Ok(()) => {
                // Ended while its window was opening (a close then had no window to reach):
                // close it now, so no window shows a dead code (review-073b-q LOW 2).
                if !self.v1.pairing.lock().unwrap().as_ref().is_some_and(|p| p.id == id) {
                    crate::native_qr::close(id);
                    return Err("The QR pairing ended: start again".into());
                }
                Ok(expires)
            }
            Err(e) => {
                self.qr_window_ended(id);
                Err(e)
            }
        }
    }

    /// The QR window ended pairing `id` (Cancel, closed, its 10 minutes, the capture
    /// exclusion lost, or it couldn't open): if it's still the live one, it ends as
    /// `expired` once its time is up, else `cancelled`.
    pub fn qr_window_ended(&self, id: u64) {
        let old = {
            let mut p = self.v1.pairing.lock().unwrap();
            if p.as_ref().is_some_and(|x| x.id == id) { p.take() } else { None }
        };
        if let Some(old) = old {
            let t = now() as i64;
            let (state, at) = if t >= old.expires { ("expired", old.expires) } else { ("cancelled", t) };
            self.pairing_ended(old, state, None, at);
            self.pairing_view(json!({"step": "error", "error": "The QR pairing ended: start again"}));
        }
    }

    /// A pairing ended (taken out of `v1.pairing`): a QR pairing's window closes and the
    /// challenge is forgotten, except in the end record that lets the companion's resend of
    /// the held bundle hear `state` for `QR_ENDED_KEEP_S` from `at`.
    fn pairing_ended(&self, p: Pairing, state: &'static str, client: Option<String>, at: i64) {
        if !p.qr {
            return;
        }
        crate::native_qr::close(p.id);
        let Some(held) = p.checked else { return };
        let id = p.id;
        self.v1.qr.lock().unwrap().ended = Some(QrEnded { id, challenge: p.challenge, held, state, client, at });
        // Wiped when its time is up, not only when next read.
        let qr = self.v1.qr.clone();
        let wait = (at + QR_ENDED_KEEP_S - now() as i64).max(0) as u64;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            let mut q = qr.lock().unwrap();
            if q.ended.as_ref().is_some_and(|e| e.id == id) {
                q.ended = None;
            }
        });
    }

    /// Tests: make the end record `secs` older.
    #[cfg(test)]
    pub fn qr_ended_age_for_test(&self, secs: i64) {
        if let Some(e) = self.v1.qr.lock().unwrap().ended.as_mut() {
            e.at -= secs;
        }
    }

    /// At exit: the QR window closes and every challenge is forgotten.
    pub fn pairing_shutdown(&self) {
        self.client_enroll_cancel();
        self.v1.qr.lock().unwrap().ended = None;
    }

    /// Something for the pairing view, by `evaluate_script` straight into it (never the hub).
    fn pairing_view(&self, v: Value) {
        #[cfg(test)]
        self.v1.view_log.lock().unwrap().push(v.clone());
        crate::pairing_reply(v);
    }

    /// Refuse keys already paired (or revoked) as a v1 client, or a legacy phone's key.
    fn keys_unused(&self, c: &clients::Checked) -> Result<(), String> {
        let st = self.store.lock().unwrap();
        let keys = [Some(c.read_key.as_str()), c.sign_key.as_deref()];
        for old in &st.clients {
            let used = [Some(old.read_key.as_str()), old.sign_key.as_deref()];
            if keys.iter().flatten().any(|k| used.iter().flatten().any(|u| crate::api::auth::ct_eq(k.as_bytes(), u.as_bytes()))) {
                return Err(if old.revoked_at.is_some() { "that key was revoked: the program must make new keys".into() } else { format!("that key is already paired as \"{}\"", old.name) });
            }
        }
        if st.phones.iter().any(|ph| keys.iter().flatten().any(|k| crate::api::auth::ct_eq(k.as_bytes(), ph.key.as_bytes()))) {
            return Err("that's a legacy phone's business key: v1 needs a fresh key (R2)".into());
        }
        Ok(())
    }

    /// `POST /api/v1/pairing` (§1.3.1), with a pop-check slot held: hold the first valid
    /// bundle, answer a resend (the same three values) with the state, burn the offer on a
    /// second device's valid bundle, and give everything else the same `Gone`.
    pub fn pairing_answer(&self, b: &clients::Bundle) -> PairAnswer {
        let t = now() as i64;
        let install = self.store.lock().unwrap().install_id.clone();
        let live = {
            let mut p = self.v1.pairing.lock().unwrap();
            match p.as_ref() {
                Some(x) if x.qr && t > x.expires => {
                    let old = p.take().unwrap();
                    drop(p);
                    let at = old.expires;
                    self.pairing_ended(old, "expired", None, at);
                    None
                }
                Some(x) if x.qr => Some((x.id, x.challenge.clone())),
                _ => None,
            }
        };
        // A phone's bundle carries its sign_key: QR pairing is for phones only.
        if b.sign_key.is_none() {
            return PairAnswer::Gone;
        }
        // The same work whatever is live: a pop check against the live challenge (or a
        // throwaway one), then one against the end record's (or a throwaway one), so the
        // answer's timing doesn't show whether a pairing is live (review-073b-q LOW 4).
        let tried = live.is_some();
        let (id, ch) = live.unwrap_or_else(|| (0, clients::random_crockford(10)));
        let first = self.pop_check(b, &install, &ch);
        if let (true, Ok(c)) = (tried, first) {
            return self.pairing_answer_live(id, c);
        }
        let ended = {
            let mut q = self.v1.qr.lock().unwrap();
            if q.ended.as_ref().is_some_and(|e| t - e.at >= QR_ENDED_KEEP_S) {
                q.ended = None;
            }
            q.ended.as_ref().map(|e| (e.challenge.clone(), e.held.clone(), e.state, e.client.clone()))
        };
        let ch = ended.as_ref().map_or_else(|| clients::random_crockford(10), |e| e.0.clone());
        let second = self.pop_check(b, &install, &ch);
        if let (Some((_, held, state, client)), Ok(c)) = (ended, second) {
            // Only `enrolled` carries the client id.
            return if c.same_device(&held) { PairAnswer::State(state, client.filter(|_| state == "enrolled")) } else { PairAnswer::Gone };
        }
        // Counted whatever is live, so the heads-up says nothing about a live pairing
        // (redteam-073b LOW 2).
        self.pairing_failure(t);
        PairAnswer::Gone
    }

    /// One pop check of a route bundle against a challenge.
    fn pop_check(&self, b: &clients::Bundle, install: &str, challenge: &str) -> Result<clients::Checked, String> {
        #[cfg(test)]
        self.v1.qr_checks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        clients::check_parsed(b, install, challenge)
    }

    /// A bundle that verified against live pairing `id`.
    fn pairing_answer_live(&self, id: u64, c: clients::Checked) -> PairAnswer {
        let mut p = self.v1.pairing.lock().unwrap();
        let Some(x) = p.as_mut().filter(|x| x.id == id) else { return PairAnswer::Gone };
        match &x.checked {
            None => {
                if self.keys_unused(&c).is_err() {
                    return PairAnswer::Gone;
                }
                let view = json!({"name": x.name, "kind": x.kind, "dev": c.dev, "fingerprint": c.fingerprint, "has_sign_key": true, "qr": true});
                let dev = c.dev.clone();
                x.checked = Some(c);
                drop(p);
                self.app_audit(&format!("PAIR_QR_ANSWERED dev={dev}"));
                crate::native_qr::answered(id);
                self.pairing_view(json!({"step": "fingerprint", "pending": view}));
                PairAnswer::Held
            }
            Some(h) if h.same_device(&c) => PairAnswer::State("waiting", None),
            Some(_) => {
                let old = p.take().unwrap();
                drop(p);
                self.pairing_ended(old, "contested", None, now() as i64);
                self.app_audit(&format!("PAIR_QR_CONTESTED dev={}", c.dev));
                let text = "Pairing cancelled: a second device used this code. Someone may have seen it. Start again.";
                self.hub.broadcast(json!({"kind": "toast", "text": text, "urgent": true}));
                crate::notify::toast("Pairing cancelled", "A second device used this code. Someone may have seen it. Start again.");
                self.pairing_view(json!({"step": "error", "error": text}));
                PairAnswer::Contested
            }
        }
    }

    /// A pairing bundle that parsed but didn't verify: `QR_FAIL_HEADSUP` in
    /// `QR_FAIL_WINDOW_S` raise one Needs you heads-up an hour, and change nothing else.
    fn pairing_failure(&self, t: i64) {
        let raise = {
            let mut q = self.v1.qr.lock().unwrap();
            q.failures.push_back(t);
            while q.failures.front().is_some_and(|&at| t - at >= QR_FAIL_WINDOW_S) {
                q.failures.pop_front();
            }
            let due = q.failures.len() >= QR_FAIL_HEADSUP && q.headsup_at.is_none_or(|h| t - h >= 3600);
            if due {
                q.headsup_at = Some(t);
            }
            due
        };
        if raise {
            let ws = self.workspace();
            self.need_add(crate::needs::Need {
                workspace: ws, kind: "heads_up".into(), title: "Pairing bundles that don't match a code".into(),
                tldr: "Something on this PC is sending pairing bundles that don't match a code.".into(),
                why: "Nothing was paired and nothing is locked: pairing needs the fingerprint typed in the Allow window. It could be a misbehaving program, or an agent guessing.".into(),
                priority: "today".into(), source: "app".into(), ..Default::default()
            });
            self.touch();
        }
    }

    /// Step 2 (window only): the pasted bundle. Returns what the window shows: the
    /// fingerprint it computed, to compare with the program's own.
    pub fn client_enroll_bundle(&self, bundle: &str) -> Result<Value, String> {
        let install = self.store.lock().unwrap().install_id.clone();
        let mut p = self.v1.pairing.lock().unwrap();
        let pairing = p.as_mut().ok_or("start a pairing first")?;
        if pairing.qr {
            return Err("this pairing takes the phone's scan: start a paste pairing to paste a bundle".into());
        }
        if now() as i64 > pairing.expires {
            *p = None;
            return Err("the pairing challenge expired (10 minutes): start again".into());
        }
        let c = clients::check_bundle(bundle, &install, &pairing.challenge)?;
        // A phone brings its decision key; a program on this PC has none (R2).
        if (pairing.kind == "phone") != c.sign_key.is_some() {
            return Err(if pairing.kind == "phone" { "a phone's bundle must carry its sign_key: pair it as a companion-app phone".into() } else { "a program on this PC has no sign_key: pick Phone (companion app), or drop sign_key".into() });
        }
        self.keys_unused(&c)?;
        let out = json!({"name": pairing.name, "kind": pairing.kind, "dev": c.dev, "fingerprint": c.fingerprint, "has_sign_key": c.sign_key.is_some()});
        pairing.checked = Some(c);
        Ok(out)
    }

    /// What the native Allow dialog shows, after the same checks as `client_enroll_confirm`
    /// (so a bad request never opens the dialog). Some (the dialog is required) when the grants
    /// hold `decide`, `settings` or `spend` (`clients::needs_native_allow`) or the pairing is a
    /// QR pairing (its bundle came from off the PC, §1.3.1); None when Allow needs no dialog.
    /// The window's pairing arm opens the dialog exactly when this is Some. The grants and the
    /// Replace target go into the dialog and come back in its `HardwareAllow`.
    pub fn client_enroll_ask(&self, fingerprint: &str, grants: &BTreeMap<String, Vec<String>>) -> Result<Option<crate::native_allow::Ask>, String> {
        let known: Vec<String> = self.v1_workspaces().into_iter().map(|w| w.id).collect();
        let p = self.v1.pairing.lock().unwrap();
        let x = pending_for(&p, fingerprint)?;
        let grants = clients::check_grants(grants, &known, x.checked.as_ref().is_some_and(|c| c.sign_key.is_some()))?;
        // Fail closed: the dialog whenever either rule asks for it.
        if !(clients::needs_native_allow(&grants) || x.qr) {
            return Ok(None);
        }
        let replaces = match &x.replaces {
            Some(id) => Some(replace_target(&self.store.lock().unwrap().clients, id)?),
            None => None,
        };
        Ok(Some(self.allow_ask(&x.name, fingerprint, grants, replaces, false)))
    }

    /// The native Allow dialog's question for these (checked) grants: pairing's, and Edit
    /// access's (`edit`), worded the same way.
    pub(crate) fn allow_ask(&self, name: &str, fingerprint: &str, grants: BTreeMap<String, Vec<String>>, replaces: Option<(String, String)>, edit: bool) -> crate::native_allow::Ask {
        let ws_name = |w: &String| if w == "*" { "every workspace".to_string() } else { self.v1_ws(w).map(|v| v.name).unwrap_or_else(|| w.clone()) };
        let scopes: Vec<String> = grants.iter().map(|(w, s)| format!("{}: {}", ws_name(w), s.join(", "))).collect();
        crate::native_allow::Ask { name: name.to_string(), fingerprint: fingerprint.to_string(), scopes: scopes.join("; "), workspaces: acts_for_user(&grants, ws_name), grants, replaces, edit }
    }

    /// Step 3, Allow (window only): enrol with the ticked grants. `fingerprint` is the one
    /// the window showed, so only that exact bundle is enrolled. Granting `decide` needs
    /// this fingerprint typed with hardware keys in the native Allow dialog (§1.3).
    pub fn client_enroll_confirm(&self, fingerprint: &str, grants: &BTreeMap<String, Vec<String>>, allow: Option<crate::native_allow::HardwareAllow>) -> Result<Value, String> {
        let known: Vec<String> = self.v1_workspaces().into_iter().map(|w| w.id).collect();
        let allowed = allow.as_ref().is_some_and(|a| crate::api::auth::ct_eq(a.fingerprint().as_bytes(), fingerprint.as_bytes()));
        let (pairing, grants) = {
            let mut p = self.v1.pairing.lock().unwrap();
            let x = pending_for(&p, fingerprint)?;
            let has_sign = x.checked.as_ref().is_some_and(|c| c.sign_key.is_some());
            let grants = clients::check_grants(grants, &known, has_sign)?;
            if clients::needs_native_allow(&grants) && !allowed {
                return Err("decide, settings and spend need the phone's fingerprint typed in the native Allow dialog".into());
            }
            // A QR pairing's bundle came from off the PC: no webview click may enrol it,
            // whatever is ticked (§1.3.1).
            if x.qr && !allowed {
                return Err("a QR pairing needs the phone's fingerprint typed in the native Allow dialog".into());
            }
            // What the dialog showed is what's enrolled: its grants and its Replace target
            // (§1.3.1), so a script can't switch either after the user saw the dialog.
            if let Some(a) = allow.as_ref().filter(|_| allowed) {
                if a.replaces() != x.replaces.as_deref() {
                    return Err("the phone to replace changed after the Allow window opened: nothing was paired, start again".into());
                }
                if *a.grants() != grants {
                    return Err("the permissions changed after the Allow window opened: nothing was paired, start again".into());
                }
            }
            if let Some(id) = &x.replaces {
                replace_target(&self.store.lock().unwrap().clients, id)?;
            }
            (p.take().unwrap(), grants)
        };
        let c = pairing.checked.clone().unwrap();
        let native = c.sign_key.is_some() && allowed;
        let client = {
            let mut st = self.store.lock().unwrap();
            let mut id = clients::new_client_id();
            while st.clients.iter().any(|x| x.id == id) {
                id = clients::new_client_id();
            }
            let t = now() as i64;
            // "Chat by intent only" is on by default for a companion-app phone (C1.5).
            let chat_intent_only = pairing.kind == "phone";
            let client = Client {
                id, name: pairing.name.clone(), kind: pairing.kind.clone(), read_key: c.read_key, sign_key: c.sign_key, fingerprint: c.fingerprint,
                grants, created_at: t, last_used_at: 0, suspect_since: None, revoked_at: None, unverified: false,
                native_allow: native, chat_intent_only, replaces: pairing.replaces.clone(),
            };
            st.clients.push(client.clone());
            st.save();
            client
        };
        self.pairing_ended(pairing, "enrolled", Some(client.id.clone()), now() as i64);
        self.app_audit(&format!("{} name=\"{}\" grants={}", client.enrolled_line(), client.name, serde_json::to_string(&client.grants).unwrap_or_default()));
        self.app_audit(&chat_intent_line(&client.id, client.chat_intent_only));
        if let Some(old) = &client.replaces {
            self.app_audit(&format!("CLIENT_REPLACES new={} old={old} (when the new one first connects)", client.id));
        }
        self.announce_client(&client);
        self.touch();
        Ok(client.public_json())
    }

    pub fn client_enroll_cancel(&self) {
        let old = self.v1.pairing.lock().unwrap().take();
        if let Some(old) = old {
            self.pairing_ended(old, "cancelled", None, now() as i64);
        }
    }

    /// The never-muted announcement of a new client (§1.3 step 6, R9): every v1 stream, an
    /// urgent toast and the phone push, ignoring busy mode, digests and rate limits.
    fn announce_client(&self, c: &Client) {
        self.hub.broadcast(json!({"kind": "v1", "event": "client_enrolled", "name": c.name, "fp": c.fingerprint}));
        let title = "New API client paired";
        let body = format!("\"{}\" (fingerprint {}) can now use Orchestrator's API. If this wasn't you, revoke it in Settings → Clients.", c.name, c.fingerprint);
        self.hub.broadcast(json!({"kind": "toast", "text": format!("{title}: {body}"), "urgent": true}));
        crate::notify::toast(title, &body);
        let channels: Vec<(String, String)> = {
            let st = self.store.lock().unwrap();
            st.projects.iter().filter(|(_, n)| n.kind == "business" && !n.notify_phone.is_empty()).map(|(w, n)| (w.clone(), n.notify_phone.clone())).collect()
        };
        let mut sent = std::collections::HashSet::new();
        for (ws, phone) in channels {
            if !sent.insert(phone.clone()) {
                continue;
            }
            let names: Vec<String> = crate::notify::phone_secrets(&phone).iter().map(|s| s.to_string()).collect();
            if let Ok(secrets) = self.vault.get(&ws, &names) {
                crate::notify::push(&phone, &secrets, title, &body);
            }
        }
    }

    /// Revoke a client: from the window, or a client revoking itself (`DELETE /clients/me`,
    /// only for a client with no sign_key: N5). Its streams close at once (§1.3 step 7).
    pub fn client_revoke(&self, id: &str, by: &crate::api::By) -> Result<(), String> {
        let c = {
            let mut st = self.store.lock().unwrap();
            let c = st.clients.iter_mut().find(|c| c.id == id && c.revoked_at.is_none()).ok_or("no such active client")?;
            // A phone's client: only the window or its own signed revoke intent (N5).
            if !by.is_window() && !by.is_intent() && c.sign_key.is_some() {
                return Err("intent_required".into());
            }
            c.revoked_at = Some(now() as i64);
            let c = c.clone();
            st.save();
            c
        };
        self.app_audit(&format!("CLIENT_REVOKED {} fp={} {}", c.id, c.fingerprint, by.words()));
        self.hub.broadcast(json!({"kind": "v1", "event": "client_revoked", "client": c.id}));
        self.touch();
        Ok(())
    }

    /// A client authenticated (request auth or an intent): `last_used_at`, at most once a
    /// minute (§1.1), and Replace's swap at its first authenticated request (§1.3 step 7):
    /// in one state write, the replaced client and every other try still carrying the same
    /// target are revoked, and this client's `replaces` is cleared.
    pub(crate) fn client_used(&self, id: &str) {
        let t = now() as i64;
        let (old, revoked) = {
            let mut st = self.store.lock().unwrap();
            let Some(me) = st.clients.iter_mut().find(|c| c.id == id) else { return };
            let mut changed = false;
            if t - me.last_used_at >= 60 {
                me.last_used_at = t;
                changed = true;
            }
            let old = me.replaces.take();
            let mut revoked = vec![];
            if let Some(old) = &old {
                for c in st.clients.iter_mut().filter(|c| c.id != id && (c.id == *old || c.replaces.as_deref() == Some(old.as_str()))) {
                    c.replaces = None;
                    if c.revoked_at.is_none() {
                        c.revoked_at = Some(t);
                        revoked.push(c.clone());
                    }
                }
                changed = true;
            }
            if changed {
                st.save();
            }
            (old, revoked)
        };
        let Some(old) = old else { return };
        self.app_audit(&format!("CLIENT_REPLACED old={old} new={id}"));
        for c in &revoked {
            self.app_audit(&format!("CLIENT_REVOKED {} fp={} by=replace new={id}", c.id, c.fingerprint));
            self.hub.broadcast(json!({"kind": "v1", "event": "client_revoked", "client": c.id}));
        }
        self.touch();
    }

    /// A client crossed the bad-signature line: mark it suspect (its valid requests still
    /// pass) and raise one Needs you heads-up an hour (S1).
    pub(crate) fn client_suspect(&self, id: &str) {
        let t = now();
        let name = {
            let mut st = self.store.lock().unwrap();
            let Some(c) = st.clients.iter_mut().find(|c| c.id == id) else { return };
            if c.suspect_since.is_none() {
                c.suspect_since = Some(t as i64);
            }
            let name = c.name.clone();
            st.save();
            name
        };
        {
            let mut h = self.v1.headsups.lock().unwrap();
            if h.get(id).is_some_and(|at| t - at < 3600.0) {
                return;
            }
            h.insert(id.to_string(), t);
        }
        self.app_audit(&format!("CLIENT_SUSPECT {id} ({} bad signatures in 5 minutes)", crate::api::auth::SUSPECT_BAD));
        let ws = self.workspace();
        self.need_add(crate::needs::Need {
            workspace: ws, kind: "heads_up".into(), title: format!("{name}: {} bad signatures", crate::api::auth::SUSPECT_BAD),
            tldr: "Something sent requests with this API client's id that didn't verify. Its real requests still work.".into(),
            why: "It could be a program with a wrong clock or key, or an agent probing. Revoke it in Settings → Clients if you don't recognise it.".into(),
            priority: "today".into(), source: "app".into(), ..Default::default()
        });
        self.touch();
    }

    // ---- explicit-workspace reads for v1 (never the window's current workspace) ----

    /// Is a turn running in this workspace (its orchestrator or any of its threads)?
    pub fn v1_running_in(&self, ws: &str) -> bool {
        let names: Vec<String> = self.store.lock().unwrap().in_workspace(ws).into_iter().map(|t| t.name).collect();
        let w = self.workers.lock().unwrap();
        w.contains(&orch_key(ws)) || names.iter().any(|n| w.contains(n))
    }

    pub fn threads_json_in(&self, ws: &str) -> Vec<Value> {
        let rows = self.store.lock().unwrap().in_workspace(ws);
        rows.iter().map(|t| self.thread_json(t)).collect()
    }

    /// App-wide usage (every workspace): v1 never reads the window's workspace (§3).
    pub fn v1_usage_json(&self) -> Value {
        let st = self.store.lock().unwrap();
        let (plan, api) = st.usage_split_all();
        let local = st.local_turns_all();
        let share = if plan + api > 0.0 { api / (plan + api) } else { 0.0 };
        json!({"plan_cost": plan, "api_cost": api, "api_share": share, "local_turns": local, "local_cost": 0.0, "window_hours": 24})
    }

    /// Is client `id` still paired, verified and not revoked? (An open stream checks.)
    pub fn v1_client_live(&self, id: &str) -> bool {
        self.v1_client_now(id).is_some()
    }

    /// Client `id` as it is now (its current grants), if it's still paired, verified and
    /// not revoked.
    pub fn v1_client_now(&self, id: &str) -> Option<Client> {
        self.store.lock().unwrap().clients.iter().find(|c| c.id == id && c.revoked_at.is_none() && !c.unverified).cloned()
    }

    /// The workspace's notes for the web API. Brain text never has an HTTP path, so the
    /// old text keys stay (clients' parsers) but are empty; `titles` lists the titles of the
    /// workspace Brain notes that hold them now (redacted). Docs: phone-client-protocol.md.
    pub fn v1_notes(&self, ws: &str) -> Value {
        let updated = self.store.lock().unwrap().notes(ws).map(|n| n.updated_at.clone());
        let Some(updated) = updated else { return Value::Null };
        // Read only: a GET never makes a Brain folder.
        let b = crate::brain::Brain::open_read(&crate::brain::Scope::Workspace(std::path::PathBuf::from(ws))).ok().flatten();
        let titles = b.map(|b| v1_titles(&b, |c| !c.central)).unwrap_or_default();
        json!({"brief": "", "rules": "", "updated_at": updated, "moved_to_brain": true, "titles": titles})
    }

    /// The central lessons for the web API: no lesson text (see `v1_notes`), only the
    /// titles of the dev and business lesson notes. The lessons about the user aren't listed.
    pub fn v1_lessons(&self) -> Value {
        let updated = self.store.lock().unwrap().lessons_updated_at.clone();
        let titles = self.brain_central_existing().map(|b| v1_titles(&b, |c| c.central && c.family == "lesson" && c.field != "lessons")).unwrap_or_default();
        json!({"lessons": "", "dev_lessons": "", "business_lessons": "", "updated_at": updated, "moved_to_brain": true, "titles": titles})
    }

    /// Turn a client's "chat by intent only" on or off: the window's only (it takes the
    /// window's seal, which only main.rs's IPC entry can make). No API route reaches it.
    pub fn client_set_chat_intent_only(&self, _seal: &crate::WindowSeal, id: &str, on: bool) -> Result<(), String> {
        {
            let mut st = self.store.lock().unwrap();
            let c = st.clients.iter_mut().find(|c| c.id == id && c.revoked_at.is_none()).ok_or("no such client")?;
            if c.chat_intent_only == on {
                return Ok(());
            }
            c.chat_intent_only = on;
            st.save();
        }
        self.app_audit(&chat_intent_line(id, on));
        self.touch();
        Ok(())
    }

    /// Clear a client's suspect mark (window only).
    pub fn client_clear_suspect(&self, id: &str) {
        let mut st = self.store.lock().unwrap();
        if let Some(c) = st.clients.iter_mut().find(|c| c.id == id) {
            c.suspect_since = None;
            st.save();
        }
    }
}

/// The titles (redacted, sorted) of the live notes in `b` that belong to a converted-field
/// row `pick` accepts: a List row's notes, a Whole row's note (brief, rules, tuning). Titles
/// only: no body text ever leaves through the web API.
fn v1_titles(b: &crate::brain::Brain, pick: impl Fn(&super::brain_convert::Convertible) -> bool) -> Vec<String> {
    let rows: Vec<_> = super::brain_convert::CONVERTIBLE.iter().filter(|c| pick(c)).collect();
    let mut out: Vec<String> = b.list().into_iter()
        .filter(|(rel, n)| !rel.starts_with("archive/") && rows.iter().any(|c| c.owns(n) || (c.shape == super::brain_convert::Shape::Whole && *rel == c.rel())))
        .map(|(_, n)| crate::vault::redact(&n.title))
        .collect();
    out.sort();
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::api::clients::tests::{bundle, key};

    /// rereview-073b-dialog LOW 1: every scope that opens the native Allow has its own
    /// wording, and the dialog names it for a workspace granted only that scope.
    #[test]
    fn every_native_allow_scope_has_a_wording_the_dialog_names() {
        for s in clients::NATIVE_ALLOW_SCOPES {
            let words = power_wording(s).unwrap_or_else(|| panic!("no dialog wording for the native-Allow scope {s}"));
            let line = acts_for_user(&BTreeMap::from([("w".to_string(), vec![s.to_string()])]), |_| "Work".to_string());
            assert_eq!(line, format!("It can {words} in: Work."), "{s}");
        }
    }

    /// An App with one paused business workspace (so no turn ever starts) for v1 tests.
    pub fn v1_test_app() -> (Arc<App>, String, String) {
        let root = std::env::temp_dir().join(format!("orch-v1-{}", rand::random::<u64>()));
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let ws = ws.to_string_lossy().to_string();
        let state = json!({
            "workspace": ws, "open_workspaces": [ws],
            "projects": {ws.clone(): {"kind": "business", "phone_feed": true, "paused": true}},
        });
        std::fs::write(root.join("state.json"), state.to_string()).unwrap();
        let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
        let id = orch_key(&ws);
        (app, ws, id)
    }

    fn test_app() -> Arc<App> {
        v1_test_app().0
    }

    fn challenge(line: &str) -> (String, String) {
        let parts: Vec<&str> = line.split(':').collect();
        assert_eq!(parts[0..2], ["orch-pair", "v1"]);
        (parts[2].to_string(), parts[3].to_string())
    }

    #[test]
    fn pairing_enrols_announces_and_survives_restart_check() {
        let app = test_app();
        let mut rx = app.hub.subscribe_all();
        let (inst, ch) = challenge(&app.client_enroll_begin("Stream Deck", "pc", None).unwrap());
        let r = key(7);
        let shown = app.client_enroll_bundle(&bundle(&inst, &ch, &r, None)).unwrap();
        let fp = shown["fingerprint"].as_str().unwrap().to_string();
        let ws = app.v1_workspaces()[0].id.clone();
        let grants = BTreeMap::from([(ws.clone(), vec!["read".to_string()])]);
        assert!(app.client_enroll_confirm("XXXXX-XXXXX", &grants, None).is_err());
        // A wrong fingerprint used up nothing: the real one still works.
        let c = app.client_enroll_confirm(&fp, &grants, None).unwrap();
        assert_eq!(c["name"], "Stream Deck");
        assert!(c.get("read_key").is_none());
        // The announcement went to the hub, and the challenge never did.
        let mut saw = false;
        while let Ok(line) = rx.try_recv() {
            assert!(!line.contains(&ch), "the challenge reached the hub");
            saw |= line.contains("client_enrolled") && line.contains(&fp);
        }
        assert!(saw);
        assert!(!std::fs::read_to_string(app.paths.data_dir.join("state.json")).unwrap().contains(&ch));
        assert!(!std::fs::read_to_string(app.app_audit_log()).unwrap().contains(&ch));
        // The enrolment record verifies; a client added by editing state.json doesn't.
        app.clients_verify();
        assert!(!app.store.lock().unwrap().clients[0].unverified);
        let mut planted = app.store.lock().unwrap().clients[0].clone();
        planted.id = "c_PLANTED1".into();
        planted.read_key = key(9).1;
        app.store.lock().unwrap().clients.push(planted);
        app.clients_verify();
        let st = app.store.lock().unwrap();
        assert!(!st.clients[0].unverified);
        assert!(st.clients[1].unverified);
    }

    /// Pair a client in `app` (kind "phone" with a sign_key, or "pc" without); its id.
    fn pair_one(app: &Arc<App>, name: &str, kind: &str, seed: u8) -> String {
        let (inst, ch) = challenge(&app.client_enroll_begin(name, kind, None).unwrap());
        let s = key(seed.wrapping_add(100));
        let sign = (kind == "phone").then_some(&s);
        let fp = app.client_enroll_bundle(&bundle(&inst, &ch, &key(seed), sign)).unwrap()["fingerprint"].as_str().unwrap().to_string();
        let ws = app.v1_workspaces()[0].id.clone();
        app.client_enroll_confirm(&fp, &BTreeMap::from([(ws, vec!["read".to_string(), "chat".to_string()])]), None).unwrap()["id"].as_str().unwrap().to_string()
    }

    /// review-072s2a MED 3 (probe P3): a phone paired before 0.7.2b has no
    /// `chat_intent_only` in state.json and no record, so it read as off. At startup it's
    /// turned on once, with a `by=migration` record; a program on this PC stays off, and
    /// a phone the user turned off in the window stays off.
    #[test]
    fn a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup() {
        let app = test_app();
        let old_phone = pair_one(&app, "Old phone", "phone", 21);
        let pc = pair_one(&app, "Old program", "pc", 22);
        let off_phone = pair_one(&app, "Phone, turned off", "phone", 23);
        app.client_set_chat_intent_only(&crate::test_seal(), &off_phone, false).unwrap();
        let paths = app.paths.clone();
        drop(app);
        // What 0.7.2 left: no flag in state.json, no CLIENT_CHAT_INTENT record for the
        // clients it paired (the off phone's records are the user's own, kept).
        let state_p = paths.data_dir.join("state.json");
        let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&state_p).unwrap()).unwrap();
        for c in state["clients"].as_array_mut().unwrap() {
            if c["id"] != off_phone.as_str() {
                c.as_object_mut().unwrap().remove("chat_intent_only");
            }
        }
        std::fs::write(&state_p, state.to_string()).unwrap();
        let log_p = paths.data_dir.join("queue").join("audit.log");
        let log = std::fs::read_to_string(&log_p).unwrap();
        let kept: Vec<&str> = log.lines().filter(|l| !(l.contains("CLIENT_CHAT_INTENT") && !l.contains(&off_phone))).collect();
        // The app keeps the log read-only between writes.
        crate::queue::set_readonly(&log_p, false);
        std::fs::write(&log_p, kept.join("\n") + "\n").unwrap();
        crate::queue::set_readonly(&log_p, true);
        let flag = |app: &Arc<App>, id: &str| app.store.lock().unwrap().clients.iter().find(|c| c.id == id).unwrap().chat_intent_only;
        let app = App::new(paths.clone(), "t".repeat(40));
        assert!(flag(&app, &old_phone), "the old phone's chat by intent only is off");
        assert!(!flag(&app, &pc), "a program on this PC was turned on");
        assert!(!flag(&app, &off_phone), "the user's off was overridden");
        let records = |p: &std::path::Path| std::fs::read_to_string(p).unwrap().lines().filter(|l| l.contains(&format!("CLIENT_CHAT_INTENT {old_phone} on by=migration"))).count();
        assert_eq!(records(&log_p), 1, "one migration record");
        assert!(!std::fs::read_to_string(&log_p).unwrap().contains(&format!("CLIENT_CHAT_INTENT {pc} ")));
        // Once: another start writes no second record, and the flag holds.
        drop(app);
        let app = App::new(paths, "t".repeat(40));
        assert!(flag(&app, &old_phone));
        assert_eq!(records(&log_p), 1);
    }

    #[test]
    fn expired_or_replaced_challenges_and_reused_keys_are_refused() {
        let app = test_app();
        let (inst, ch) = challenge(&app.client_enroll_begin("A", "pc", None).unwrap());
        let r = key(11);
        // A second start replaces the first challenge.
        let (_, ch2) = challenge(&app.client_enroll_begin("A", "pc", None).unwrap());
        assert!(app.client_enroll_bundle(&bundle(&inst, &ch, &r, None)).is_err());
        assert!(app.client_enroll_bundle(&bundle(&inst, &ch2, &r, None)).is_ok());
        app.v1.pairing.lock().unwrap().as_mut().unwrap().expires = now() as i64 - 1;
        assert!(app.client_enroll_bundle(&bundle(&inst, &ch2, &r, None)).unwrap_err().contains("expired"));
        // Enrol, revoke, and the same key can't come back.
        let (_, ch3) = challenge(&app.client_enroll_begin("A", "pc", None).unwrap());
        let fp = app.client_enroll_bundle(&bundle(&inst, &ch3, &r, None)).unwrap()["fingerprint"].as_str().unwrap().to_string();
        let ws = app.v1_workspaces()[0].id.clone();
        app.client_enroll_confirm(&fp, &BTreeMap::from([(ws, vec!["status".to_string()])]), None).unwrap();
        let id = app.store.lock().unwrap().clients[0].id.clone();
        app.client_revoke(&id, &crate::api::By::window_for_test()).unwrap();
        let (_, ch4) = challenge(&app.client_enroll_begin("A", "pc", None).unwrap());
        assert!(app.client_enroll_bundle(&bundle(&inst, &ch4, &r, None)).unwrap_err().contains("revoked"));
    }

    /// A converted lesson note of `field`'s row (its family and row tags, as conversion writes).
    fn lesson_note(b: &crate::brain::Brain, field: &str, title: &str, body: &str) {
        let c = super::super::brain_convert::row(field);
        let n = crate::brain::Note { title: title.into(), kind: c.kind, tags: vec![c.family.into(), c.tag.into()], visibility: c.visibility, body: body.into(), ..Default::default() };
        b.write(&n).unwrap();
    }

    /// Brain v2 D12: no brief, rules, tuning or lesson text has an HTTP path. A known body
    /// string seeded in every old field and in converted lesson notes reaches no GET route;
    /// the old keys stay (empty) beside `moved_to_brain` and `titles`.
    #[tokio::test]
    async fn v1_notes_and_lessons_carry_no_brain_text() {
        use crate::api::v1_tests::serve;
        const BODY: &str = "zq-brainbody-7731";
        let t = serve("brain-v2-d12-text").await;
        let c = t.pair(91, &[(&t.a.1, &["read", "status"])], false);
        let star = t.pair(92, &[(&t.a.1, &["read", "status"]), ("*", &["read", "status"])], false);
        {
            let mut guard = t.app.store.lock().unwrap();
            let st = &mut *guard;
            for f in [&mut st.lessons, &mut st.dev_lessons, &mut st.business_lessons] {
                *f = format!("- {BODY} lesson line");
            }
            let n = st.notes_mut(&t.a.0);
            n.brief = format!("brief {BODY}");
            n.rules = format!("rules {BODY}");
            n.lessons = format!("- project {BODY}");
        }
        let central = t.app.brain_central().unwrap();
        for field in ["lessons", "dev_lessons", "business_lessons"] {
            lesson_note(&central, field, &format!("Central {field}"), &format!("{BODY} in {field}"));
        }
        let wsb = crate::brain::Brain::open(&crate::brain::Scope::Workspace(std::path::PathBuf::from(&t.a.0))).unwrap();
        lesson_note(&wsb, "project_lessons", "Project one", &format!("{BODY} project"));
        let ws = t.a.1.clone();
        let mut served = 0;
        for r in crate::api::routes::ROUTES.iter().filter(|r| r.method == "GET") {
            if r.path.contains("/attachments/") || r.path.contains("/media/") || r.path == "/events" || r.path.contains('{') && !r.path.starts_with("/workspaces/{ws}") {
                continue;
            }
            let p = r.path.replace("{ws}", &ws).replace("{t}", "orchestrator").replace("{mid}", "1").replace("{item}", "none").replace("{id}", "none").replace("{pid}", "none");
            if p.contains('{') {
                continue;
            }
            for who in [&c, &star] {
                let (code, _, b) = t.req(who, "GET", &format!("/api/v1{p}{}", if r.path == "/search" { "?q=zq" } else { "" }), "", "").await;
                assert!(!b.contains(BODY), "{p} ({code}) served Brain text: {}", b.chars().take(300).collect::<String>());
                served += usize::from(code == 200);
            }
        }
        assert!(served > 10, "too few routes answered: {served}");
        let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/notes"), "", "").await;
        assert_eq!(code, 200, "{b}");
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!((&v["notes"]["brief"], &v["notes"]["rules"], &v["notes"]["moved_to_brain"]), (&json!(""), &json!(""), &json!(true)), "{b}");
        assert_eq!(v["notes"]["titles"], json!(["Project one"]), "{b}");
        assert!(v["notes"]["tainted"].as_array().is_some_and(|a| a.contains(&json!("titles"))), "agent-written titles are tainted: {b}");
        let (code, _, b) = t.req(&star, "GET", "/api/v1/lessons", "", "").await;
        assert_eq!(code, 200, "{b}");
        let v: Value = serde_json::from_str(&b).unwrap();
        for k in ["lessons", "dev_lessons", "business_lessons"] {
            assert_eq!(v[k], json!(""), "{k}: {b}");
        }
        assert_eq!(v["moved_to_brain"], json!(true), "{b}");
    }

    /// Review LOW (S4): a GET of the lessons or notes never makes a Brain folder.
    #[test]
    fn v1_lessons_and_notes_never_make_a_brain_folder() {
        let (app, ws, _) = v1_test_app();
        let central = app.paths.data_dir.join("brain");
        let wsb = std::path::Path::new(&ws).join(crate::tasks::DIR).join("brain");
        let _ = std::fs::remove_dir_all(&central);
        let _ = std::fs::remove_dir_all(&wsb);
        assert_eq!(app.v1_lessons()["titles"], json!([]));
        app.v1_notes(&ws);
        assert!(!central.exists() && !wsb.exists(), "a GET made a Brain folder");
    }

    /// Brain v2 D12: `titles` are redacted (a saved secret in a lesson title shows as its
    /// name tag), and the lessons about the user are never listed.
    #[test]
    fn v1_titles_redacted() {
        let (app, ws, _) = v1_test_app();
        // The notes are written first (a note holding a saved secret is refused), then the
        // value is saved: a title written before its secret was saved.
        let secret = "tok_v1Titles_93kQ";
        let central = app.brain_central().unwrap();
        lesson_note(&central, "dev_lessons", &format!("Rotate {secret} weekly"), "body");
        lesson_note(&central, "business_lessons", "Invoice on Fridays", "body");
        lesson_note(&central, "lessons", "Likes short replies", "about the user");
        let wsb = crate::brain::Brain::open(&crate::brain::Scope::Workspace(std::path::PathBuf::from(&ws))).unwrap();
        lesson_note(&wsb, "project_lessons", &format!("Project {secret}"), "body");
        // The brief note (a Whole row) is listed by title, never its body.
        wsb.write(&crate::brain::Note { title: "Project brief".into(), kind: crate::brain::Kind::Fact, body: "BRIEF-BODY-TEXT".into(), ..Default::default() }).unwrap();
        app.vault.set(&ws, "V1_TITLE_TOKEN", secret, "approved").unwrap();
        let got = app.v1_lessons();
        let titles: Vec<String> = serde_json::from_value(got["titles"].clone()).unwrap();
        assert_eq!(titles, vec!["Invoice on Fridays".to_string(), "Rotate [secret:V1_TITLE_TOKEN] weekly".to_string()], "{got}");
        let notes = app.v1_notes(&ws);
        assert_eq!(notes["titles"], json!(["Project [secret:V1_TITLE_TOKEN]", "Project brief"]), "{notes}");
        assert!(!notes.to_string().contains("BRIEF-BODY-TEXT"), "{notes}");
        assert!(!got.to_string().contains(secret) && !notes.to_string().contains(secret));
    }
}
