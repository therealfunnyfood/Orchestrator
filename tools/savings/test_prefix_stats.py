"""prefix_stats.py on small made-up transcripts in a temp folder (nothing real is read).
    python -I tools/savings/test_prefix_stats.py"""
import contextlib
import io
import json
import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import prefix_stats as ps  # noqa: E402


def user(text, ts="2026-01-02T10:00:00Z", meta=False):
    return json.dumps({"type": "user", "timestamp": ts, "isMeta": meta, "message": {"content": [{"type": "text", "text": text}]}})


def asst(mid, inp, read, write, out, model="model-a"):
    return json.dumps({"type": "assistant", "message": {"id": mid, "model": model, "usage": {
        "input_tokens": inp, "cache_read_input_tokens": read, "cache_creation_input_tokens": write, "output_tokens": out}}})


class Classify(unittest.TestCase):
    def test_kinds(self):
        cases = {
            "[now: Mon] hello": "orchestrator",
            "Fresh review of commit abc (branch x)": "review",
            "Review slice A of the widget": "review",
            "Fresh re-review of docs/plan-x.md rev 4": "rereview",
            "Diff-only re-review #2 of the fix": "rereview",
            "Fresh review of docs/plan-x.md rev 1": "plan-review",
            "Fresh plan review of the thing": "plan-review",
            "You are a fresh reviewer: do a check of x": "review",
            "Read .orchestrator/reviews/rv-3/CONTEXT.md and review it": "packet-review",
            "Build slice B of the widget, then ask for a review": "thread",
            "": "thread",
        }
        for text, kind in cases.items():
            self.assertEqual(ps.classify(text), kind, text)


class ParseSession(unittest.TestCase):
    def test_prefix_calls_dedupe_and_proxy(self):
        lines = [
            "not json",
            json.dumps(["a list, not an object"]),
            user("<meta>", meta=True),
            user("Fresh review of commit abc"),
            asst("m1", 2, 900, 100, 10),
            asst("m1", 2, 900, 100, 10),  # the same API call streamed twice: counted once
            asst("m2", 1, 1000, 50, 20),
            json.dumps({"type": "assistant", "message": {"id": "m3"}}),  # no usage: not a call
        ]
        r = ps.parse_session(lines)
        self.assertEqual(r["kind"], "review", "the first non-meta user message decides the kind")
        self.assertEqual(r["prefix"], 1002)
        self.assertAlmostEqual(r["cache_share"], 900 / 1002)
        self.assertEqual(r["calls"], 2)
        self.assertEqual((r["input"], r["cache_read"], r["cache_write"], r["output"]), (3, 1900, 150, 30))
        self.assertAlmostEqual(r["proxy"], 3 + 0.1 * 1900 + 1.25 * 150 + 5 * 30)
        self.assertEqual(r["model"], "model-a")
        self.assertEqual(r["start"], "2026-01-02T10:00:00Z")

    def test_lines_without_an_id_are_separate_calls(self):
        no_id = json.dumps({"type": "assistant", "message": {"model": "model-a", "usage": {
            "input_tokens": 1, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 0, "output_tokens": 5}}})
        r = ps.parse_session([user("Fresh review of x"), no_id, no_id, no_id])
        self.assertEqual(r["calls"], 3, "each id-less usage line is its own call")
        self.assertEqual((r["cache_read"], r["output"]), (300, 15))
        self.assertEqual(r["prefix"], 101)

    def test_a_repeated_id_keeps_the_largest_value_per_field(self):
        # A streamed call may be logged more than once, and a later line can carry the final output count.
        r = ps.parse_session([user("Fresh review of x"), asst("m1", 2, 900, 100, 3), asst("m1", 2, 900, 100, 40), asst("m2", 1, 1000, 0, 7)])
        self.assertEqual(r["calls"], 2)
        self.assertEqual(r["output"], 47, "m1's final output (40), not its first line's (3)")
        self.assertEqual(r["prefix"], 1002)

    def test_none_without_a_call_or_a_message(self):
        self.assertIsNone(ps.parse_session([user("hi")]))
        self.assertIsNone(ps.parse_session([asst("m1", 1, 1, 1, 1)]))


class Collect(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="prefix-stats-")
        self.addCleanup(shutil.rmtree, self.root, True)
        for folder, name, lines in [
            ("proj-a", "s1.jsonl", [user("Fresh review of x", "2026-01-01T00:00:00Z"), asst("a", 0, 100, 0, 1)]),
            ("proj-a", "s2.jsonl", [user("Fresh review of y", "2026-01-03T00:00:00Z"), asst("b", 0, 300, 0, 1)]),
            ("proj-a", "s3.jsonl", [user("Diff-only re-review of y", "2026-01-03T00:00:00Z"), asst("c", 0, 50, 0, 1, model="model-b")]),
            ("proj-b", "s4.jsonl", [user("[now: x] hi", "2026-01-03T00:00:00Z"), asst("d", 0, 900, 0, 1)]),
        ]:
            os.makedirs(os.path.join(self.root, folder), exist_ok=True)
            with open(os.path.join(self.root, folder, name), "w", encoding="utf-8") as f:
                f.write("\n".join(lines) + "\n")

    def test_since_match_and_groups(self):
        rows = ps.collect(self.root)
        self.assertEqual(len(rows), 4)
        later = ps.collect(self.root, since=ps.parse_time("2026-01-02T00:00:00Z"))
        self.assertEqual(sorted(r["prefix"] for r in later), [50, 300, 900], "sessions started before --since are left out")
        only_a = ps.collect(self.root, match="PROJ-A")
        self.assertEqual(len(only_a), 3, "--match is case-insensitive on the project folder")
        s = ps.summarize(rows)
        self.assertEqual(s[("model-a", "review")]["n"], 2)
        self.assertEqual(s[("model-a", "review")]["prefix_median"], 200)
        self.assertEqual(s[("model-b", "rereview")]["n"], 1, "models are grouped apart")
        self.assertIn(("model-a", "orchestrator"), s)

    def test_days_filter_and_cli(self):
        old = os.path.join(self.root, "proj-a", "s1.jsonl")
        os.utime(old, (1, 1))
        self.assertEqual(len(ps.collect(self.root, days=7)), 3, "a file untouched for longer than --days is skipped")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(ps.main([self.root, "--days", "100000", "--json"]), 0)
        self.assertEqual(len(json.loads(out.getvalue())), 3, "one JSON entry per (model, kind)")
        with self.assertRaises(SystemExit):
            ps.main([self.root, "--since", "not a time"])


if __name__ == "__main__":
    unittest.main()
