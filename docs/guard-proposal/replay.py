"""Replay recent Claude Code transcripts through the guard to find false positives (an idea borrowed from another project).
    python -I docs/guard-proposal/replay.py [--days 4] [--dir <projects folder>] [--show-all]
Read-only: it reads the transcript .jsonl files, never writes them, and the guard's log/allow-file are switched off.
Each BLOCK printed here is either a real catch or a false positive; every false positive becomes a pass-case in
test_orch_guard.py before the rule is changed."""
import argparse
import glob
import json
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import orch_guard as g  # noqa: E402

g.log = lambda *a, **k: None                  # never write the real log
g.allow_file_rules = lambda: set()            # never honour a live allow-file: replay shows what a plain call would hit


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--days", type=float, default=4)
    slug = re.sub(r"[^A-Za-z0-9]", "-", os.path.dirname(g.COMMON))      # how Claude Code names a project folder
    ap.add_argument("--dir", default=os.path.join(os.path.expanduser("~"), ".claude", "projects", slug))
    ap.add_argument("--show-all", action="store_true", help="also list calls that pass")
    a = ap.parse_args()
    since = time.time() - a.days * 86400
    seen = blocked = 0
    by_rule = {}
    for path in sorted(glob.glob(os.path.join(a.dir, "**", "*.jsonl"), recursive=True)):
        if os.path.getmtime(path) < since:
            continue
        with open(path, encoding="utf-8", errors="replace") as f:
            for line in f:
                try:
                    entry = json.loads(line)
                except ValueError:
                    continue
                content = (entry.get("message") or {}).get("content")
                if not isinstance(content, list):
                    continue
                for block in content:
                    if not (isinstance(block, dict) and block.get("type") == "tool_use"):
                        continue
                    name = block.get("name", "")
                    if name not in ("Bash", "PowerShell", "Write", "Edit", "MultiEdit", "NotebookEdit"):
                        continue
                    seen += 1
                    code, msg = g.evaluate({"tool_name": name, "tool_input": block.get("input") or {}, "cwd": entry.get("cwd") or ""})
                    if code == 2:
                        blocked += 1
                        rule = msg.split("(", 1)[1].split(":", 1)[0] if "(" in msg else "?"
                        by_rule[rule] = by_rule.get(rule, 0) + 1
                        text = (block.get("input") or {}).get("command") or (block.get("input") or {}).get("file_path") or ""
                        print(f"BLOCK {rule}  {os.path.basename(path)[:8]}  {text.strip()[:140]!r}")
                    elif a.show_all:
                        print(f"pass         {os.path.basename(path)[:8]}")
    print(f"\n{seen} tool calls replayed, {blocked} would be blocked: {by_rule}")


main()
