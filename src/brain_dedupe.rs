//! The duplicate-lesson guard (Brain v2, D17): before a lesson is saved, is it one the Brain
//! already holds? Pure: the callers (`save_lessons`, and `brain_write` with a lesson tag) pass
//! the lessons of the Brain the new one goes to and act on the answer.
//!
//! 1. The same title, compared normalised (lowercase, anything but letters and digits as a
//!    space, spaces collapsed): the same lesson, so the save updates that note.
//! 2. Otherwise word overlap: the Jaccard index of the title-and-body word sets (words of 3+
//!    characters, common words dropped) at or over `NEAR` is a close match, so no new note is
//!    made and the caller names the match.
//!
//! A caller that names the note to update (`supersedes`) gets that note, whatever its title.

use std::collections::BTreeSet;

/// Word overlap at or over which two lessons are the same lesson said twice.
pub const NEAR: f32 = 0.6;

/// Common words that say nothing about what a lesson is about.
const STOP: [&str; 40] = ["the", "and", "for", "are", "but", "not", "our", "your", "with", "this", "that", "from", "have",
    "has", "was", "were", "will", "would", "should", "could", "can", "its", "also", "they", "them", "their", "then",
    "than", "into", "onto", "out", "all", "any", "each", "when", "what", "which", "who", "how", "always"];

/// One lesson already in the Brain: its path, title and body.
pub struct Lesson<'a> {
    pub rel: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Similar {
    /// The same lesson (same title, or the note the caller named): update the note at this path.
    Same(String),
    /// A close match: make no new note; tell the caller which one to update instead.
    Close { rel: String, title: String },
}

/// A title as compared: lowercase, non-alphanumerics as spaces, whitespace collapsed.
pub fn normalise(title: &str) -> String {
    title.chars().map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn words(text: &str) -> BTreeSet<String> {
    normalise(text).split(' ').filter(|w| w.chars().count() >= 3 && !STOP.contains(w)).map(str::to_string).collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(b).count() as f32 / a.union(b).count() as f32
}

/// Is the lesson `title`/`body` one of `existing`? `supersedes` (a path the caller named) wins
/// when it is one of them; a path that isn't falls through to the checks.
pub fn similar_lesson(existing: &[Lesson], title: &str, body: &str, supersedes: Option<&str>) -> Option<Similar> {
    if let Some(s) = supersedes.and_then(|s| existing.iter().find(|l| l.rel == s)) {
        return Some(Similar::Same(s.rel.to_string()));
    }
    let t = normalise(title);
    if !t.is_empty() {
        if let Some(l) = existing.iter().find(|l| normalise(l.title) == t) {
            return Some(Similar::Same(l.rel.to_string()));
        }
    }
    let new = words(&format!("{title}\n{body}"));
    existing.iter()
        .map(|l| (l, jaccard(&new, &words(&format!("{}\n{}", l.title, l.body)))))
        .filter(|(_, s)| *s >= NEAR)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(l, _)| Similar::Close { rel: l.rel.to_string(), title: l.title.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brain() -> Vec<Lesson<'static>> {
        vec![
            Lesson { rel: "gotchas/thread-limit.md", title: "THREAD LIMIT (12-07)", body: "max 6 worker threads across every workspace, orchestrators excluded" },
            Lesson { rel: "facts/shorthand.md", title: "Talks in shorthand", body: "the user writes short messages and expects the gist to be understood" },
        ]
    }

    #[test]
    fn dedupe_exact_duplicate_updates_not_creates() {
        // Case, punctuation and spacing don't make a title new.
        let got = similar_lesson(&brain(), "thread  limit 12-07", "a new wording about worker threads", None);
        assert_eq!(got, Some(Similar::Same("gotchas/thread-limit.md".into())));
    }

    #[test]
    fn dedupe_near_duplicate_refused_with_title() {
        let got = similar_lesson(&brain(), "Worker cap", "max 6 worker threads across every workspace (orchestrators excluded)", None);
        assert_eq!(got, Some(Similar::Close { rel: "gotchas/thread-limit.md".into(), title: "THREAD LIMIT (12-07)".into() }));
    }

    #[test]
    fn dedupe_genuinely_new_lesson_created() {
        assert_eq!(similar_lesson(&brain(), "Release notes", "write release notes in plain words, newest first", None), None);
        // Sharing a few words (threads, workspace) isn't enough.
        assert_eq!(similar_lesson(&brain(), "Idle threads", "close idle worker threads at the end of the day in each workspace", None), None);
        assert_eq!(similar_lesson(&[], "Anything", "at all", None), None);
    }

    #[test]
    fn dedupe_supersedes_updates_named_note() {
        let got = similar_lesson(&brain(), "Brand new title", "nothing like the other note", Some("facts/shorthand.md"));
        assert_eq!(got, Some(Similar::Same("facts/shorthand.md".into())));
        // A path that isn't a lesson here doesn't win: the normal checks run.
        assert_eq!(similar_lesson(&brain(), "Brand new title", "nothing like the other note", Some("facts/none.md")), None);
    }
}
