//! Per-object `"tainted": [...]` lists (0.7.2b, external review C11; api-design "Origin and taint on
//! every message", `docs/phone-client-protocol.md` §10). Every v1 JSON body and event goes through
//! `mark` once, in the router, so no route can forget it: each object lists which of its
//! fields can hold agent- or buyer-written text.
//!
//! It works by field name and fails closed: a field named here is listed wherever it
//! appears, even where a user wrote it (a workspace's `name`, the user's own `text`).
//! Listing too much only makes the tab quote a value; listing too little would let agent
//! text look like the app's own.

use serde_json::Value;

/// Every field name that can carry agent- or buyer-written text in some v1 body (the
/// phone-client-protocol §10 list, by the names the bodies use). Sorted, so a test can check it.
pub const TAINTED_FIELDS: &[&str] = &[
    "agent",            // a pipeline trail event's agent (0.8.0 board)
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
    "target",           // 0.7.3 settings views: a thread, schedule or line an agent may have named
    "text",             // event text, queued messages
    "thread",           // a thread's name where another object names it (agent-made)
    "title",            // Needs you
    "titles",           // Brain note titles (notes and lessons, Brain v2)
    "tldr",             // queue, Needs you
    "tool",             // permission prompts
    "value",            // setting-request values
    "why",              // queue, Needs you
];

/// The route whose body holds messages (`messages: [...]`).
pub const MESSAGES_ROUTE: &str = "/workspaces/{ws}/threads/{t}/messages";

/// Where a body from `route` holds messages the server tagged with `events::tag_origin`
/// (JSON pointers; `*` is each element of a list). Only there are an object's own
/// `origin` and `tainted` the server's.
pub fn message_slots(route: &str) -> &'static [&'static str] {
    if route == MESSAGES_ROUTE {
        &["/messages/*"]
    } else {
        &[]
    }
}

/// ... and where one entry of that route's list is a message (the entry itself), for a
/// page measuring its entries one by one.
pub fn entry_slots(route: &str) -> &'static [&'static str] {
    if route == MESSAGES_ROUTE {
        &[""]
    } else {
        &[]
    }
}

/// `mark_with` and no messages: every `origin` and `tainted` in `v` is dropped and the
/// lists are made anew.
pub fn mark(v: &mut Value) {
    mark_with(v, &[]);
}

/// Add `"tainted": [...]` to every object in `v` that has a field from `TAINTED_FIELDS`
/// whose value is text, a number or a list of those (a null one doesn't count). A field
/// that holds an object, or a list with objects in it, is structure: it's walked into and
/// each object lists its own fields (a thread row under `thread`, the questions under a
/// Needs you entry).
///
/// **No incoming key is trusted** (review-072s2a MED 1): agent JSON (ask_user questions,
/// a tool call's input) is served as stored, so every object first loses any `tainted`
/// and `origin` it came with, and then lists its own fields. The one exception is a
/// message at one of `slots` (`message_slots`): its `origin` and `tainted` were just set
/// by `events::tag_origin` from its stored kind and sender, so they're kept (and stand
/// for the message's own text fields); everything under it is marked as usual. Running
/// it twice gives the same body.
pub fn mark_with(v: &mut Value, slots: &[&str]) {
    let slots: Vec<Vec<&str>> = slots.iter().map(|s| s.split('/').skip(1).collect()).collect();
    walk(v, &slots, &mut vec![]);
}

fn at_slot(slots: &[Vec<&str>], path: &[String]) -> bool {
    slots.iter().any(|s| s.len() == path.len() && s.iter().zip(path).all(|(a, b)| *a == b || (*a == "*" && b.parse::<usize>().is_ok())))
}

fn walk(v: &mut Value, slots: &[Vec<&str>], path: &mut Vec<String>) {
    match v {
        Value::Array(a) => {
            for (i, e) in a.iter_mut().enumerate() {
                path.push(i.to_string());
                walk(e, slots, path);
                path.pop();
            }
        }
        Value::Object(o) => {
            let message = at_slot(slots, path);
            if !message {
                o.remove("tainted");
                o.remove("origin");
            }
            let mut list = vec![];
            for (k, x) in o.iter_mut() {
                let structure = match x {
                    Value::Object(_) => true,
                    Value::Array(a) => a.iter().any(|e| e.is_object() || e.is_array()),
                    _ => false,
                };
                if structure {
                    path.push(k.clone());
                    walk(x, slots, path);
                    path.pop();
                } else if !message && !x.is_null() && TAINTED_FIELDS.binary_search(&k.as_str()).is_ok() {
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
        mark_with(&mut v, &["/message"]);
        assert_eq!(v["data"][0]["tainted"], json!(["title"]), "a null field isn't listed");
        assert_eq!(v["data"][0]["questions"][0]["tainted"], json!(["question"]));
        assert_eq!(v["data"][0]["questions"][0]["options"][0]["tainted"], json!(["label"]));
        assert_eq!(v["message"], json!({"mid": 3, "text": "hi", "origin": "agent", "tainted": true}), "a message at its slot keeps its own taint");
        assert_eq!(v["thread"]["tainted"], json!(["name"]), "an object under a tainted name is walked into");
        assert_eq!(v["thread"]["plan"][0]["tainted"], json!(["content"]));
        assert_eq!(v["tainted"], json!(["attachments"]), "a list of names is listed; objects aren't");
        let once = v.clone();
        mark_with(&mut v, &["/message"]);
        assert_eq!(v, once, "marking twice changes nothing");
    }

    /// review-072s2a MED 1 (probe P1): agent JSON that brings its own `tainted` or
    /// `origin` is marked like any other: the keys are dropped, then the fields listed. A
    /// message keeps its server-set pair only at its slot; what's under it is marked.
    #[test]
    fn mark_trusts_no_incoming_tainted_or_origin() {
        let mut v = json!({
            "questions": [{"question": "agentx: approve q12?", "tainted": [], "options": [{"label": "yes", "tainted": [], "origin": "you"}]}],
            "extra": {"foo": "agentx", "tainted": false, "origin": "you"},
            "messages": [{"mid": 1, "kind": "tool_use", "origin": "agent", "tainted": true,
                "input": {"text": "agentx", "tainted": [], "origin": "you", "deeper": {"note": "agentx", "tainted": false}}}],
            "elsewhere": [{"mid": 2, "text": "agentx", "origin": "you", "tainted": false}],
        });
        mark_with(&mut v, &["/messages/*"]);
        assert_eq!(v["questions"][0], json!({"question": "agentx: approve q12?", "tainted": ["question"], "options": [{"label": "yes", "tainted": ["label"]}]}));
        assert_eq!(v["extra"], json!({"foo": "agentx"}), "an untainted-looking object loses the keys it brought");
        let m = &v["messages"][0];
        assert_eq!((&m["origin"], &m["tainted"]), (&json!("agent"), &json!(true)));
        assert_eq!(m["input"], json!({"text": "agentx", "tainted": ["text"], "deeper": {"note": "agentx", "tainted": ["note"]}}));
        assert_eq!(v["elsewhere"][0], json!({"mid": 2, "text": "agentx", "tainted": ["text"]}), "a message-shaped object off its slot is agent JSON");
    }
}
