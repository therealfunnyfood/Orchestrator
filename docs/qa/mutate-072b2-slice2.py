"""Mutation check for 0.7.2b slice 2 (docs/handoff-0.7.2b.md): apply one mutation at a time to a
scratch copy of the tree, run the named tests, expect a failure, restore.
Run from anywhere: python -I mutate-072b2-slice2.py <copy> [S1 S5 ...]. Never on the worktree itself."""
import os
import subprocess
import sys

ROOT = sys.argv[1]
ONLY = sys.argv[2:]

M = [
    # part 1: ClientProof<Chat>, chat_intent_only, turn_delta.part
    ("S1 chat_intent_only gate dropped", "src/api/v1.rs",
     "    if authed.client.chat_intent_only && super::routes::chat_needs_intent(route) {",
     "    if false && super::routes::chat_needs_intent(route) {",
     "chat_intent_only_refuses_every_request_auth_chat_write"),
    ("S2 chat_intent_only off by default at pairing", "src/app/clients_app.rs",
     "            let chat_intent_only = pairing.kind == \"phone\";",
     "            let chat_intent_only = false;",
     "chat_intent_only_is_on_for_a_phone_and_off_for_a_program_on_this_pc"),
    ("S3 clients_verify record override dropped", "src/app/clients_app.rs",
     "            if let Some(on) = chat_intent_record(&records, &c.id) {\n                if c.chat_intent_only != on {",
     "            if let Some(on) = chat_intent_record(&records, &c.id).filter(|_| false) {\n                if c.chat_intent_only != on {",
     "chat_intent_only_cant_be_changed_over_the_api_or_in_state_json"),
    ("S4 send still request auth for chat_intent_only", "src/api/routes.rs",
     "    (\"POST\", \"/workspaces/{ws}/threads/{t}/media\"),\n",
     "    (\"POST\", \"/workspaces/{ws}/threads/{t}/media\"),\n    (\"POST\", \"/workspaces/{ws}/threads/{t}/messages\"),\n",
     "chat_intent_only_refuses_every_request_auth_chat_write chat_intent_only_cant_be_changed_over_the_api_or_in_state_json"),
    ("S5 intent_consume takes chat kinds", "src/api/auth.rs",
     "        if CHAT_KINDS.contains(&g.kind.as_str()) {\n            return Err((401, \"bad_signature\", format!(\"a {} intent is chat only\"",
     "        if false {\n            return Err((401, \"bad_signature\", format!(\"a {} intent is chat only\"",
     "a_chat_intent_yields_only_the_chat_proof"),
    ("S6 intent_consume_chat takes other kinds", "src/api/auth.rs",
     "        if !CHAT_KINDS.contains(&g.kind.as_str()) {\n            return Err((401, \"bad_signature\", format!(\"a {} intent isn't a chat intent\"",
     "        if false {\n            return Err((401, \"bad_signature\", format!(\"a {} intent isn't a chat intent\"",
     "a_chat_intent_yields_only_the_chat_proof"),
    ("S7 part not raised on message_start", "src/events.rs",
     "                            *part += 1;\n",
     "                            *part += 0;\n",
     "deltas_carry_their_part_and_n_keeps_rising"),
    # S8 as first written mutated the /ws scrubber (events.rs) and survived the v1 test: that
    # line is the window feed's, guarded by S9's test. The v1 stream's part change is here.
    # review-072s2a MED 4: the v1 stream's scrubber is now TurnScrub::push_part (events.rs).
    ("S8 v1 held tail not kept as context on a part change", "src/events.rs",
     "            e.ctx = e.held.len();\n            e.part = part;",
     "            e.part = part;",
     "deltas_carry_their_part_and_n_keeps_rising a_part_change_keeps_the_old_tail_as_context_for_that_turn_only"),
    ("S10 the v1 stream's scrubber ignores the part", "src/api/v1_events.rs",
     "self.0.push_part(ws, thread, turn, part, n, text, hold,",
     "self.0.push_part(ws, thread, turn, 0 * part, n, text, hold,",
     "deltas_carry_their_part_and_n_keeps_rising"),
    ("S9 /ws held tail not kept as context on a draft reset", "src/events.rs",
     "            if w == ws && t == thread {\n                e.ctx = e.held.len();",
     "            if w == ws && t == thread && false {\n                e.ctx = e.held.len();",
     "a_new_draft_drops_the_old_tail_but_catches_a_secret_across_it"),
    # origin and taint (Atlas C11)
    ("O1 system notices tainted", "src/events.rs",
     "    !matches!(origin, \"you\" | \"system\")", "    !matches!(origin, \"you\")",
     "every_message_says_its_origin_and_taint"),
    ("O2 message_created trusts a stored origin", "src/events.rs",
     "\"origin\": origin_of(&event), \"tainted\"", "\"origin\": event.get(\"origin\").or(event.get(\"sender\")), \"tainted\"",
     "every_message_says_its_origin_and_taint"),
    ("O3 messages page not tagged", "src/api/v1_routes.rs",
     "    page.messages.iter_mut().for_each(crate::events::tag_origin);\n", "",
     "every_message_says_its_origin_and_taint"),
    ("O4 every notice is system", "src/events.rs",
     "        \"notice\" if SYSTEM_NOTICES.contains(&s(\"text\")) => \"system\".into(),", "        \"notice\" => \"system\".into(),",
     "every_message_says_its_origin_and_taint"),
    ("O5 any sender served as it is", "src/events.rs",
     "                None => \"agent\".into(),", "                None => x.into(),",
     "every_message_says_its_origin_and_taint"),
    ("O6 a notice starting with a fixed text is system", "src/events.rs",
     "        \"notice\" if SYSTEM_NOTICES.contains(&s(\"text\")) =>", "        \"notice\" if SYSTEM_NOTICES.iter().any(|n| s(\"text\").starts_with(n)) =>",
     "every_message_says_its_origin_and_taint"),
    # task list (Thread extras)
    ("P1 task list not capped at 50 items", "src/app/v1b_app.rs",
     "        .take(PLAN_ITEMS_MAX)\n", "        .take(usize::MAX)\n",
     "the_task_list_is_served_clipped_and_plan_changed_carries_it"),
    ("P2 task item content not clipped", "src/app/v1b_app.rs",
     "redact_clip(raw, Shape::AsIs, Cut::Bytes(PLAN_ITEM_MAX)) {", "redact_clip(raw, Shape::AsIs, Cut::Bytes(usize::MAX)) {",
     "the_task_list_is_served_clipped_and_plan_changed_carries_it"),
    ("P3 thread rows keep the raw task list", "src/api/v1_routes.rs",
     "    if v.get(\"plan\").is_some() {\n        v[\"plan\"] = crate::app::v1_plan", "    if false {\n        v[\"plan\"] = crate::app::v1_plan",
     "the_task_list_is_served_clipped_and_plan_changed_carries_it"),
    ("P4 plan_changed carries the raw list", "src/app.rs",
     "\"plan\": v1_plan(&items)}));", "\"plan\": items.clone()}));",
     "the_task_list_is_served_clipped_and_plan_changed_carries_it"),
    ("P5 any status served", "src/app/v1b_app.rs",
     ".filter(|s| matches!(*s, \"pending\" | \"in_progress\" | \"completed\")).unwrap_or(\"pending\")", ".unwrap_or(\"pending\")",
     "the_task_list_is_served_clipped_and_plan_changed_carries_it"),
    # instance.json (config::write_atomic)
    ("I1 in-place fallback put back", "src/config.rs",
     "            let _ = std::fs::remove_file(&tmp);\n            return Ok(false);",
     "            let _ = std::fs::remove_file(&tmp);\n            return std::fs::write(path, text).map(|_| false);",
     "a_reader_holding_past_the_budget_leaves_the_old_file_whole"),
    ("I2 retries cut to one", "src/config.rs",
     "        if now >= end {\n            let _ = std::fs::remove_file(&tmp);",
     "        if true {\n            let _ = std::fs::remove_file(&tmp);",
     "a_held_file_is_replaced_once_the_reader_lets_go"),
    ("I3 temp file left when busy", "src/config.rs",
     "            let _ = std::fs::remove_file(&tmp);\n            return Ok(false);",
     "            return Ok(false);",
     "a_reader_holding_past_the_budget_leaves_the_old_file_whole"),
    ("I4 gives up after one busy try", "src/config.rs",
     # (retargeted in the sixth session: the loop moved into Landing::write_until_landed)
     "            if let Some(f) = on_busy.take() {\n                f();\n            }\n            std::thread::sleep(every);\n",
     "            if let Some(f) = on_busy.take() {\n                f();\n            }\n            return Ok(false);\n",
     "a_reader_holding_past_the_budget_leaves_the_old_file_whole"),
    ("I5 written in place, no rename", "src/config.rs",
     "        if replace_file(&tmp, path).is_ok() {\n            return Ok(true);",
     "        if std::fs::write(path, text).is_ok() {\n            let _ = std::fs::remove_file(&tmp);\n            return Ok(true);",
     "a_reader_in_a_loop_never_sees_half_a_file a_reader_holding_past_the_budget_leaves_the_old_file_whole"),
    # revoked_client probe (Atlas red team): one 401 before the signature
    ("R1 revoked told before the signature (request auth)", "src/api/auth.rs",
     "            Some(c) if !c.unverified => Ok((c, h)),\n",
     "            Some(c) if c.revoked_at.is_some() => Err((401, \"revoked_client\", \"revoked\".to_string()).into()),\n            Some(c) if !c.unverified => Ok((c, h)),\n",
     "request_auth_says_the_same_thing_for_every_id_without_its_key"),
    ("R2 revoked told before the signature (intents)", "src/api/auth.rs",
     "            Some(c) if !c.unverified && c.sign_key.is_some() => Ok((c, h)),\n",
     "            Some(c) if c.revoked_at.is_some() => Err((401, \"revoked_client\", \"revoked\".to_string()).into()),\n            Some(c) if !c.unverified && c.sign_key.is_some() => Ok((c, h)),\n",
     "intents_say_the_same_thing_for_every_id_without_its_key"),
    ("R3 stale told before the signature (request auth)", "src/api/auth.rs",
     "            Some(c) if !c.unverified => Ok((c, h)),\n",
     "            Some(c) if !c.unverified && h.ts.parse::<i64>().unwrap() < now as i64 - TS_PAST_S => Err((401, \"stale_ts\", \"stale\".to_string()).into()),\n            Some(c) if !c.unverified => Ok((c, h)),\n",
     "request_auth_says_the_same_thing_for_every_id_without_its_key"),
    ("R4 unknown id keeps its own code", "src/api/auth.rs",
     "            Some(c) if !c.unverified => Ok((c, h)),\n            _ => Err(self.refuse_sig(class, now, None)),",
     "            Some(c) if !c.unverified => Ok((c, h)),\n            None => Err((401, \"unknown_client\", \"no client with that id\".to_string()).into()),\n            _ => Err(self.refuse_sig(class, now, None)),",
     "request_auth_says_the_same_thing_for_every_id_without_its_key"),
    ("R5 an unverified client keeps its own message", "src/api/auth.rs",
     "            Some(c) if !c.unverified => Ok((c, h)),\n",
     "            Some(c) if c.unverified => Err((401, \"unknown_client\", \"this client has no enrolment record\".to_string()).into()),\n            Some(c) if !c.unverified => Ok((c, h)),\n",
     "request_auth_says_the_same_thing_for_every_id_without_its_key"),
    ("R9 no sign_key keeps its own message", "src/api/auth.rs",
     "            Some(c) if !c.unverified && c.sign_key.is_some() => Ok((c, h)),\n",
     "            Some(c) if c.sign_key.is_none() => Err((401, \"bad_signature\", \"this client has no phone key\".to_string()).into()),\n            Some(c) if !c.unverified && c.sign_key.is_some() => Ok((c, h)),\n",
     "intents_say_the_same_thing_for_every_id_without_its_key"),
    ("R6 a revoked id's bad signature skips the bucket", "src/api/auth.rs",
     "            let crossed = c.revoked_at.is_none() && self.bad_sig(&c.id, now) && c.suspect_since.is_none();\n            return Err(self.refuse_sig(class, now,",
     "            let crossed = c.revoked_at.is_none() && self.bad_sig(&c.id, now) && c.suspect_since.is_none();\n            if c.revoked_at.is_some() { return Err((401, \"bad_signature\", SIG_REFUSED.to_string()).into()); }\n            return Err(self.refuse_sig(class, now,",
     "a_revoked_id_is_no_way_around_the_unknown_id_bucket"),
    ("R7 a valid revoked request skips the bucket", "src/api/auth.rs",
     "            let retry_after = self.take(\"?\", class, UNKNOWN_LIMIT, now).err().and_then(|e| e.retry_after);\n            return Err(Refused { refusal: (401, \"revoked_client\"",
     "            let retry_after = None;\n            return Err(Refused { refusal: (401, \"revoked_client\"",
     "a_revoked_id_is_no_way_around_the_unknown_id_bucket"),
    ("R8 the picked kind's refusal has its own message", "src/api/v1_intents.rs",
     "        if self.h.kind != kind {\n            return Err(self.refused_sig());",
     "        if self.h.kind != kind {\n            return Err(err(401, \"bad_signature\", format!(\"this needs a {kind} intent here, not {}\", self.h.kind)));",
     "intents_say_the_same_thing_for_every_id_without_its_key"),
    # per-object tainted lists (Atlas C11)
    ("T1 a field dropped from the list (title)", "src/api/taint.rs",
     "    \"title\",            // Needs you\n", "",
     "every_agent_written_field_is_listed_as_tainted"),
    ("T2 a field dropped from the list (payload)", "src/api/taint.rs",
     "    \"payload\",          // queue\n", "",
     "every_agent_written_field_is_listed_as_tainted"),
    ("T3 router doesn't mark JSON replies", "src/api/v1.rs",
     "        Ok(Reply::Json(status, mut v)) => {\n            super::taint::mark(&mut v);\n",
     "        Ok(Reply::Json(status, mut v)) => {\n",
     "every_agent_written_field_is_listed_as_tainted"),
    ("T4 tagged bodies (state, snapshot) not marked", "src/api/v1_routes.rs",
     "    super::taint::mark(&mut body);\n    let raw = body.to_string();",
     "    let raw = body.to_string();",
     "every_agent_written_field_is_listed_as_tainted"),
    ("T5 events not marked", "src/api/v1_events.rs",
     "                        super::taint::mark(&mut data);\n", "",
     "every_agent_written_field_is_listed_as_tainted"),
    # T6 (an object under a tainted name listed whole instead of walked into) was tried and
    # survives by design: it marks more, never less, so it isn't a guard.
    # install_id in GET /api/v1
    ("N1 install_id not served", "src/api/v1.rs",
     "\"server_time\": crate::store::now() as i64, \"install_id\": install_id,", "\"server_time\": crate::store::now() as i64, \"install_id\": install_id.get(..0),",
     "meta_and_strict_auth"),
    # response caps (fifth session); tests in src/api/v1b2_caps_tests.rs
    ("C1 router cap raised, lists not", "src/api/v1.rs",
     "    if bytes.len() <= RESPONSE_CAP {", "    if bytes.len() <= RESPONSE_CAP * 4 {",
     "every_route_answers_at_most_the_response_cap"),
    ("C2 lists page past max_bytes", "src/api/v1.rs",
     "let budget = self.max_bytes()?.saturating_sub(ENVELOPE_RESERVE);", "let budget = self.max_bytes()?.saturating_sub(ENVELOPE_RESERVE) * 4;",
     "max_bytes_pages_whole_entries_and_always_keeps_the_first every_route_answers_at_most_the_response_cap"),
    ("C3 first entry not kept", "src/api/v1.rs",
     "            if !out.is_empty() && used + n > budget {", "            if used + n > budget {",
     "max_bytes_pages_whole_entries_and_always_keeps_the_first"),
    ("C4 newest page keeps the oldest", "src/api/v1_routes.rs",
     "c.fit(std::mem::take(&mut page.messages), after.is_none())?", "c.fit(std::mem::take(&mut page.messages), false)?",
     "max_bytes_pages_whole_entries_and_always_keeps_the_first"),
    ("C5 message text not clipped", "src/events.rs",
     "                if s.len() > MESSAGE_TEXT_MAX || json_len(s) > MESSAGE_TEXT_ESCAPED_MAX {", "                if false {",
     "a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route"),
    ("C6 text cut before the v1 scrub", "src/events.rs",
     "    crate::vault::redact_clip(&scrub(s), crate::vault::Shape::AsIs", "    crate::vault::redact_clip(s, crate::vault::Shape::AsIs",
     "a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route"),
    ("C7 other message fields not clipped", "src/events.rs",
     "            _ => fields_clipped |= clip_fields(x, scrub),", "            _ => fields_clipped |= false,",
     "a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route"),
    ("C8 escaped size not bounded", "src/events.rs",
     "    let at = escaped_prefix(&head, max_escaped);", "    let at = head.len();",
     "a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route"),
    ("C9 no cap check on ETag'd bodies", "src/api/v1_routes.rs",
     "    super::v1::cap_check(c.app, &format!(\"{} {}\", c.route.method, c.route.path), text.as_bytes())?;\n", "",
     "every_route_answers_at_most_the_response_cap"),
    ("C10 a too-long entry served unclipped", "src/app/v1b_app.rs",
     "        if crate::events::clip_fields(n, scrub) {", "        if false && crate::events::clip_fields(n, scrub) {",
     "too_long_for_phone_is_one_rule_for_every_intent every_route_answers_at_most_the_response_cap"),
    ("C11 entry JSON size not part of too long", "src/app/v1b_app.rs",
     " || n.to_string().len() > PHONE_HASHED_MAX", "",
     "every_route_answers_at_most_the_response_cap"),
    ("C12 GET /needs reads the object as a list (the old bug)", "src/api/v1_routes.rs",
     "        for mut e in n[\"open\"].as_array().cloned().unwrap_or_default() {", "        for mut e in n.as_array().cloned().unwrap_or_default() {",
     "every_route_answers_at_most_the_response_cap"),
    ("C13 text route offset not bounded", "src/api/v1_routes.rs",
     ".filter(|o| *o <= total).ok_or_else", ".filter(|_| true).ok_or_else",
     "a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route"),
    # sixth session: /state's Needs you were the window's workspace's (0.7.1 bug)
    ("W1 /state takes the window's Needs you (the old code)", "src/api/v1_routes.rs",
     "        \"needs\": c.app.needs_json(&w.path), \"schedules\"", "        \"needs\": s[\"needs\"], \"schedules\"",
     "state_serves_its_own_workspaces_needs_not_the_windows"),
    # /state and /snapshot caps
    ("D1 embedded lists not count-capped", "src/api/v1_routes.rs",
     "        if l.len() > *max {\n            l.truncate(*max);", "        if false {\n            l.truncate(*max);",
     "state_and_snapshot_cap_their_lists"),
    ("D2 no byte pass", "src/api/v1_routes.rs",
     "    let limit = RESPONSE_CAP - ENVELOPE_RESERVE;", "    let limit = usize::MAX;",
     "state_and_snapshot_cap_their_lists"),
    ("D3 entry fields not clipped", "src/api/v1_routes.rs",
     "            if crate::events::clip_fields(e, &scrub) {", "            if false {",
     "state_and_snapshot_cap_their_lists"),
    ("D4 no _more flag", "src/api/v1_routes.rs",
     "            p.insert(format!(\"{key}_more\"), json!(true));\n", "",
     "state_and_snapshot_cap_their_lists"),
    ("D5 snapshot not capped", "src/api/v1_routes.rs",
     "    cap_embedded(c, &mut snap, &SNAPSHOT_LISTS);\n", "",
     "state_and_snapshot_cap_their_lists"),
    ("D6 /state rows keep the raw task list", "src/api/v1_routes.rs",
     ".unwrap_or_default().into_iter().map(served_row).collect();", ".unwrap_or_default().into_iter().collect();",
     "state_and_snapshot_cap_their_lists"),
    ("D7 the estimate leaves out the rest of the body", "src/api/v1_routes.rs",
     "    let base = served(body) + 24 * lists.len();", "    let base = 0;",
     "state_and_snapshot_cap_their_lists every_route_answers_at_most_the_response_cap"),
    ("D8 /state not capped", "src/api/v1_routes.rs",
     "    cap_embedded(c, &mut body, &STATE_LISTS);\n", "",
     "state_and_snapshot_cap_their_lists every_route_answers_at_most_the_response_cap"),
    # review-072s2a MED 1: taint::mark trusts no incoming key
    ("T7 incoming tainted kept", "src/api/taint.rs",
     "                o.remove(\"tainted\");\n", "",
     "mark_trusts_no_incoming_tainted_or_origin agent_json_with_its_own_tainted_or_origin_is_marked_anyway"),
    ("T8 incoming origin kept", "src/api/taint.rs",
     "                o.remove(\"origin\");\n", "",
     "mark_trusts_no_incoming_tainted_or_origin agent_json_with_its_own_tainted_or_origin_is_marked_anyway"),
    ("T9 the old skip of an object that says tainted", "src/api/taint.rs",
     "            let message = at_slot(slots, path);\n", "            if o.contains_key(\"tainted\") {\n                return;\n            }\n            let message = at_slot(slots, path);\n",
     "mark_trusts_no_incoming_tainted_or_origin agent_json_with_its_own_tainted_or_origin_is_marked_anyway"),
    ("T10 the messages route keeps no message slot", "src/api/taint.rs",
     "        &[\"/messages/*\"]\n", "        &[]\n",
     "every_message_says_its_origin_and_taint"),
    ("T11 message_created keeps no slot", "src/api/v1_events.rs",
     "if name == \"message_created\" { &[\"\"] } else { &[] }", "&[]",
     "agent_json_with_its_own_tainted_or_origin_is_marked_anyway"),
    ("T12 a page measures messages without their slot", "src/api/v1.rs",
     "super::taint::mark_with(&mut v, super::taint::entry_slots(self.route.path));", "super::taint::mark(&mut v);",
     "every_message_says_its_origin_and_taint"),
    # review-072s2a MED 2: only the user's own sends are "you"
    ("Y1 tell_agent sends as you (the old code)", "src/app/needs_app.rs",
     "sender: crate::events::SENDER_APP_NOTE.into(), paused_ok: true", "sender: \"you\".into(), paused_ok: true",
     "app_notes_and_imported_turns_are_never_you"),
    ("Y2 the app note held in a paused workspace", "src/app/needs_app.rs",
     "sender: crate::events::SENDER_APP_NOTE.into(), paused_ok: true", "sender: crate::events::SENDER_APP_NOTE.into(), paused_ok: false",
     "app_notes_and_imported_turns_are_never_you"),
    ("Y3 imported turns as you (the old code)", "src/claude_projects.rs",
     "\"sender\": crate::events::SENDER_IMPORTED,", "\"sender\": \"you\",",
     "app_notes_and_imported_turns_are_never_you"),
    ("Y4 a new \"you\" in the code", "src/events.rs",
     "pub const NOTICE_STOPPED: &str = \"stopped\";\n", "pub const NOTICE_STOPPED: &str = \"stopped\";\npub const PROBE_YOU: &str = \"you\";\n",
     "every_you_in_the_code_is_listed"),
    # review-072s2a MED 3: chat_intent_only for phones paired before 0.7.2b
    ("M1 no migration (the old code)", "src/app/clients_app.rs",
     "                None if phone_like(c) && c.revoked_at.is_none() => {", "                None if false => {",
     "a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup"),
    ("M2 the migration record isn't read back", "src/app/clients_app.rs",
     " || *r == chat_intent_migrated_line(id) {", " {",
     "a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup"),
    ("M3 the migration overrides the user's off", "src/app/clients_app.rs",
     "            match chat_intent_record(&records, &c.id) {", "            match chat_intent_record(&records, &c.id).filter(|on| *on) {",
     "a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup"),
    ("M4 a program on this PC migrated too", "src/app/clients_app.rs",
     "    c.kind == \"phone\" || c.sign_key.is_some()", "    true",
     "a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup"),
    # review-072s2a LOW: no instance.json write lands after quit removed it
    ("L1 quit doesn't stop the writer", "src/config.rs",
     "        *removed = true;\n", "",
     "no_write_lands_after_quit_removed_the_file"),
    ("L2 the writer doesn't check quit", "src/config.rs",
     "                if *removed {\n                    return Ok(false);\n                }\n", "",
     "no_write_lands_after_quit_removed_the_file"),
    # review-072s2a X7: the source scan (the compile-fail probes are X7d/X7e, run by hand:
    # apply the change, then `cargo test chat_proof_compile_fail -- --ignored`).
    ("X7a a From impl from a chat proof", "src/api/auth.rs",
     "impl ClientProof {\n    /// The same proof with a note added",
     "impl From<ClientProof<Chat>> for String {\n    fn from(p: ClientProof<Chat>) -> String {\n        p.via\n    }\n}\n\nimpl ClientProof {\n    /// The same proof with a note added",
     "client_proof_literals_are_only_the_known_sites"),
    ("X7b a seventh ClientProof literal", "src/api/auth.rs",
     "pub(crate) fn token_only() -> ClientProof {\n",
     "#[allow(dead_code)]\nfn forged() -> ClientProof {\n    ClientProof { via: \"x\".into(), fingerprint: String::new(), kind: ProofKind::Intent, name: String::new(), _use: std::marker::PhantomData }\n}\n\npub(crate) fn token_only() -> ClientProof {\n",
     "client_proof_literals_are_only_the_known_sites"),
    ("X7c a method on every K returning a general proof", "src/api/auth.rs",
     "    /// The paired client's name (\"\" for phones and the shared token).\n",
     "    #[allow(dead_code)]\n    pub fn general(&self) -> ClientProof {\n        token_only()\n    }\n\n    /// The paired client's name (\"\" for phones and the shared token).\n",
     "client_proof_literals_are_only_the_known_sites"),
    # queue item too_large (0.7.2b caps)
    ("Q1 decide (and batch) takes a too-large item", "src/app/v1_intents_app.rs",
     "        if super::v1b_app::queue_item_too_large(i) {\n            return Err(super::v1b_app::item_too_large());\n        }\n        let (hash, payload)",
     "        if super::v1b_app::queue_item_too_large(i) && false {\n            return Err(super::v1b_app::item_too_large());\n        }\n        let (hash, payload)",
     "an_oversized_queue_item_is_too_large_and_refuses_every_intent"),
    ("Q2 revise takes a too-large item", "src/app/v1_intents_app.rs",
     "        if super::v1b_app::queue_item_too_large(i) {\n            return Err(super::v1b_app::item_too_large());\n        }\n        if !ct_eq(",
     "        if super::v1b_app::queue_item_too_large(i) && false {\n            return Err(super::v1b_app::item_too_large());\n        }\n        if !ct_eq(",
     "an_oversized_queue_item_is_too_large_and_refuses_every_intent"),
    ("Q3 done takes a too-large item", "src/app/v1_intents_app.rs",
     "        if super::v1b_app::queue_item_too_large(&item) {",
     "        if super::v1b_app::queue_item_too_large(&item) && false {",
     "an_oversized_queue_item_is_too_large_and_refuses_every_intent"),
    ("Q4 the list doesn't mark too-large items", "src/api/v1_routes.rs",
     "    crate::app::mark_too_large_items(c.app, &w.path, &mut out, &scrub);\n", "",
     "an_oversized_queue_item_is_too_large_and_refuses_every_intent"),
    ("Q5 the limit raised past the response cap", "src/app/v1b_app.rs",
     "    serde_json::to_vec(i).map_or(true, |v| v.len() > PHONE_HASHED_MAX)",
     "    serde_json::to_vec(i).map_or(true, |v| v.len() > 2 * PHONE_HASHED_MAX)",
     "an_oversized_queue_item_is_too_large_and_refuses_every_intent"),
]

env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(ROOT, "target"), ORCH_UI_TESTS="hidden")
results = []
for m in M:
    name, path, old, new, tests = m[:5]
    if ONLY and not any(name.startswith(o + " ") for o in ONLY):
        continue
    p = os.path.join(ROOT, path)
    orig = open(p, "rb").read()
    text = orig.decode("utf-8")
    nl = "\r\n" if "\r\n" in text else "\n"
    o, n = old.replace("\n", nl), new.replace("\n", nl)
    if text.count(o) != 1:
        results.append((name, f"PATTERN MATCHES {text.count(o)} TIMES"))
        print(results[-1], flush=True)
        continue
    open(p, "wb").write(text.replace(o, n).encode("utf-8"))
    try:
        failed = False
        for t in tests.split():
            try:
                r = subprocess.run(["cargo", "test", "-j4", t, "--", "--test-threads=4"], cwd=ROOT, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=900)
            except subprocess.TimeoutExpired:
                # A hang is reported, never counted as killed.
                failed, why = False, "TIMED OUT"
                results.append((name, f"TIMED OUT ({t})"))
                break
            if r.returncode != 0:
                failed = True
                why = "test failed" if "test result: FAILED" in r.stdout else "DID NOT COMPILE"
                break
        if not (results and results[-1][0] == name):
            results.append((name, f"KILLED ({why}: {t})" if failed else "SURVIVED"))
    finally:
        open(p, "wb").write(orig)
    print(results[-1], flush=True)

print()
for n, r in results:
    print(f"{r:60}  {n}")
print(f"{sum(r.startswith('KILLED') for _, r in results)} of {len(results)} killed")
