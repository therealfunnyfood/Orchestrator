"""Per-session token stats from Claude Code transcripts, for measuring agent savings before and after a change
(docs/plan-agent-savings.md §3).

    python -I tools/savings/prefix_stats.py [PROJECTS_DIR] [--days N] [--since ISO-TIME] [--match TEXT] [--json]

PROJECTS_DIR defaults to ~/.claude/projects (one folder per working directory, one *.jsonl per session). Read-only.

Per session: kind (orchestrator, review, rereview, plan-review, packet-review, thread), model, first-call prefix (input +
cache read + cache write of the first API call: everything sent before any tool result), first-call cache-read share,
API calls (deduplicated by message id), totals, and a cost proxy = input + 1.25 x cache write + 0.1 x cache read +
5 x output. The weights are the ones the app uses (src/runner.rs). The proxy compares like with like only within one
model. Grouped by (model, kind): count, medians, p90 and totals.
"""
import argparse
import glob
import json
import os
import re
import statistics
import sys
import time
from datetime import datetime

WEIGHTS = {"input": 1.0, "cache_write": 1.25, "cache_read": 0.1, "output": 5.0}
# usage field -> our name
_FIELDS = {"input_tokens": "input", "cache_creation_input_tokens": "cache_write",
           "cache_read_input_tokens": "cache_read", "output_tokens": "output"}

_REVIEW = re.compile(r"(fresh |diff-only |independent |narrow )*(re-?review|review|plan review)", re.I)
_REVIEWER = re.compile(r"you are (a|the) (fresh )?(re-?)?(plan )?reviewer", re.I)


def first_text(content):
    """The text of a user message's content (a string or a list of blocks)."""
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return " ".join(b.get("text", "") for b in content if isinstance(b, dict))
    return ""


def classify(text):
    """The session kind from its first user message."""
    t = text.strip()
    head = t[:200].lower()
    if head.startswith("[now"):
        return "orchestrator"
    if ".orchestrator/reviews/" in t[:600]:
        return "packet-review"
    if not (_REVIEW.match(head) or _REVIEWER.search(t[:400])):
        return "thread"
    if re.search(r"re-?review", head[:60]):
        return "rereview"
    if "plan review" in head[:60] or "docs/plan" in head[:120]:
        return "plan-review"
    return "review"


def parse_session(lines):
    """One session's stats from its jsonl lines, or None when it has no user message or no API call."""
    text = None
    start = None
    model = None
    # One entry per API call, in order: a message id's lines merge into one call (the largest value per field, since a
    # streamed call can be logged again with its final output count); a line without an id is a call of its own.
    calls = {}
    for n, line in enumerate(lines):
        try:
            j = json.loads(line)
        except (ValueError, TypeError):
            continue
        if not isinstance(j, dict):
            continue
        if start is None and isinstance(j.get("timestamp"), str):
            start = j["timestamp"]
        if j.get("type") == "user" and text is None and not j.get("isMeta"):
            text = first_text((j.get("message") or {}).get("content"))
        if j.get("type") != "assistant":
            continue
        m = j.get("message") or {}
        u = m.get("usage")
        if not isinstance(u, dict) or not u:
            continue
        if model is None:
            model = m.get("model")
        key = m.get("id")
        key = ("id", key) if key is not None else ("line", n)
        got = calls.setdefault(key, dict.fromkeys(_FIELDS.values(), 0))
        for field, name in _FIELDS.items():
            got[name] = max(got[name], u.get(field, 0) or 0)
    if text is None or not calls:
        return None
    first = next(iter(calls.values()))
    tot = {name: sum(c[name] for c in calls.values()) for name in _FIELDS.values()}
    read = first["cache_read"]
    prefix = first["input"] + read + first["cache_write"]

    return {
        "kind": classify(text),
        "model": model or "?",
        "start": start,
        "prefix": prefix,
        "cache_share": (read / prefix) if prefix else 0.0,
        "calls": len(calls),
        **tot,
        "proxy": sum(WEIGHTS[k] * tot[k] for k in WEIGHTS),
    }


def parse_time(s):
    """An ISO time (with Z or an offset) as unix seconds, or None."""
    if not s:
        return None
    try:
        return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


def p90(values):
    v = sorted(values)
    return v[min(len(v) - 1, int(len(v) * 0.9))]


def summarize(rows):
    """{(model, kind): stats} over the sessions in `rows`."""
    groups = {}
    for r in rows:
        groups.setdefault((r["model"], r["kind"]), []).append(r)
    out = {}
    for key, g in sorted(groups.items()):
        out[key] = {
            "n": len(g),
            "prefix_median": statistics.median(r["prefix"] for r in g),
            "prefix_p90": p90([r["prefix"] for r in g]),
            "cache_share_median": round(statistics.median(r["cache_share"] for r in g), 3),
            "calls_median": statistics.median(r["calls"] for r in g),
            "output_median": statistics.median(r["output"] for r in g),
            "proxy_median": statistics.median(r["proxy"] for r in g),
            "proxy_total": sum(r["proxy"] for r in g),
        }
    return out


def collect(root, days=None, since=None, match=None, now=None):
    """Parsed sessions under `root`: files touched within `days`, sessions started at or after `since` (unix), and
    first folders whose name contains `match`."""
    now = time.time() if now is None else now
    rows = []
    for f in glob.glob(os.path.join(root, "*", "*.jsonl")):
        if match and match.lower() not in os.path.basename(os.path.dirname(f)).lower():
            continue
        if days is not None and os.path.getmtime(f) < now - days * 86400:
            continue
        with open(f, encoding="utf-8", errors="replace") as fh:
            r = parse_session(fh)
        if r is None:
            continue
        if since is not None:
            t = parse_time(r["start"])
            if t is None or t < since:
                continue
        rows.append(r)
    return rows


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("root", nargs="?", default=os.path.join(os.path.expanduser("~"), ".claude", "projects"))
    ap.add_argument("--days", type=float, default=7.0, help="only session files changed in the last N days (default 7)")
    ap.add_argument("--since", help="only sessions started at or after this ISO time (e.g. a release time)")
    ap.add_argument("--match", help="only project folders whose name contains this text")
    ap.add_argument("--json", action="store_true", help="print JSON instead of a table")
    a = ap.parse_args(argv)
    since = parse_time(a.since) if a.since else None
    if a.since and since is None:
        ap.error("--since: not an ISO time")
    rows = collect(a.root, a.days, since, a.match)
    s = summarize(rows)
    if a.json:
        print(json.dumps([{"model": m, "kind": k, **v} for (m, k), v in s.items()], indent=1))
        return 0
    print(f"{len(rows)} sessions")
    print("model | kind | n | prefix med | p90 | cache share | calls med | output med | proxy med | proxy total")
    for (m, k), v in s.items():
        print(f"{m} | {k} | {v['n']} | {v['prefix_median']:.0f} | {v['prefix_p90']} | {v['cache_share_median']} | "
              f"{v['calls_median']} | {v['output_median']:.0f} | {v['proxy_median'] / 1e3:.0f}k | {v['proxy_total'] / 1e6:.2f}M")
    return 0


if __name__ == "__main__":
    sys.exit(main())
