"""Mutation check for 0.7.2b slice 1 (25 mutations): apply one mutation at a time to a scratch copy, run
the named tests, expect a failure, restore. Run from anywhere: python -I mutate.py <copy>"""
import os
import subprocess
import sys

ROOT = sys.argv[1]
ONLY = sys.argv[2:]

M = [
    ("M1 gate business-only again", "src/app/v1_intents_app.rs",
     "notes(ws).is_some_and(|n| n.phone_decide)", "notes(ws).is_some_and(|n| n.kind == \"business\" && n.phone_decide)",
     "the_decisions_switch_works_in_a_development_workspace"),
    ("M2 set_phone_decide business-only again", "src/app.rs",
     "            return Err(\"phone decisions can only be turned on in the window\".into());\n        }\n",
     "            return Err(\"phone decisions can only be turned on in the window\".into());\n        }\n        if !self.is_business(&ws) {\n            return Err(\"phone decisions are for business workspaces\".into());\n        }\n",
     "the_decisions_switch_works_in_a_development_workspace"),
    ("M3 no upgrade clear", "src/store.rs",
     "                if n.kind != \"business\" {\n                    n.phone_decide = false;", "                if false {\n                    n.phone_decide = false;",
     "the_switch_is_off_after_an_upgrade"),
    ("M4 kind change keeps switch", "src/app.rs",
     "let switch_off = n.kind != new_kind && n.phone_decide;", "let switch_off = false && n.kind != new_kind && n.phone_decide;",
     "a_kind_change_turns_the_switch_off"),
    ("M5 header picks the needs-answer kind", "src/api/v1_intents.rs",
     "if c.app.v1_need_is_alert(&w, id)? {", "if c.h.kind == \"need\" {",
     "the_stored_entry_picks_the_kind_on_the_needs_answer_route"),
    ("M6 header picks the kill-switch kind", "src/api/v1_intents.rs",
     "    if !b.on {\n        return kill_all(c, b);", "    if c.h.kind == \"kill_all\" {\n        return kill_all(c, b);",
     "the_kill_switch_off_needs_decide_on_every_workspace_and_the_right_kind"),
    ("M7 pick() checks nothing", "src/api/v1_intents.rs",
     "        if self.h.kind != kind {\n            return Err(err(401, \"bad_signature\", format!(\"this needs a {kind} intent here",
     "        if false {\n            return Err(err(401, \"bad_signature\", format!(\"this needs a {kind} intent here",
     "the_kill_switch_off_needs_decide_on_every_workspace_and_the_right_kind the_stored_entry_picks"),
    ("M8 permission compare skipped", "src/app/v1b_app.rs",
     "if !ct_eq(sha256_hex(&v.input).as_bytes(), input_hash.as_bytes()) {", "if false && !ct_eq(sha256_hex(&v.input).as_bytes(), input_hash.as_bytes()) {",
     "a_permission_intent_binds_the_preview"),
    ("M9 kill_all compare skipped (check and run)", "src/app/v1b_app.rs",
     "if !ct_eq(self.v1_kill_resumes_hash().as_bytes(), resumes_hash.as_bytes()) {", "if false {",
     "the_kill_switch_off_resumes_exactly_the_signed_set", "if !ct_eq(intents::kill_all_parts(&ids)[0].as_bytes(), resumes_hash.as_bytes()) {", "if false {"),
    ("M10 chat_op answer subject compare skipped", "src/api/v1_intents.rs",
     "if !ct_eq(c.app.v1_question_subject(&w, id)?.as_bytes(), b.subject.as_bytes()) {", "if c.app.v1_question_subject(&w, id).is_err() {",
     "a_chat_op_answer_binds_the_question"),
    ("M11 need_answer subject compare skipped", "src/api/v1_intents.rs",
     "if !ct_eq(c.app.v1_need_answer_subject(&w, id)?.as_bytes(), b.subject.as_bytes()) {", "if c.app.v1_need_answer_subject(&w, id).is_err() {",
     "the_stored_entry_picks_the_kind_on_the_needs_answer_route"),
    ("M12 edit epoch compare skipped", "src/api/v1_intents.rs",
     "if !ct_eq(epoch.as_bytes(), b.subject.as_bytes()) {", "if epoch.is_empty() {",
     "a_chat_op_edit_binds_the_epoch"),
    ("M13 input_clipped from the marker", "src/app/v1b_app.rs",
     "let (preview, clipped) = crate::events::clip_cut(&full);", "let preview = crate::events::clip(&full); let clipped = preview.contains(\"more chars]\");",
     "a_clipped_preview_is_deny_only input_clipped_is_from_the_real_length"),
    ("M25 input_clipped from the raw, unredacted length", "src/app/v1b_app.rs",
     "let (preview, clipped) = crate::events::clip_cut(&full);", "let preview = crate::events::clip(&full); let clipped = full.len() > crate::events::MAX_FIELD;",
     "input_clipped_is_from_the_real_length"),
    ("M14 clipped preview allowable", "src/app/v1b_app.rs",
     "if choice == \"allow\" && v.input_clipped {", "if false && v.input_clipped {",
     "a_clipped_preview_is_deny_only"),
    ("M15 kill_all doesn't pause decisions-off workspaces", "src/app/v1b_app.rs",
     "                    n.outbound_paused = true;\n                    held.push(p.clone());", "                    held.push(p.clone());",
     "the_kill_switch_off_resumes_exactly_the_signed_set"),
    ("M16 kill_all doesn't need decide on *", "src/api/v1_intents.rs",
     "    need(c.client, \"*\", Scope::Decide)?;\n    let hash", "    let hash",
     "the_kill_switch_off_needs_decide_on_every_workspace"),
    ("M17 you chat without the chat scope", "src/api/v1_intents.rs",
     "        need(self.client, &w.id, Scope::Chat)?;\n", "",
     "you_chat_needs_the_chat_scope"),
    ("M18 too_long not enforced on answer", "src/app/v1b_app.rs",
     "        if too_long_for_phone(&n) {\n            return Err(too_long());\n        }\n        Ok(intents::question_hash", "        if false {\n            return Err(too_long());\n        }\n        Ok(intents::question_hash",
     "hashed_fields_are_served_whole_or_marked_too_long"),
    ("M19 too_long not marked", "src/app/v1b_app.rs",
     "        n[\"too_long_for_phone\"] = json!(true);", "",
     "hashed_fields_are_served_whole_or_marked_too_long"),
    ("M20 edit any you message", "src/app/v1_app.rs",
     "let own = |m: &Value| if you { self.v1_own_you(c, key, m) }", "let own = |m: &Value| if you { m[\"sender\"] == \"you\" }",
     "a_chat_op_edit_binds_the_epoch"),
    ("M21 request-auth handoff runs while paused", "src/app/v1b_app.rs",
     "if !you && self.is_paused(&w.path) {", "if false && !you && self.is_paused(&w.path) {",
     "chat_op_thread_create_and_handoff_are_the_users"),
    ("M22 permission prompts not listed", "src/app/v1_app.rs",
     "        out.extend(self.v1_permission_prompts(ws));\n", "",
     "a_permission_prompt_is_listed_and_answered"),
    ("M23 deny reason dropped", "src/app/v1b_app.rs",
     "json!([{\"selected\": [\"Deny\"], \"other\": reason}])", "json!([{\"selected\": [\"Deny\"]}])",
     "a_permission_prompt_is_listed_and_answered"),
    ("M24 chat_op accepted on a second route (router allows chat_op everywhere)", "src/api/routes.rs",
     "        (\"PUT\", \"/kill-switch\") => Some(\"kill_all\"),", "        (\"PUT\", \"/kill-switch\") => Some(\"kill_all\"),\n        (\"POST\", \"/workspaces/{ws}/queue/{item}/decision\") => Some(\"chat_op\"),",
     "chat_signatures_reach_no_other_intent_route"),
]

env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(ROOT, "target"))
results = []
for m in M:
    name, path, old, new, tests = m[:5]
    extra = m[5:]
    if ONLY and not any(name.startswith(o + " ") for o in ONLY):
        continue
    p = os.path.join(ROOT, path)
    orig = open(p, "rb").read()
    text = orig.decode("utf-8")
    nl = "\r\n" if "\r\n" in text else "\n"
    pairs = [(old, new)] + ([(extra[0], extra[1])] if extra else [])
    mutated = text
    ok = True
    for o, n in pairs:
        o, n = o.replace("\n", nl), n.replace("\n", nl)
        if mutated.count(o) != 1:
            results.append((name, f"PATTERN MATCHES {mutated.count(o)} TIMES"))
            ok = False
            break
        mutated = mutated.replace(o, n)
    if not ok:
        continue
    open(p, "wb").write(mutated.encode("utf-8"))
    try:
        failed = False
        for t in tests.split():
            r = subprocess.run(["cargo", "test", "-j4", t, "--", "--test-threads=4"], cwd=ROOT, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=900)
            if r.returncode != 0:
                failed = True
                why = "test failed" if "test result: FAILED" in r.stdout else "DID NOT COMPILE"
                break
        results.append((name, f"KILLED ({why}: {t})" if failed else "SURVIVED"))
    finally:
        open(p, "wb").write(orig)
    print(results[-1], flush=True)

print()
for n, r in results:
    print(f"{r:60}  {n}")
print(f"{sum(r.startswith('KILLED') for _, r in results)} of {len(results)} killed")
