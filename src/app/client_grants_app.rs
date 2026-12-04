//! Edit access (window only): change a paired client's grants without pairing it again
//! (design §1.3, "Edit access"). Taking a power away applies at once. Adding decide,
//! settings or spend takes the native Allow dialog with the phone's fingerprint typed,
//! exactly as pairing does. Each change writes a `CLIENT_GRANTS` record that binds the new
//! grants; the last record for a client is the one `clients_verify` checks (§1.8).

use super::*;
use crate::api::clients::{self, Client};
use std::collections::BTreeMap;

type Grants = BTreeMap<String, Vec<String>>;

/// Does `new` add any native-Allow scope (decide, settings, spend) to a row that didn't
/// have it? Rows are compared as ticked, so moving a power to another row counts as adding.
fn adds_native(old: &Grants, new: &Grants) -> bool {
    new.iter().any(|(w, s)| {
        s.iter().any(|x| clients::NATIVE_ALLOW_SCOPES.contains(&x.as_str()) && !old.get(w).is_some_and(|o| o.contains(x)))
    })
}

impl App {
    /// The checks every Edit access step runs: a paired, verified, not revoked client and
    /// grants `check_grants` accepts for it. Returns the client, the checked grants and
    /// whether they add a native-Allow scope.
    fn grants_edit_check(&self, id: &str, grants: &Grants) -> Result<(Client, Grants, bool), String> {
        let known: Vec<String> = self.v1_workspaces().into_iter().map(|w| w.id).collect();
        let c = self.v1_client_now(id).ok_or("no such paired client: it may have been revoked")?;
        let grants = clients::check_grants(grants, &known, c.sign_key.is_some())?;
        let adds = adds_native(&c.grants, &grants);
        // A sign_key that never passed the native Allow (paired by paste without these
        // scopes, or before 0.7.2) can't gain them here: the fingerprint is shown in the
        // window, so typing it proves nothing about the phone (external review C3).
        if adds && !c.native_allow {
            return Err(format!("\"{}\" wasn't paired with the native Allow, so it can't get decide, settings or spend here: pair it again by QR to add decide/settings/spend", c.name));
        }
        Ok((c, grants, adds))
    }

    /// What the native Allow dialog shows for an Edit access change (window only), after
    /// the same checks as `client_set_grants`: Some when the change adds decide, settings
    /// or spend; None when it only takes powers away or adds others.
    pub fn client_grants_ask(&self, _seal: &crate::WindowSeal, id: &str, grants: &Grants) -> Result<Option<crate::native_allow::Ask>, String> {
        let (c, grants, adds) = self.grants_edit_check(id, grants)?;
        Ok(adds.then(|| self.allow_ask(&c.name, &c.fingerprint, grants, None, true)))
    }

    /// Edit access (window only: it takes the window's seal). Sets client `id`'s grants to
    /// `grants`. Adding decide, settings or spend needs `allow` from the native dialog for
    /// this client's fingerprint and exactly these grants.
    pub fn client_set_grants(&self, _seal: &crate::WindowSeal, id: &str, grants: &Grants, allow: Option<crate::native_allow::HardwareAllow>) -> Result<Value, String> {
        // One edit at a time, so the records land in the order the grants were saved.
        let _one = self.v1.grants_edit.lock().unwrap_or_else(|e| e.into_inner());
        let (c, grants, adds) = self.grants_edit_check(id, grants)?;
        if adds {
            let a = allow
                .filter(|a| crate::api::auth::ct_eq(a.fingerprint().as_bytes(), c.fingerprint.as_bytes()))
                .ok_or("decide, settings and spend need the phone's fingerprint typed in the native Allow dialog")?;
            // What the dialog showed is what's set.
            if *a.grants() != grants || a.replaces().is_some() {
                return Err("the permissions changed after the Allow window opened: nothing was changed, try again".into());
            }
        }
        if grants == c.grants {
            return Ok(c.public_json());
        }
        let was = c.grants;
        let c = self.grants_write(&c.id, grants)?;
        let json = |g: &Grants| serde_json::to_string(g).unwrap_or_default();
        self.app_audit(&format!("{} name=\"{}\" was={} grants={}", c.grants_line(), c.name, json(&was), json(&c.grants)));
        self.hub.broadcast(json!({"kind": "toast", "text": format!("Access changed for API client \"{}\"", c.name)}));
        self.touch();
        Ok(c.public_json())
    }

    /// Save the new grants under the store's lock, checking the client again first.
    fn grants_write(&self, id: &str, grants: Grants) -> Result<Client, String> {
        let mut st = self.store.lock().unwrap();
        // Recheck: a revoke can land after grants_edit_check (client_revoke doesn't take
        // grants_edit); `unverified` is defence in depth (only startup sets it).
        let x = st.clients.iter_mut().find(|x| x.id == id && x.revoked_at.is_none() && !x.unverified).ok_or("no such paired client: it may have been revoked")?;
        x.grants = grants;
        let x = x.clone();
        st.save();
        Ok(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::clients::tests::{bundle, key};
    use crate::native_allow::HardwareAllow;

    fn g(rows: &[(&str, &[&str])]) -> Grants {
        rows.iter().map(|(w, s)| (w.to_string(), s.iter().map(|x| x.to_string()).collect())).collect()
    }

    /// Pair a phone in `app` through the window's steps (the native Allow stood in for when
    /// the grants need it); its id and fingerprint.
    fn pair_phone(app: &Arc<App>, seed: u8, grants: &Grants) -> (String, String) {
        let line = app.client_enroll_begin(&format!("phone {seed}"), "phone", None).unwrap();
        let ch = line.rsplit(':').next().unwrap().to_string();
        let install = app.store.lock().unwrap().install_id.clone();
        let fp = app.client_enroll_bundle(&bundle(&install, &ch, &key(seed), Some(&key(seed.wrapping_add(100))))).unwrap()["fingerprint"].as_str().unwrap().to_string();
        let allow = clients::needs_native_allow(grants).then(|| HardwareAllow::for_test(&fp, grants, None));
        let id = app.client_enroll_confirm(&fp, grants, allow).unwrap()["id"].as_str().unwrap().to_string();
        (id, fp)
    }

    fn grants_of(app: &Arc<App>, id: &str) -> Grants {
        app.store.lock().unwrap().clients.iter().find(|c| c.id == id).unwrap().grants.clone()
    }

    fn unverified(app: &Arc<App>, id: &str) -> bool {
        app.store.lock().unwrap().clients.iter().find(|c| c.id == id).unwrap().unverified
    }

    /// Close the app and start it again on the same folder (clients_verify runs at start).
    fn restart(app: Arc<App>) -> Arc<App> {
        let paths = app.paths.clone();
        drop(app);
        App::new(paths, "t".repeat(40))
    }

    /// Change state.json while the app is closed, as a program on the PC could.
    fn hand_edit(app: Arc<App>, id: &str, grants: &Grants) -> Arc<App> {
        let paths = app.paths.clone();
        drop(app);
        let p = paths.data_dir.join("state.json");
        let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        for c in state["clients"].as_array_mut().unwrap() {
            if c["id"] == id {
                c["grants"] = json!(grants);
            }
        }
        std::fs::write(&p, state.to_string()).unwrap();
        App::new(paths, "t".repeat(40))
    }

    /// Taking a power away needs no dialog and applies at once; adding decide, settings or
    /// spend needs the native Allow for this phone's fingerprint and exactly these grants.
    #[test]
    fn edit_access_removes_at_once_and_adds_powers_only_through_the_native_allow() {
        let (app, _, ws) = crate::app::v1_test_app();
        let seal = crate::test_seal();
        let wide = g(&[(&ws, &["read", "chat", "decide"])]);
        let (id, fp) = pair_phone(&app, 61, &wide);
        // Remove: no dialog, applied at once, and recorded.
        let narrow = g(&[(&ws, &["read"])]);
        assert!(app.client_grants_ask(&seal, &id, &narrow).unwrap().is_none(), "taking powers away opens no dialog");
        app.client_set_grants(&seal, &id, &narrow, None).unwrap();
        assert_eq!(grants_of(&app, &id), narrow);
        assert!(!app.v1_client_now(&id).unwrap().has(&ws, "chat"));
        let log = std::fs::read_to_string(app.paths.data_dir.join("queue").join("audit.log")).unwrap();
        assert!(log.contains(&format!("CLIENT_GRANTS {id} fp={fp} ")), "no record of the change");
        // Adding chat: what pairing asks for chat (no dialog for a phone already paired).
        let chat = g(&[(&ws, &["read", "chat"])]);
        assert!(app.client_grants_ask(&seal, &id, &chat).unwrap().is_none());
        app.client_set_grants(&seal, &id, &chat, None).unwrap();
        assert_eq!(grants_of(&app, &id), chat);
        // Adding decide: the dialog, and nothing without it.
        let more = g(&[(&ws, &["read", "chat", "decide"])]);
        let ask = app.client_grants_ask(&seal, &id, &more).unwrap().expect("adding decide opens the native Allow");
        assert!(ask.edit && ask.fingerprint == fp && ask.grants == more);
        let text = crate::native_allow::ask_text(&ask);
        assert!(text.starts_with("Change \"phone 61\"") && text.contains("this change"), "{text}");
        assert!(app.client_set_grants(&seal, &id, &more, None).unwrap_err().contains("native Allow"));
        assert!(app.client_set_grants(&seal, &id, &more, Some(HardwareAllow::for_test("ZZZZZ-ZZZZZ", &more, None))).is_err(), "another fingerprint");
        let other = g(&[(&ws, &["read", "chat", "decide", "spend"])]);
        assert!(app.client_set_grants(&seal, &id, &other, Some(HardwareAllow::for_test(&fp, &more, None))).unwrap_err().contains("changed after"), "grants switched after the dialog");
        assert_eq!(grants_of(&app, &id), chat, "a refused edit changed nothing");
        app.client_set_grants(&seal, &id, &more, Some(HardwareAllow::from_ask_for_test(&ask))).unwrap();
        assert_eq!(grants_of(&app, &id), more);
        // Moving decide to "*" adds it there: the dialog again.
        let star = g(&[("*", &["decide"]), (&ws, &["read", "chat"])]);
        assert!(app.client_grants_ask(&seal, &id, &star).unwrap().is_some());
        assert!(app.client_set_grants(&seal, &id, &star, None).is_err());
        // chat on "*" is refused as at pairing (S3), and a revoked client can't be edited.
        assert!(app.client_set_grants(&seal, &id, &g(&[("*", &["chat"])]), None).unwrap_err().contains("per workspace"));
        app.client_revoke(&id, &crate::api::By::window_for_test()).unwrap();
        assert!(app.client_set_grants(&seal, &id, &narrow, None).is_err());
    }

    /// A phone paired without the native Allow (paste, no decide) can't gain decide,
    /// settings or spend by Edit access: it pairs again by QR (external review C3).
    #[test]
    fn a_phone_paired_without_the_native_allow_cant_gain_its_powers_by_edit() {
        let (app, _, ws) = crate::app::v1_test_app();
        let seal = crate::test_seal();
        let (id, fp) = pair_phone(&app, 62, &g(&[(&ws, &["read"])]));
        assert!(!app.v1_client_now(&id).unwrap().native_allow);
        for s in clients::NATIVE_ALLOW_SCOPES {
            let more = g(&[(&ws, &["read", s])]);
            assert!(app.client_grants_ask(&seal, &id, &more).err().unwrap_or_default().contains("pair it again by QR"), "{s}");
            assert!(app.client_set_grants(&seal, &id, &more, Some(HardwareAllow::for_test(&fp, &more, None))).unwrap_err().contains("pair it again by QR"), "{s}");
        }
        // It can still get chat.
        app.client_set_grants(&seal, &id, &g(&[(&ws, &["read", "chat"])]), None).unwrap();
    }

    /// An edit leaves a record clients_verify accepts after a restart; the last record wins,
    /// so a hand-edit back to the wider grants of the pairing record is refused, as is any
    /// other hand-edit. A client paired before Edit access (one CLIENT_ENROLLED) still verifies.
    #[test]
    fn an_edit_survives_restart_and_a_hand_edited_grant_is_still_refused() {
        let (app, _, ws) = crate::app::v1_test_app();
        let wide = g(&[(&ws, &["read", "chat", "decide"])]);
        let (old, _) = pair_phone(&app, 63, &g(&[(&ws, &["read", "chat"])]));
        let (id, _) = pair_phone(&app, 64, &wide);
        let narrow = g(&[(&ws, &["read"])]);
        app.client_set_grants(&crate::test_seal(), &id, &narrow, None).unwrap();
        let app = restart(app);
        assert!(!unverified(&app, &id), "the edit's record didn't verify after a restart");
        assert_eq!(grants_of(&app, &id), narrow);
        assert!(!unverified(&app, &old), "a client paired before Edit access no longer verifies");
        // Back to the pairing's own (wider) grants, by editing state.json: refused.
        let app = hand_edit(app, &id, &wide);
        assert!(unverified(&app, &id), "a hand-edit back to the pairing record's grants passed");
        assert!(!unverified(&app, &old));
        let app = hand_edit(app, &id, &g(&[(&ws, &["read", "stop"])]));
        assert!(unverified(&app, &id), "a hand-edited grant passed");
        // Put back as recorded: it verifies again.
        let app = hand_edit(app, &id, &narrow);
        assert!(!unverified(&app, &id));
    }

    /// review-phone-perms MED: a client added by editing state.json (no enrolment record,
    /// so unverified) can't be edited. An edit would write a CLIENT_GRANTS record binding
    /// it, and it would verify at the next start.
    #[test]
    fn edit_access_refuses_a_hand_added_client() {
        let (app, _, ws) = crate::app::v1_test_app();
        let seal = crate::test_seal();
        let (id, _) = pair_phone(&app, 65, &g(&[(&ws, &["read"])]));
        let mut planted = app.store.lock().unwrap().clients[0].clone();
        planted.id = "c_PLANTED2".into();
        planted.read_key = key(66).1;
        planted.fingerprint = "PLANT-ED002".into();
        app.store.lock().unwrap().clients.push(planted);
        app.clients_verify();
        assert!(unverified(&app, "c_PLANTED2") && !unverified(&app, &id));
        let more = g(&[(&ws, &["read", "chat"])]);
        assert!(app.client_grants_ask(&seal, "c_PLANTED2", &more).is_err(), "the ask step took a hand-added client");
        assert!(app.client_set_grants(&seal, "c_PLANTED2", &more, None).is_err(), "Edit access took a hand-added client");
        let log = std::fs::read_to_string(app.paths.data_dir.join("queue").join("audit.log")).unwrap();
        assert!(!log.contains("CLIENT_GRANTS c_PLANTED2 "), "a record was written for a hand-added client");
        app.clients_verify();
        assert!(unverified(&app, "c_PLANTED2"), "a hand-added client verified after an edit");
    }

    /// The revoke race: a client revoked after grants_edit_check passed (the window's
    /// revoke doesn't wait for an edit) gets no new grants when the edit is saved.
    #[test]
    fn an_edit_saved_after_a_revoke_changes_nothing() {
        let (app, _, ws) = crate::app::v1_test_app();
        let narrow = g(&[(&ws, &["read"])]);
        let (id, _) = pair_phone(&app, 67, &narrow);
        app.client_revoke(&id, &crate::api::By::window_for_test()).unwrap();
        // What client_set_grants does after its check, with the revoke landed in between.
        assert!(app.grants_write(&id, g(&[(&ws, &["read", "chat"])])).is_err());
        assert_eq!(grants_of(&app, &id), narrow, "a revoked client's grants changed");
    }

    /// All permissions: chat on every workspace row, never on "*", every other scope on "*";
    /// a program on this PC gets no native-Allow scope; pairing's check takes both.
    #[test]
    fn all_permissions_gives_chat_on_every_workspace_and_never_on_star() {
        let (app, _, ws) = crate::app::v1_test_app();
        let v = app.clients_json();
        let ids: Vec<String> = app.v1_workspaces().into_iter().map(|w| w.id).collect();
        assert!(ids.contains(&ws));
        for (kind, phone) in [("phone", true), ("pc", false)] {
            let all: Grants = serde_json::from_value(v["all_grants"][kind].clone()).unwrap();
            assert_eq!(all, clients::all_grants(&ids, phone));
            assert!(!all["*"].iter().any(|s| s == "chat"), "{kind}: chat on *");
            for w in &ids {
                assert!(all[w].iter().any(|s| s == "chat"), "{kind}: no chat on {w}");
            }
            for s in clients::SCOPES {
                let native = clients::NATIVE_ALLOW_SCOPES.contains(s);
                assert_eq!(all[&ids[0]].iter().any(|x| x == s), phone || !native, "{kind} {s}");
                assert_eq!(all["*"].iter().any(|x| x == s), *s != "chat" && (phone || !native), "{kind} {s} on *");
            }
            assert_eq!(clients::check_grants(&all, &ids, phone).unwrap(), all, "{kind}");
        }
    }
}
