//! The cut scan (moved from vault.rs in K4b, docs/plan-scrub-sink.md §2.3): every cut of text
//! in the non-test source is `vault::redact_clip` or an exact line on the allowlist, with the
//! reason it can't hold part of a secret [review-wsredact round 2: fail closed, not another
//! hand sweep]. Also the shared line reader of the K4 source scans (`rs_files`, `code_lines`).

use std::path::{Path, PathBuf};

/// The non-test .rs files under `dir`.
pub(super) fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if p.is_dir() {
            rs_files(&p, out);
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(p);
        }
    }
}

/// Whether a one-line item's braces close on its own line (`{` and `}` counted alike).
fn balanced(t: &str) -> bool {
    t.matches('{').count() == t.matches('}').count()
}

/// The code lines of `text` outside `#[cfg(test)]` items and `//` comment lines, with
/// method-chain continuations (a line starting with `.`) joined to the line before.
/// (line number, text) for each.
///
/// A `#[cfg(test)]` item is the rest of the attribute's line (an enum variant, a match arm,
/// a one-line fn), or else the next line that isn't another attribute. It is one line when it
/// ends in `;` or its braces balance; otherwise it runs to the `}` (or `};`, `},`) at the
/// attribute's indent.
/// A line that only looks one-line (a multi-line signature) leaves the rest scanned: the
/// error is toward scanning test code, never toward hiding real code.
pub(super) fn code_lines(text: &str) -> Vec<(usize, String)> {
    const CFG: &str = "#[cfg(test)]";
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<(usize, String)> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim();
        if let Some(rest) = t.strip_prefix(CFG) {
            let indent = &l[..l.len() - l.trim_start().len()];
            let closers = [format!("{indent}}}"), format!("{indent}}};"), format!("{indent}}},")];
            let mut item = rest.trim();
            if item.is_empty() {
                i += 1;
                while lines.get(i).is_some_and(|n| n.trim().starts_with("#[")) {
                    i += 1;
                }
                item = lines.get(i).map_or("", |n| n.trim());
            }
            if item.ends_with(';') || balanced(item) {
                i += 1;
                continue;
            }
            while i < lines.len() && !closers.iter().any(|c| lines[i].trim_end() == c) {
                i += 1;
            }
            i += 1;
            continue;
        }
        if t.starts_with("//") {
            i += 1;
            continue;
        }
        match out.last_mut() {
            Some((_, prev)) if t.starts_with('.') => prev.push_str(t),
            _ => out.push((i + 1, l.to_string())),
        }
        i += 1;
    }
    out
}

/// Whether a format spec in `l` has a precision that can cut a string: `.*`, `.name$`,
/// `.N$`, or a literal precision of 5 or more (floats use `.0`–`.4`).
fn cutting_precision(l: &str) -> bool {
    let mut from = 0;
    while let Some(o) = l[from..].find('{') {
        let open = from + o + 1;
        let Some(c) = l[open..].find(['{', '}']) else { break };
        let close = open + c;
        from = close;
        if l.as_bytes()[close] == b'{' {
            continue;
        }
        let Some((arg, spec)) = l[open..close].split_once(':') else { continue };
        // A format argument (`{}`, `{0:..}`, `{name:..}`) and a spec without spaces, quotes or
        // commas after its fill (any one character before `<`, `^` or `>`: `{t:,<3.40}`):
        // not a struct literal `{ a: x.0 }`.
        let fill = spec.chars().next().filter(|_| spec.chars().nth(1).is_some_and(|c| matches!(c, '<' | '^' | '>'))).map_or(0, char::len_utf8);
        let spec = &spec[fill..];
        if !arg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || spec.contains(|c: char| c.is_whitespace() || c == '"' || c == ',') {
            continue;
        }
        let Some(dot) = spec.find('.') else { continue };
        let p = &spec[dot + 1..];
        if p.starts_with('*') {
            return true;
        }
        let word: String = p.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let after = &p[word.len()..];
        if word.is_empty() {
            continue;
        }
        if after.starts_with('$') {
            return true;
        }
        if word.bytes().all(|b| b.is_ascii_digit()) && !word.parse::<u64>().is_ok_and(|n| n < 5) {
            return true;
        }
    }
    false
}

/// Whether `l` skips or takes part of a `.chars()`/`.char_indices()`/`.bytes()` chain without
/// only counting or testing it (`.count()`, `.all(`, `.any(` after the cut).
fn char_chain_cut(l: &str) -> bool {
    if ![".chars()", ".char_indices()", ".bytes()"].iter().any(|c| l.contains(c)) {
        return false;
    }
    [".skip(", ".skip_while(", ".take_while(", ".rev().take("].iter().any(|op| {
        l.match_indices(op).any(|(at, _)| ![".count()", ".all(", ".any("].iter().any(|end| l[at..].contains(end)))
    })
}

/// Whether `l` cuts something: a range index or `.get` with a range, `.truncate`, `.drain`,
/// `split_at`/`split_off`, a char `take`, `char_indices().nth`, a cutting format precision,
/// or a skip/take on a char chain.
fn is_cut(l: &str) -> bool {
    let range_in = |open: &str, close: char| {
        l.match_indices(open).any(|(at, _)| l[at + open.len()..].split(close).next().is_some_and(|inner| inner.contains("..")))
    };
    range_in("[", ']')
        || range_in(".get(", ')')
        || [".truncate(", ".drain(", ".split_at(", ".split_off(", "char_indices().nth(", "floor_char_boundary("].iter().any(|p| l.contains(p))
        || (l.contains(".chars()") && l.contains(".take("))
        || cutting_precision(l)
        || char_chain_cut(l)
}

/// (file, trimmed line) of every cut in the non-test `files`.
fn cuts(files: &[(String, String)]) -> Vec<(String, String)> {
    files.iter().flat_map(|(rel, text)| code_lines(text).into_iter().filter(|(_, l)| is_cut(l)).map(move |(_, l)| (rel.clone(), l.trim().to_string()))).collect()
}

/// (file under src/, the cut's exact trimmed line, why it's safe). One entry per copy of a line.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("reviews.rs", "buf.truncate(n);", "a UTF-16 path buffer cut to the length the API returned, not free text"),
    // The helper itself.
    ("scrub.rs", "Cut::Chars(n) => match t.char_indices().nth(n) {", "Secrets::clip: cuts text it has just redacted"),
    ("scrub.rs", "(t.char_indices().nth(skip).map_or(t.len(), |(i, _)| i)..t.len(), skip)", "Secrets::clip: cuts text it has just redacted"),
    ("scrub.rs", "Some((at, _)) => (0..at, t[at..].chars().count()),", "Secrets::clip: cuts text it has just redacted"),
    // Image generation: Codex's stderr kept as a rolling tail, cut at a line start; only
    // redact_clip'd text from it is ever shown.
    ("imagegen.rs", "b.drain(..cut);", "rolling stderr tail cut at a line start; shown only through redact_clip"),
    ("imagegen.rs", r#"} else if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {"#, "an image file's magic bytes compared, never shown"),
    // Content pipelines: caps on lists (error messages, file ids), not cuts of text.
    ("pipeline.rs", "e.truncate(MAX_ERRORS);", "caps the number of error lines, each kept whole"),
    ("pipeline.rs", "ids.truncate(MAX_PIPELINES);", "caps how many pipeline files are listed"),
    ("app/pipeline_trail.rs", r#"format!("{}.json", &h[..32])"#, "trail file name: 32 hex characters of a SHA-256"),
    ("app/pipeline_trail.rs", "ev.drain(..ev.len() - MAX_PER_ITEM);", "caps a trail's events per item, each kept whole"),
    ("app/pipeline_trail.rs", "ev.drain(..n.min(ev.len()));", "drops a trail's oldest events for its size cap, each kept whole"),
    // The local-server preflight reads an HTTP status line from loopback; nothing shown.
    ("runner.rs", "head.extend_from_slice(&buf[..n]);", "local preflight: raw response bytes, never shown"),
    ("runner.rs", r#"line.strip_prefix("HTTP/1.").and_then(|r| r.get(2..5)).and_then(|c| c.parse().ok()).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not an HTTP server"))"#, "local preflight: the 3-digit HTTP status code"),
    // The eval's Bash splitter cuts a Vec<char> (no char boundary to split); nothing shown.
    ("local_eval.rs", "(c[from..end.unwrap_or(c.len())].iter().collect(), end)", "eval shell_split: a char-slice cut, only matched against"),
    // The streaming scrubbers: they hold back the tail and redact before sending.
    ("scrub.rs", "let skip = skip_ctx(&e.held[..e.ctx], &buf);", "StreamScrub: the context part of its own held text"),
    ("scrub.rs", "let text = &buf[skip_ctx(&e.held[..e.ctx], &buf)..];", "StreamScrub: the context part of its own held text"),
    ("scrub.rs", "let sent = buf[from..cut].to_string();", "StreamScrub: sends redacted text before the held tail"),
    ("scrub.rs", "e.held = buf[cut..].to_string();", "StreamScrub: keeps the tail of text it redacted"),
    // Search snippets: search_lines redacts each text before snippet() cuts it.
    ("events.rs", "let Some(at) = lower.find(q) else { return one(&text.chars().take(120).collect::<String>()) };", "snippet: its text is redacted in search_lines first"),
    ("events.rs", "let at_chars = lower[..at].chars().count();", "snippet: counts chars before the match (redacted text)"),
    ("events.rs", "let mut s = one(&chars[start..end].iter().collect::<String>());", "snippet: the window around the match (redacted text)"),
    // Hashes, ids, random tokens and codes: no free text in them.
    ("api/v1_routes.rs", "crate::phone::sha256_hex(text).chars().take(16).collect()", "hex prefix of a SHA-256 (event and draft ids)"),
    ("api/v1_routes.rs", r#"Some(g) => format!("{g}-{}", &crate::phone::sha256_hex(&text0)[..8]),"#, "hex prefix of a SHA-256 (event and draft ids)"),
    ("api/v1_routes.rs", "l.truncate(*max);", "cap_embedded: a list of entries cut to its count, not text"),
    ("events.rs", "let epoch: String = crate::phone::sha256_hex(first.trim_end()).chars().take(8).collect();", "hex prefix of a SHA-256 (transcript epoch)"),
    ("app/v1_intents_app.rs", r#"self.audit(&w.path, &format!("REVISION {} of {item_id} drafted {} (original #{}, revision #{})", rev.id, by.words(), &original[..12], &rev.payload_hash[..12]));"#, "hex prefixes of payload hashes in an audit line"),
    ("app.rs", r#"self.audit(&ws, &format!("REVISION {} of {item_id} drafted via phone api (original #{}, revision #{})", rev.id, &original[..12], &rev.payload_hash[..12]));"#, "hex prefixes of payload hashes in an audit line"),
    ("queue.rs", r#"format!("{:x}", h)[..16].to_string()"#, "hex prefix of the audit chain hash"),
    ("app/pipeline_takes.rs", "crate::phone::sha256_hex(&pd::decision_key(ws, pid, item, stage))[..32].to_string()", "hex prefix of a hash: a takes folder name"),
    ("api/clients.rs", "(0..n).map(|_| CROCKFORD[r.random_range(0..32)] as char).collect()", "a random id's alphabet index, not a cut"),
    ("scrub.rs", "let s: String = (0..40).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect();", "an MCP secret's alphabet index, not a cut"),
    ("main.rs", "(0..40).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect()", "a random token's alphabet index, not a cut"),
    ("phone.rs", r#"format!("{}-{}", &chars[..5], &chars[5..])"#, "the 10-char fingerprint of a key, split for display"),
    ("native_allow.rs", "let mut s: String = typed.chars().chain(std::iter::repeat('_')).take(FP_LEN).collect();", "the typed fingerprint code, padded to its length"),
    // Slugs: queue::slug redacts first, and keeps only lowercase ASCII.
    ("app.rs", "crate::queue::slug(&summary).chars().take(30).collect::<String>().trim_end_matches('-')", "a slug of redacted text (queue::slug redacts)"),
    ("inbox.rs", "let s: String = s.chars().take(40).collect();", "a slug of redacted text (queue::slug redacts)"),
    // Parsing: slices between delimiters found in the same text, or fixed formats.
    ("claude_projects.rs", "let after = &rest[i..];", "parsing: from a tag found with find"),
    ("claude_projects.rs", "let header = &after[..open_end];", "parsing: a tag's header"),
    ("claude_projects.rs", "let body = &after[open_end + 1..];", "parsing: after a tag's header"),
    ("claude_projects.rs", r#"let text = body[..close].replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");"#, "parsing: a tag's whole body"),
    ("claude_projects.rs", "rest = &body[close + 10..];", "parsing: after a closing tag"),
    ("claude_projects.rs", r#"let from = t.find("from=\"").map(|i| &t[i + 6..]).and_then(|r| r.find('"').map(|e| r[..e].to_string())).unwrap_or_else(|| "another session".into());"#, "parsing: an attribute value"),
    ("claude_projects.rs", "(Some(a), Some(b)) if b > a => t[a + 6..b].trim().to_string(),", "parsing: an attribute value"),
    ("claude_projects.rs", "out.push_str(&rest[..i]);", "parsing: the text before a tag"),
    ("claude_projects.rs", "match rest[i..].find(&close) {", "parsing: looking for a closing tag"),
    ("claude_projects.rs", "Some(j) => rest = &rest[i + j + close.len()..],", "parsing: after a closing tag"),
    ("claude_projects.rs", "let rest = &line[i + 7..];", "parsing: a JSON field's value"),
    ("claude_projects.rs", r#"let raw = format!("\"{}\"", &rest[..end]);"#, "parsing: a whole JSON string value"),
    ("claude_projects.rs", "let rest = &line[i + 8..];", "parsing: a JSON field's value"),
    ("claude_projects.rs", "last = Some(rest[..end].to_string());", "parsing: a whole JSON string value"),
    ("api/v1.rs", "if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {", "URL decoding: the two hex digits of %XX"),
    ("api/vectors.rs", "let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();", "hex decoding of the test vectors"),
    ("app/clients_app.rs", "let (stamp, rest) = body.split_at(19);", "the fixed-width timestamp of an audit line"),
    ("business.rs", r#"let d = chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()?;"#, "the YYYY-MM-DD of a stored date"),
    ("events.rs", r#"while let Some(nl) = buf[at..].iter().position(|&b| b == b'\n') {"#, "finding line ends in a byte buffer"),
    ("main.rs", r#"String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200")"#, "the bytes read from a health-check response"),
    ("pipeline_decide.rs", "h.update(&buf[..k]);", "output bytes fed to SHA-256, never shown"),
    ("main.rs", "px[i..i + 4].copy_from_slice(if edge { &[255, 255, 255, 255] } else { &[220, 38, 38, 255] });", "one RGBA pixel of the tray icon"),
    ("policy/pathrule.rs", "ok.then(|| &self.names[root.names.len()..])", "path rule: a Vec of path parts below the root, never shown"),
    ("policy/pathrule.rs", "(Parts { drive: (b[0] as char).to_ascii_uppercase(), names: vec![] }, &t[3..])", "path rule: a path after its checked ASCII drive prefix, parsed"),
    ("policy/pathrule.rs", "let short = part.char_indices().any(|(i, c)| c == '~' && part[i + 1..].starts_with(|d: char| d.is_ascii_digit()));", "path rule: the text after a ~ (8.3 check), only matched"),
    ("policy/pathrule.rs", "for mid in &segs[1..segs.len() - 1] {", "path rule: the middle segments of a glob, a Vec of patterns"),
    ("policy/pathrule.rs", "match n[at..end].find(mid) {", "path rule: glob matching between find() boundaries, only matched"),
    ("policy/pathrule.rs", r#"for part in t[3..].split('\\') {"#, "path rule: the root after its checked ASCII drive prefix, parsed"),
    ("policy/pathrule.rs", r#"let (drive, body) = if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' { (Some(&t[..3]), &t[3..]) } else { (None, t.as_str()) };"#, "path rule: a pattern's checked ASCII drive prefix and the rest, parsed"),
    ("phone.rs", r#"(parts[2].trim().into(), parts.get(4..).map(|p| p.join("|")).unwrap_or_default().trim().into(), parts[3].trim().into())"#, "parsing: the pipe-separated fields of a pairing line"),
    // Lists, not text.
    ("api/auth.rs", "v.drain(..extra);", "a Vec of request times"),
    ("api/v1_routes.rs", "hits.truncate(limit);", "a Vec of search hits"),
    ("api/v1_media.rs", "bytes.truncate(now.saturating_sub(a).min(bytes.len() as u64) as usize);", "a media file's range of raw bytes cut at the file's end now, not text"),
    ("app.rs", "hits.truncate(limit);", "a Vec of search hits"),
    ("app.rs", "decided.truncate(40);", "a Vec of decided queue items"),
    ("app.rs", "st.audit.drain(..over);", "a capped Vec (audit lines, alerts, keys, sent pushes, revisions)"),
    ("app.rs", "n.budget_alerts.drain(..over);", "a capped Vec (audit lines, alerts, keys, sent pushes, revisions)"),
    ("app.rs", "n.payment_keys.drain(..over);", "a capped Vec (audit lines, alerts, keys, sent pushes, revisions)"),
    ("app.rs", "st.push_sent.drain(..over);", "a capped Vec (audit lines, alerts, keys, sent pushes, revisions)"),
    ("app.rs", "item.revisions.drain(..over);", "a capped Vec (audit lines, alerts, keys, sent pushes, revisions)"),
    ("app/setreq_app.rs", "st.audit.drain(..over);", "a capped Vec of audit lines"),
    ("app/xws_app.rs", "st.audit.drain(..over);", "a capped Vec of audit lines"),
    ("app/digest_app.rs", r#""held_items": &n.held[start..],"#, "a Vec of held notifications (summary_line redacted each)"),
    ("claude_projects.rs", "events.drain(..skip);", "a Vec of transcript events"),
    ("events.rs", "lines[start..].iter().filter_map(|l| serde_json::from_str(l).ok()).collect()", "a Vec of transcript lines"),
    ("store.rs", "self.recent_workspaces.truncate(12);", "a Vec of workspace paths"),
    ("store.rs", "self.efficiency.drain(..len - 3000);", "a capped Vec of efficiency records"),
    // Prose in prompt constants that happens to contain "[...]".
    ("app.rs", "- Each message starts with the current time ([now: ...]); trust it over times in older messages.", "prompt prose, not code"),
    ("app.rs", "propose_schedule; it runs once the user confirms it. Messages that start with [Scheduled run ...] come from one.", "prompt prose, not code"),
    ("api/v1_preview.rs", "let key = match keys[..] {", "matches the list of frame-key headers (exactly one), not text"),
    ("preview/mac_ssh.rs", "self.buf.drain(..self.buf.len() - keep);", "Splitter: drains a binary JPEG byte buffer, never text"),
    ("preview/mac_ssh.rs", "self.buf.drain(..soi);", "Splitter: drains a binary JPEG byte buffer, never text"),
    ("preview/mac_ssh.rs", "Some(e) if e + 4 <= FRAME_MAX => out.push(self.buf.drain(..e + 4).collect()),", "Splitter: drains a binary JPEG byte buffer, never text"),
    ("preview/mac_ssh.rs", "match self.buf[2..].windows(2).position(|w| w == [0xFF, 0xD9]) {", "Splitter: searches a binary JPEG byte buffer, never text"),
    ("preview/mac_ssh.rs", "match sp.push(&buf[..n]) {", "the bytes ssh just sent, read into a binary buffer, never text"),
    // SW2 B1: path rewrites in the shared-session policy (wired from A2's test-only code).
    ("policy/hook.rs", r#"(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/').then(|| format!("//{}{}", (b[0] as char).to_ascii_lowercase(), s[2..].trim_end_matches('/')))"#, "a drive path rewritten as a permission-rule path, never text"),
    ("policy/pathrule.rs", r#"let full = home.join(t[1..].trim_start_matches('\\'));"#, "drops the ~ of an import token to join it to the home folder; a path, never shown cut"),
    // K4b char-chain rule: a take_while that keeps a prefix, only matched or measured.
    ("local_eval.rs", r#"let name: String = rest.chars().take_while(|x| x.is_alphanumeric() || "-_".contains(*x)).collect();"#, "eval: a parsed command name, only matched against"),
    ("test_scan.rs", "let indent: String = item.chars().take_while(|c| c.is_whitespace()).collect();", "test-only source scan: a line's leading whitespace, never shown"),
    // SW2 A4: the Guest profile's pattern scanner and hold-back (ported from 0.9.0 egress).
    ("scrub/guest.rs", r#"if s[i..].starts_with("-----BEGIN ") {"#, "Guest profile scanner: matches a pattern at an index, never shown cut"),
    ("scrub/guest.rs", r#"let end = s[i..].find("-----END ").and_then(|j| s[i + j + 9..].find("-----").map(|k| i + j + 9 + k + 5));"#, "Guest profile scanner: finds a PEM block's end, never shown cut"),
    ("scrub/guest.rs", "if let Some((p, min)) = PREFIXES.iter().find(|(p, _)| s[i..].starts_with(p)) {", "Guest profile scanner: matches a key prefix, never shown cut"),
    ("scrub/guest.rs", r#"if s[i..].starts_with("eyJ") {"#, "Guest profile scanner: matches a JWT start, never shown cut"),
    ("scrub/guest.rs", "if let Some(k) = KEYWORDS.iter().find(|k| lower[i..].starts_with(*k)) {", "Guest profile scanner: matches a keyword, never shown cut"),
    ("scrub/guest.rs", "out.push_str(&s[at..h.start]);", "Guest profile: copies the text between token matches (already redacted), the matches replaced"),
    ("scrub/guest.rs", "out.push_str(&s[at..]);", "Guest profile: the text after the last token match (already redacted)"),
    ("scrub/guest.rs", r#"let file = b.len() >= i + 5 && b[i..i + 5].eq_ignore_ascii_case(b"file:") && prev.is_none_or(|p| !p.is_ascii_alphanumeric());"#, "Guest profile scanner: matches `file:` bytes, never shown cut"),
    ("scrub/guest.rs", r#"let wsl = b.len() >= i + 5 && &b[i..i + 4] == b"/mnt" && posix(i + 4) && plain_before;"#, "Guest profile scanner: matches `/mnt` bytes, never shown cut"),
    ("scrub/guest.rs", "out.push_str(&s[at..start]);", "Guest profile: copies the text between paths (already redacted), the paths replaced"),
    ("scrub/guest.rs", "out.push_str(&s[at..]);", "Guest profile: the text after the last path (already redacted)"),
    ("scrub/guest.rs", "if let Some(sp) = r[..cut].rfind(|c: char| c.is_ascii_whitespace()).filter(|sp| cut - sp <= HOLD) {", "GuestHold: finds a space to cut after, in redacted text"),
    ("scrub/guest.rs", "self.buf = r[cut..].to_string();", "GuestHold: the held tail of redacted text, kept (not sent) until it can be scrubbed"),
    ("scrub/guest.rs", "unpath(&redact_tokens(&r[..cut]))", "GuestHold: the sent prefix of redacted text, cut where no secret, token or path crosses it"),
];

#[test]
fn every_cut_in_src_is_redact_clip_or_allowlisted() {
    let found = cuts(&super::guard_tests::sources());
    assert!(found.len() > 20, "the scan found almost nothing: {found:?}");
    let (new, stale) = super::guard_tests::unlisted_and_stale(&found, ALLOWED);
    assert!(new.is_empty(), "free text cut without vault::redact_clip (use it, or allowlist the exact line with a reason):\n{}", new.join("\n"));
    assert!(stale.is_empty(), "stale allowlist entries (the exact line is gone):\n{}", stale.join("\n"));
    for (f, l, why) in ALLOWED {
        assert!(why.len() > 10, "{f} {l}: say why the cut is safe");
    }
}

/// The scan's own checks: it sees each kind of cut, joins chains split over lines, and skips
/// test code.
#[test]
fn the_scan_sees_each_kind_of_cut() {
    for l in ["let t: String = s.chars().take(10).collect();", "s.truncate(5);", "&s[..n]", "&s[n..]", "&s[a..b]", "s.get(..4)", "s.split_at(3)", "s.drain(..2)"] {
        assert!(is_cut(l), "{l}");
    }
    for l in ["let v = a[i];", "xs.iter().take(3)", "for i in 0..n {", "format!(\"[{a}]\")"] {
        assert!(!is_cut(l), "{l}");
    }
    let text = "fn a() {\n    let t: String = s\n        .chars()\n        .take(10)\n        .collect();\n}\n#[cfg(test)]\nmod tests {\n    fn b() { s.truncate(1); }\n}\n#[cfg(test)]\nmod more_tests;\n// s.truncate(2) in a comment\nfn c() {}\n";
    let lines = code_lines(text);
    let hits: Vec<&(usize, String)> = lines.iter().filter(|(_, l)| is_cut(l)).collect();
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_eq!(hits[0].0, 2);
    assert!(lines.iter().any(|(_, l)| l == "fn c() {}"), "code after the test module is scanned: {lines:?}");
}

/// K4 gap idioms (plan §2.3 / §4): format precisions that cut a string, skip/take on a char
/// chain (also split over lines), and the counting forms that don't cut.
#[test]
fn the_scan_sees_precision_and_char_chain_cuts() {
    for l in [
        r#"format!("{t:.40}")"#,
        r#"format!("{:.*}", n, t)"#,
        r#"format!("{t:.n$}")"#,
        r#"format!("{:.1$}", t, n)"#,
        r#"format!("{t:>12.5}")"#,
        r#"format!("{: >9.5}", t)"#,
        r#"write!(f, "{0:.9?}", t)"#,
        "let s: String = t.chars().skip(3).collect();",
        "let s: String = t.chars().skip_while(|c| c.is_whitespace()).collect();",
        "let s: String = t.chars().take_while(|c| *c != ':').collect();",
        "let s: String = t.chars().rev().take(4).collect();",
        "let s: Vec<u8> = t.bytes().skip(2).collect();",
        "let s: String = t.char_indices().skip(2).map(|(_, c)| c).collect();",
    ] {
        assert!(is_cut(l), "{l}");
    }
    for l in [
        r#"format!("{x:.2}")"#,
        r#"format!("{:.4} s", secs)"#,
        r#"format!("{:.<10}", t)"#,
        r#"format!("{t}")"#,
        "Foo { a: x.0, b: y.len() }",
        r#"Route { method, auth: Auth::Req, release: "0.7.1", ipc }"#,
        "Gates { five_hour: 0.70, week: 0.60 }",
        "Preset { id: x, w: 430.5 }",
        "let n = t.chars().take_while(|c| *c == ' ').count();",
        "let ok = t.chars().skip(1).all(|c| c.is_ascii_digit());",
        "let ok = t.bytes().skip_while(|b| *b == b' ').any(|b| b == b'#');",
        "let n = xs.iter().skip(2).collect::<Vec<_>>();",
    ] {
        assert!(!is_cut(l), "{l}");
    }
    let split = "fn a() {\n    let s: String = t\n        .chars()\n        .skip(3)\n        .collect();\n}\n";
    let hits: Vec<(usize, String)> = code_lines(split).into_iter().filter(|(_, l)| is_cut(l)).collect();
    assert_eq!(hits.len(), 1, "a split chain is joined and seen: {hits:?}");
}

/// Allowlist entries are exact lines: a listed line doesn't cover a longer line holding it,
/// and a second copy of a listed line is new.
#[test]
fn the_allowlist_matches_exact_lines() {
    let listed = [("a.rs", "&s[..n]", "a reason long enough")];
    let found = cuts(&[("a.rs".to_string(), "fn a() {\n    &s[..n]\n    let x = f(&s[..n]);\n    &s[..n]\n}\n".to_string())]);
    let (new, stale) = super::guard_tests::unlisted_and_stale(&found, &listed);
    assert_eq!(new, ["a.rs: let x = f(&s[..n]);", "a.rs: &s[..n]"]);
    assert!(stale.is_empty());
    let (_, stale) = super::guard_tests::unlisted_and_stale(&found, &[("a.rs", "s[..n]", "a reason long enough")]);
    assert_eq!(stale.len(), 1, "a substring is not a match");
}

/// Review LOW (vault.rs `code_lines`): a one-line `#[cfg(test)]` item ending in `}` is
/// skipped alone; it used to skip on to the next `}` at its indent, hiding real code. Also
/// the attribute on the item's own line, and a second attribute between them.
#[test]
fn one_line_cfg_test_items_hide_only_themselves() {
    let text = "#[cfg(test)]\nfn t() { s.truncate(1); }\nfn real() {\n    s.truncate(2);\n}\n#[cfg(test)] fn u() { s.truncate(3); }\n#[cfg(test)]\n#[allow(dead_code)]\nfn v() { s.truncate(4); }\nfn real2() { s.truncate(5); }\n#[cfg(test)] use x::y;\nenum E {\n    A,\n    #[cfg(test)] B(Vec<u8>),\n    C,\n}\nfn real4() { s.truncate(8); }\n#[cfg(test)]\nmod m {\n    fn w() { s.truncate(6); }\n}\nfn real3() { s.truncate(7); }\n";
    let hits: Vec<String> = code_lines(text).into_iter().filter(|(_, l)| is_cut(l)).map(|(_, l)| l.trim().to_string()).collect();
    assert_eq!(hits, ["s.truncate(2);", "fn real2() { s.truncate(5); }", "fn real4() { s.truncate(8); }", "fn real3() { s.truncate(7); }"]);
    let lines: Vec<String> = code_lines(text).into_iter().map(|(_, l)| l.trim().to_string()).collect();
    assert!(lines.iter().any(|l| l == "C,") && !lines.iter().any(|l| l.contains("B(")), "a variant skips only itself: {lines:?}");
}


/// Review k4b MED (:58): a multi-line `#[cfg(test)]` item closing with `};` or `},` ends
/// there; it used to run on to the next bare `}`, hiding the real code between.
#[test]
fn cfg_test_items_closing_with_semicolon_or_comma_hide_only_themselves() {
    let text = "#[cfg(test)]\nconst X: Foo = Foo {\n    a: 1,\n};\nfn real() {\n    let _ = crate::queue::audit_append(ws, \"\", line);\n}\nenum E {\n    #[cfg(test)]\n    B {\n        x: u8,\n    },\n    C,\n}\nfn real2() {}\n";
    let lines: Vec<String> = code_lines(text).into_iter().map(|(_, l)| l.trim().to_string()).collect();
    assert_eq!(lines, ["fn real() {", "let _ = crate::queue::audit_append(ws, \"\", line);", "}", "enum E {", "C,", "}", "fn real2() {}"]);
}

/// Review k4b MED (:92): any single fill character before `<`, `^` or `>` is a fill, so a
/// cutting precision after it is still seen.
#[test]
fn the_scan_sees_precision_after_any_fill() {
    for l in [r#"format!("{t:,<3.40}")"#, r#"format!("{t:,^8.40}")"#, r#"format!("{t:*^8.40}")"#, r#"format!("{t:.<3.40}")"#, r#"format!("{t:x>9.*}", n)"#] {
        assert!(is_cut(l), "{l}");
    }
    for l in [r#"format!("{t:,<3.2}")"#, r#"format!("{t:*^8}")"#] {
        assert!(!is_cut(l), "{l}");
    }
}
