//! Per-object `"tainted": [...]` lists (0.7.2b, Atlas C11; api-design "Origin and taint on
//! every message", `docs/atlas-handoff.md` §10). Every v1 JSON body and event goes through
//! `mark` once, in the router, so no route can forget it: each object lists which of its
//! fields can hold agent- or buyer-written text.
//!
//! It works by field name and fails closed: a field named here is listed wherever it
//! appears, even where a user wrote it (a workspace's `name`, the user's own `text`).
//! Listing too much only makes the tab quote a value; listing too little would let agent
//! text look like the app's own.

use serde_json::Value;

/// Every field name that can carry agent- or buyer-written text in some v1 body (the
/// atlas-handoff §10 list, by the names the bodies use). Sorted, so a test can check it.
pub const TAINTED_FIELDS: &[&str] = &[
    "answer",           // a Needs you entry's stored answer
    "attachments",      // queue attachment names
    "brief",            // workspace notes
    "business_lessons", // lessons bodies
    "caption",          // media captions
    "command",          // queue
    "content",          // task list items
    "default_answer",   // Needs you
    "description",      // question option descriptions
    "details",          // Needs you
    "dev_lessons",      // lessons bodies
    "file",             // a queue item's file name (made from its line and summary)
    "header",           // question headers
    "held_items",       // a digest's held texts
    "input",            // permission prompts
    "key",              // a search hit's thread (an agent-made thread name)
    "kill_criteria",    // lines
    "label",            // question option labels
    "last_result",      // schedules
    "lessons",          // lessons bodies
    "line",             // queue, money
    "link",             // Needs you
    "message",          // schedule messages; a batch item's refusal can quote an item
    "name",             // agent-made thread names, line names, inbox/upload names
    "note",             // capacity, money, line and queue notes
    "payload",          // queue
    "playbook",         // lines
    "question",         // question text
    "reason",           // setting-request reasons, schedule reasons
    "recommend",        // queue, Needs you
    "rules",            // workspace notes
    "snippet",          // a search hit's message text
    "steps",            // Needs you
    "summary",          // queue
    "text",             // event text, queued messages
    "thread",           // a thread's name where another object names it (agent-made)
    "title",            // Needs you
    "tldr",             // queue, Needs you
    "tool",             // permission prompts
    "value",            // setting-request values
    "why",              // queue, Needs you
];

/// Add `"tainted": [...]` to every object in `v` that has a field from `TAINTED_FIELDS`
/// whose value is text, a number or a list of those (a null one doesn't count). A field
/// that holds an object, or a list with objects in it, is structure: it's walked into and
/// each object lists its own fields (a thread row under `thread`, the questions under a
/// Needs you entry). An object that already says `tainted` (a message, with its `origin`)
/// is left as it is, whole.
pub fn mark(v: &mut Value) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(mark),
        Value::Object(o) => {
            if o.contains_key("tainted") {
                return;
            }
            let mut list = vec![];
            for (k, x) in o.iter_mut() {
                let structure = match x {
                    Value::Object(_) => true,
                    Value::Array(a) => a.iter().any(|e| e.is_object() || e.is_array()),
                    _ => false,
                };
                if structure {
                    mark(x);
                } else if !x.is_null() && TAINTED_FIELDS.binary_search(&k.as_str()).is_ok() {
                    list.push(Value::String(k.clone()));
                }
            }
            if !list.is_empty() {
                o.insert("tainted".into(), Value::Array(list));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_field_list_is_sorted_and_unique() {
        assert!(TAINTED_FIELDS.windows(2).all(|w| w[0] < w[1]), "binary_search needs it sorted");
    }

    #[test]
    fn mark_lists_text_fields_walks_structure_and_skips_messages() {
        let mut v = json!({
            "data": [{"id": "n1", "title": "t", "why": null, "questions": [{"question": "q", "options": [{"label": "a"}]}]}],
            "message": {"mid": 3, "text": "hi", "origin": "agent", "tainted": true},
            "thread": {"name": "t1", "plan": [{"content": "c", "status": "pending"}]},
            "attachments": ["a.png"],
            "next_cursor": null,
        });
        mark(&mut v);
        assert_eq!(v["data"][0]["tainted"], json!(["title"]), "a null field isn't listed");
        assert_eq!(v["data"][0]["questions"][0]["tainted"], json!(["question"]));
        assert_eq!(v["data"][0]["questions"][0]["options"][0]["tainted"], json!(["label"]));
        assert_eq!(v["message"], json!({"mid": 3, "text": "hi", "origin": "agent", "tainted": true}), "a message keeps its own taint");
        assert_eq!(v["thread"]["tainted"], json!(["name"]), "an object under a tainted name is walked into");
        assert_eq!(v["thread"]["plan"][0]["tainted"], json!(["content"]));
        assert_eq!(v["tainted"], json!(["attachments"]), "a list of names is listed; objects aren't");
    }
}
