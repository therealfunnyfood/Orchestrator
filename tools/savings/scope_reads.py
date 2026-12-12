"""Out-of-scope reads by builder threads, measured from Claude Code transcripts (docs/plan-icm-medium.md, item R).

    python -I tools/savings/scope_reads.py PROJECTS_DIR WORKSPACE_ROOT [--days N] [--json]

PROJECTS_DIR holds one folder per working directory, with one *.jsonl transcript per session (usually
~/.claude/projects). WORKSPACE_ROOT is the workspace whose orchestrator spawned the threads: its
`.orchestrator/tasks/task-N-S.md` files hold the declared file sets. Read-only; nothing is written.

How it works:
1. In every transcript, find `spawn_thread` calls that carry a `subtask` (task-N-S) and a `task` brief.
2. The thread's session is the one whose first user message starts with that brief.
3. In that session's main conversation (not a sub-agent's: no sidechain, no parent_tool_use_id) count every
   `Read`, `Grep` and `Glob` call and the size of its result (~tokens = characters / 4).
4. A call is in scope when its target is covered by a `## Files` entry of the subtask file, or is under
   `.orchestrator/` (the subtask file itself, the task log). A Grep or Glob aimed at a folder (or at the whole
   tree) is in scope when the folder covers or contains a declared file, so only searches that miss every declared
   file count as out of scope.
Absolute paths are made relative to the thread's root: the shortest of the workspace root, the spawn `cwd` and
the absolute paths named in the brief (a worktree) that is a prefix of the path.

The `## Files` entry rules copy `FileRange` in src/tasks.rs (plan W): the head is a backtick-quoted path (plus the text
glued to its closing backtick, as in `docs/x y`/ or `My Notes`:3-4) or the text
up to the first whitespace (a trailing `,` or `;` trimmed); a trailing `:120-180` range is dropped; the path must
be relative without `..`; it is a path when it holds only letters, digits and `/\\._-` (and spaces, which only a
backtick-quoted path can hold, as in `docs/my notes.md`:3-4) and has a `/`, `\\` or `.`, is the
whole entry, or is followed by a `(` note; anything else is free text and is ignored. A trailing `/` or `\\` marks a
folder that covers its files. Paths compare lower-case with forward slashes. A `(read-only` note changes nothing here:
a read-only file is a file the thread may read.

Output per thread: calls and ~tokens in and out of scope. Then the median per-thread out-of-scope share of read tokens
and the pooled share. Decision rule (the plan): a median share of 30% or more means plan better briefs or count it
in the app; below that, close the item.
"""
import argparse
import glob
import json
import os
import re
import statistics
import sys
import time

TOOLS = ("Read", "Grep", "Glob")
# A space is allowed, but only a backtick-quoted head can hold one: an unquoted head stops at the first whitespace.
_PATH_CHARS = re.compile(r"^[A-Za-z0-9/\\._ -]+$")
_ABS = re.compile(r"[A-Za-z]:[\\/][^\s\"'`,;()<>|*?]+")


def first_text(content):
    """The text of a user message's content (a string or a list of blocks)."""
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return " ".join(b.get("text", "") for b in content if isinstance(b, dict) and b.get("type", "text") == "text")
    return ""


def norm(path):
    """Forward slashes, no `.` parts, lower case, no trailing slash (the key() of src/tasks.rs)."""
    parts = [p for p in path.replace("\\", "/").split("/") if p not in ("", ".")]
    return "/".join(parts).lower()


def parse_entry(entry):
    """One `## Files` entry -> (key, is_folder), or None for free text and refused paths."""
    s = " ".join(entry.split())
    if not s:
        return None
    m = re.match(r"^`([^`]*)`(.*)$", s)
    if m:  # W: the text after the closing backtick, up to the next space, is joined onto the quoted path
        tail, _, rest = m.group(2).partition(" ")
        head = m.group(1) + tail
    else:
        head, _, rest = s.partition(" ")
        head = head.rstrip(",;")
    path = head
    m = re.match(r"^(.*):([0-9,\-]+)$", head)
    if m:
        path = m.group(1)
    elif ":" in head:  # a drive or other colon that isn't a range: refused as absolute
        return None
    if not path or path.startswith(("/", "\\")) or re.match(r"^[A-Za-z]:", path):
        return None
    if ".." in path.replace("\\", "/").split("/"):
        return None
    if not _PATH_CHARS.match(path):
        return None
    if not (("/" in path or "\\" in path or "." in path) or not rest or rest.startswith("(")):
        return None
    k = norm(path)
    return (k, True) if path.endswith(("/", "\\")) and k else ((k, False) if k else None)


def declared_files(subtask_text):
    """The (key, is_folder) entries of a subtask file's `## Files` section."""
    out, inside = [], False
    for line in subtask_text.splitlines():
        if line.startswith("## "):
            inside = line[3:].strip() == "Files"
            continue
        if inside and line.startswith("- "):
            e = parse_entry(line[2:])
            if e:
                out.append(e)
    return out


def covers(entry, key):
    k, folder = entry
    return k == key or (folder and key.startswith(k + "/"))


def contains(entry, key):
    """The entry is the key itself or lies under it (key '' is the whole tree)."""
    return key == "" or entry[0] == key or entry[0].startswith(key + "/")


def in_scope(files, key, search):
    if key == ".orchestrator" or key.startswith(".orchestrator/"):
        return True
    if any(covers(e, key) for e in files):
        return True
    return search and any(contains(e, key) for e in files)


def relative(path, roots):
    """`path` relative to the shortest root that is a prefix of it, as a key, or None when no root contains it."""
    p = path.replace("\\", "/").rstrip("/")
    best = None
    for r in roots:
        rr = r.replace("\\", "/").rstrip("/")
        if (p.lower() == rr.lower() or p.lower().startswith(rr.lower() + "/")) and (best is None or len(rr) < len(best)):
            best = rr
    if best is None:
        return None
    return norm(p[len(best):])


def read_jsonl(path):
    out = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            try:
                j = json.loads(line)
            except ValueError:
                continue
            if isinstance(j, dict):
                out.append(j)
    return out


def blocks(j):
    c = (j.get("message") or {}).get("content")
    return [b for b in c if isinstance(b, dict)] if isinstance(c, list) else []


def result_chars(block):
    c = block.get("content")
    if isinstance(c, str):
        return len(c)
    if isinstance(c, list):
        return sum(len(b.get("text", "")) for b in c if isinstance(b, dict))
    return 0


def spawns(lines):
    """(subtask, task text, cwd) for each spawn_thread call carrying a subtask."""
    out = []
    for j in lines:
        if j.get("type") != "assistant":
            continue
        for b in blocks(j):
            i = b.get("input")
            if b.get("type") == "tool_use" and b.get("name", "").endswith("spawn_thread") and isinstance(i, dict) \
                    and i.get("subtask") and i.get("task"):
                out.append((str(i["subtask"]).strip(), str(i["task"]), str(i.get("cwd") or "")))
    return out


def session_first_text(lines):
    for j in lines:
        if j.get("type") == "user" and not j.get("isMeta"):
            return first_text((j.get("message") or {}).get("content")).strip()
    return None


def count_session(lines, files, roots):
    """In/out counts and ~tokens of the main conversation's Read/Grep/Glob calls."""
    calls = {}
    for j in lines:
        if j.get("type") != "assistant" or j.get("isSidechain") or j.get("parent_tool_use_id"):
            continue
        for b in blocks(j):
            if b.get("type") == "tool_use" and b.get("name") in TOOLS and isinstance(b.get("input"), dict):
                calls[b.get("id")] = (b["name"], b["input"])
    r = {"in_calls": 0, "out_calls": 0, "in_tokens": 0, "out_tokens": 0, "out_paths": []}
    seen = set()
    for j in lines:
        if j.get("type") != "user" or j.get("isSidechain") or j.get("parent_tool_use_id"):
            continue
        for b in blocks(j):
            tid = b.get("tool_use_id")
            if b.get("type") != "tool_result" or tid not in calls or tid in seen:
                continue
            seen.add(tid)
            name, inp = calls[tid]
            target = inp.get("file_path") if name == "Read" else inp.get("path")
            if not target:
                key = ""  # no path: the tool's working folder, i.e. the thread's root
            else:
                key = relative(str(target), roots) if re.match(r"^([A-Za-z]:)?[\\/]", str(target)) else norm(str(target))
            tokens = result_chars(b) // 4
            ok = key is not None and in_scope(files, key, name != "Read")
            r["in_calls" if ok else "out_calls"] += 1
            r["in_tokens" if ok else "out_tokens"] += tokens
            if not ok:
                r["out_paths"].append(str(target))
    return r


def run(projects, workspace, days=None):
    sessions = []  # (first text, lines)
    transcripts = []
    cutoff = time.time() - days * 86400 if days else None
    for f in glob.glob(os.path.join(projects, "*", "*.jsonl")):
        if cutoff and os.path.getmtime(f) < cutoff:
            continue
        lines = read_jsonl(f)
        transcripts.append(lines)
        t = session_first_text(lines)
        if t:
            sessions.append((t, lines))
    threads, seen = [], set()
    for lines in transcripts:
        for subtask, task, cwd in spawns(lines):
            if (subtask, task) in seen:
                continue
            seen.add((subtask, task))
            sf = os.path.join(workspace, ".orchestrator", "tasks", subtask + ".md")
            if not os.path.isfile(sf):
                continue
            match = [ls for t, ls in sessions if t.startswith(task.strip())]
            if not match:
                continue
            with open(sf, encoding="utf-8", errors="replace") as f:
                files = declared_files(f.read())
            roots = [workspace] + ([cwd] if cwd else []) + _ABS.findall(task)
            roots = [x.rstrip(".") for x in roots]
            r = count_session(match[0], files, roots)
            r.update(subtask=subtask, declared=len(files))
            threads.append(r)
    return threads


def share(r):
    t = r["in_tokens"] + r["out_tokens"]
    return r["out_tokens"] / t if t else None


def summarize(threads):
    shares = [s for s in map(share, threads) if s is not None]
    out = sum(r["out_tokens"] for r in threads)
    tot = out + sum(r["in_tokens"] for r in threads)
    return {"threads": len(threads), "with_reads": len(shares),
            "median_share": statistics.median(shares) if shares else None,
            "pooled_share": out / tot if tot else None,
            "median_out_tokens": statistics.median([r["out_tokens"] for r in threads]) if threads else None}


def pct(x):
    return "n/a" if x is None else f"{x * 100:.0f}%"


def main(argv=None):
    ap = argparse.ArgumentParser(description="Out-of-scope reads by builder threads, from transcripts.")
    ap.add_argument("projects", help="the projects folder (one folder per working directory, *.jsonl sessions)")
    ap.add_argument("workspace", help="the workspace root holding .orchestrator/tasks/")
    ap.add_argument("--days", type=int, help="only transcripts changed in the last N days")
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args(argv)
    threads = run(a.projects, a.workspace, a.days)
    s = summarize(threads)
    if a.json:
        print(json.dumps({"threads": threads, "summary": s}, indent=1))
        return 0
    print(f"{'subtask':12} {'files':>5} {'in':>5} {'out':>5} {'in~tok':>9} {'out~tok':>9} {'out share':>9}")
    for r in sorted(threads, key=lambda r: r["subtask"]):
        print(f"{r['subtask']:12} {r['declared']:>5} {r['in_calls']:>5} {r['out_calls']:>5} {r['in_tokens']:>9} "
              f"{r['out_tokens']:>9} {pct(share(r)):>9}")
    print(f"\nthreads {s['threads']} (with reads {s['with_reads']}); median out-of-scope share {pct(s['median_share'])}, "
          f"pooled {pct(s['pooled_share'])}; median out ~tokens {s['median_out_tokens']}")
    if s["median_share"] is not None:
        print("decision (>= 30% median): " + ("plan better briefs or an in-app counter" if s["median_share"] >= 0.3 else "close the item"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
