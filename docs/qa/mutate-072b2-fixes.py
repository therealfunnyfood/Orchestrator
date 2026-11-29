"""Mutation check for the review-072b2-s1 fixes (0.7.2b slice 1, docs/review-log-api.md): apply one
mutation at a time to a scratch copy of the tree, run the named tests, expect a failure, restore.
R1, R5, R6 and R8 are the reviewer's own mutations. Run from anywhere:
python -I mutate-072b2-fixes.py <copy> [F1 R5 ...]. Never on the worktree itself.
MED 3's mutations are M13 and M25 in mutate-072b2-slice1.py (they mutate the new clip_cut line)."""
import os
import subprocess
import sys

ROOT = sys.argv[1]
ONLY = sys.argv[2:]

M = [
    # MED 1
    ("F1 fixed path words compared undecoded", "src/api/v1.rs",
     "} else if *p != pct_decode(s) {", "} else if p != s {",
     "an_encoded_answer_is_the_answer_route"),
    ("F2 {action} row takes answer (expected to survive: F1 makes it unreachable)", "src/api/v1_intents.rs",
     "    if action == \"answer\" {\n        return Err(err(404, \"not_found\", \"answers go to", "    if false {\n        return Err(err(404, \"not_found\", \"answers go to",
     "an_encoded_answer_is_the_answer_route"),
    # MED 2
    ("F3 need_answer takes entries with questions", "src/app/v1b_app.rs",
     "        if carries_questions(&need.questions) {", "        if false {",
     "a_need_answer_on_an_entry_with_questions_goes_to_the_questions_route"),
    ("F4 carries_questions misses a non-empty array", "src/app/v1b_app.rs",
     "    !(q.is_null() || q.as_array().is_some_and(|a| a.is_empty()))", "    !(q.is_null() || q.is_array())",
     "a_need_answer_on_an_entry_with_questions_goes_to_the_questions_route"),
    # LOW 1
    ("F5 paused worker ignores paused_ok", "src/app.rs",
     "q.iter().position(|m| m.sender == \"you\" || m.paused_ok)", "q.iter().position(|m| m.sender == \"you\")",
     "a_you_handoff_runs_in_a_paused_workspace"),
    ("F6 signed handoff not marked the user's", "src/app/v1b_app.rs",
     "self.handoff_as(key, you.is_some())", "self.handoff_as(key, false)",
     "a_you_handoff_runs_in_a_paused_workspace"),
    ("F7 unsigned handoff marked the user's", "src/app.rs",
     "        self.handoff_as(key, false)\n", "        self.handoff_as(key, true)\n",
     "a_you_handoff_runs_in_a_paused_workspace"),
    # LOW 2 (the reviewer's R5, R6)
    ("R5 need_answer without the chat scope", "src/api/v1_intents.rs",
     "    c.pick(\"chat_op\")?;\n    let w = c.ws_chat()?;", "    c.pick(\"chat_op\")?;\n    let w = c.ws(Scope::Decide, true)?;",
     "every_chat_op_needs_chat_and_decide"),
    ("R6a answer without the chat scope", "src/api/v1_intents.rs",
     "fn op_answer(c: &ICtx) -> R1 {\n    let w = c.ws_chat()?;", "fn op_answer(c: &ICtx) -> R1 {\n    let w = c.ws(Scope::Decide, true)?;",
     "every_chat_op_needs_chat_and_decide"),
    ("R6b edit without the chat scope", "src/api/v1_intents.rs",
     "fn op_edit(c: &ICtx) -> R1 {\n    let w = c.ws_chat()?;", "fn op_edit(c: &ICtx) -> R1 {\n    let w = c.ws(Scope::Decide, true)?;",
     "every_chat_op_needs_chat_and_decide"),
    ("R6c thread_create without the chat scope", "src/api/v1_intents.rs",
     "fn op_thread_create(c: &ICtx) -> R1 {\n    let w = c.ws_chat()?;", "fn op_thread_create(c: &ICtx) -> R1 {\n    let w = c.ws(Scope::Decide, true)?;",
     "every_chat_op_needs_chat_and_decide"),
    # LOW 3 (R1)
    ("R1 kill_all in-lock re-check removed", "src/app/v1b_app.rs",
     "if !ct_eq(intents::kill_all_parts(&ids)[0].as_bytes(), resumes_hash.as_bytes()) {", "if ids.is_empty() && false {",
     "the_resuming_set_is_checked_again_inside_the_write"),
    # LOW 4 (R8)
    ("R8 a non-text field taken as empty", "src/api/intents.rs",
     "            None | Some(Value::Null) if !required => Some(String::new()),\n            _ => None,",
     "            None | Some(Value::Null) if !required => Some(String::new()),\n            _ => Some(String::new()),",
     "typed_questions_refuse_non_text_fields a_question_with_a_numeric_label_is_window_only"),
    # LOW 5
    ("F8 answer checks only the question bytes again", "src/app/v1b_app.rs",
     "        if too_long_for_phone(&n) {\n            return Err(too_long());\n        }\n        Ok(intents::question_hash",
     "        if question_bytes(&qs) > PHONE_HASHED_MAX {\n            return Err(too_long());\n        }\n        Ok(intents::question_hash",
     "too_long_for_phone_is_one_rule_for_every_intent"),
    ("F9 need intent skips the too-long check", "src/app/v1_intents_app.rs",
     "        if super::v1b_app::too_long_for_phone(&n) {", "        if false {",
     "too_long_for_phone_is_one_rule_for_every_intent"),
    ("F10 too_long rule looks at the entry text only", "src/app/v1b_app.rs",
     "    entry_bytes(n) > PHONE_HASHED_MAX || q > PHONE_HASHED_MAX", "    entry_bytes(n) > PHONE_HASHED_MAX && q < usize::MAX",
     "too_long_for_phone_is_one_rule_for_every_intent"),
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
