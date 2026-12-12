"""scope_reads.py on small made-up transcripts and a subtask file in a temp folder (nothing real is read).
    python -I tools/savings/test_scope_reads.py"""
import contextlib
import io
import json
import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import scope_reads as sr  # noqa: E402

WT = "C:\\wt\\build"


def user(text):
    return json.dumps({"type": "user", "message": {"content": [{"type": "text", "text": text}]}})


def use(tid, tool, **inp):
    return json.dumps({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": tid, "name": tool, "input": inp}]}})


def result(tid, text, **extra):
    d = {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "content": text}]}}
    d.update(extra)
    return json.dumps(d)


class Entries(unittest.TestCase):
    def test_entry_rules(self):
        p = sr.parse_entry
        self.assertEqual(p("src/a.rs"), ("src/a.rs", False))
        self.assertEqual(p("src/A.rs:120-180"), ("src/a.rs", False))
        self.assertEqual(p("a.rs:1-9,"), ("a.rs", False))
        self.assertEqual(p("src/needs.rs:21-30, :308-319 (read-only: x)"), ("src/needs.rs", False))
        self.assertEqual(p("`src/a.rs` (read-only)"), ("src/a.rs", False))
        self.assertEqual(p("`my dir/a b.rs` (read-only)"), ("my dir/a b.rs", False))  # a space is fine when quoted
        self.assertEqual(p("`docs/my notes.md`:3-4 (read-only)"), ("docs/my notes.md", False))
        self.assertEqual(p("`docs/My Notes/`"), ("docs/my notes", True))
        self.assertIsNone(p("my notes.md (read-only)"))  # unquoted: the head is `my`, which isn't a path: free text
        self.assertIsNone(p("my notes.md"))
        # W joins the text after the closing backtick (up to the next space) onto the quoted path, then splits the range
        self.assertEqual(p("`My Notes`:3-4"), ("my notes", False))
        self.assertEqual(p("`My Notes`:3-4 (read-only)"), ("my notes", False))
        self.assertEqual(p("`docs/x y`/"), ("docs/x y", True))
        self.assertEqual(p("`docs/x y`/ (read-only)"), ("docs/x y", True))
        self.assertEqual(p("`docs/x y`.md"), ("docs/x y.md", False))
        self.assertEqual(p("docs/my notes.md"), ("docs/my", False))  # unquoted: the head stops at the space
        self.assertEqual(p("src/share/"), ("src/share", True))
        self.assertEqual(p("src\\share\\"), ("src/share", True))
        self.assertEqual(p("Makefile"), ("makefile", False))
        self.assertEqual(p("LICENSE (read-only)"), ("license", False))
        self.assertIsNone(p("the permission-answer handler, and more"))
        self.assertIsNone(p("../x.rs"))
        self.assertIsNone(p("C:\\x\\y.rs"))
        self.assertIsNone(p("/etc/passwd"))
        self.assertIsNone(p(""))

    def test_declared_files_only_files_section(self):
        t = "# task-1-1: x\n\n## Goal\n\n- not.rs\n\n## Files\n\n- src/a.rs:1-2\n- src/dir/\n- free text here\n\n## Tests\n\n- t.rs\n"
        self.assertEqual(sr.declared_files(t), [("src/a.rs", False), ("src/dir", True)])

    def test_scope(self):
        f = [("src/a.rs", False), ("src/dir", True)]
        self.assertTrue(sr.in_scope(f, "src/a.rs", False))
        self.assertTrue(sr.in_scope(f, "src/dir/deep/x.rs", False))
        self.assertFalse(sr.in_scope(f, "src/b.rs", False))
        self.assertFalse(sr.in_scope(f, "src/direct.rs", False))  # a folder is not a string prefix
        self.assertTrue(sr.in_scope(f, ".orchestrator/tasks/task-1-1.md", False))
        self.assertFalse(sr.in_scope(f, "src", False))  # a Read of a folder that merely contains a file
        self.assertTrue(sr.in_scope(f, "src", True))  # a search of it is fine
        self.assertTrue(sr.in_scope(f, "", True))
        self.assertFalse(sr.in_scope(f, "docs", True))


class EndToEnd(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix="scope_reads_test_")
        self.ws = os.path.join(self.d, "ws")
        self.proj = os.path.join(self.d, "projects")
        os.makedirs(os.path.join(self.ws, ".orchestrator", "tasks"))
        os.makedirs(os.path.join(self.proj, "orch"))
        os.makedirs(os.path.join(self.proj, "thr"))
        with open(os.path.join(self.ws, ".orchestrator", "tasks", "task-1-1.md"), "w") as f:
            f.write("# task-1-1: t\n\n## Files\n\n- src/a.rs:1-9 (new)\n- src/dir/\n\n## Tests\n\n- x\n")
        self.brief = f"Build task-1-1. Worktree {WT}\\ on branch b."

    def tearDown(self):
        shutil.rmtree(self.d, ignore_errors=True)

    def write(self, folder, name, lines):
        with open(os.path.join(self.proj, folder, name), "w") as f:
            f.write("\n".join(lines) + "\n")

    def thread(self, extra=()):
        a = "x" * 400
        return [
            user(self.brief),
            use("r1", "Read", file_path=WT + "\\src\\a.rs"), result("r1", a),                       # in: 100
            use("r2", "Read", file_path=WT + "\\src\\dir\\q\\z.rs"), result("r2", a),               # in: 100
            use("r3", "Read", file_path=WT + "\\src\\other.rs"), result("r3", a * 3),               # out: 300
            use("r4", "Read", file_path=self.ws + "\\.orchestrator\\tasks\\task-1-1.md"), result("r4", a),  # in: 100
            use("r5", "Grep", pattern="x", path=WT + "\\docs"), result("r5", a),                    # out: 100
            use("r6", "Grep", pattern="x"), result("r6", a),                                        # in (root): 100
            use("r7", "Glob", pattern="*.rs", path=WT + "\\src"), result("r7", a),                  # in: contains a.rs
            use("s1", "Read", file_path=WT + "\\src\\other2.rs"), result("s1", a, isSidechain=True),    # sub-agent: ignored
            use("s2", "Bash", command="ls"), result("s2", a),                                       # not counted
            *extra,
        ]

    def test_counts(self):
        self.write("orch", "o.jsonl", [user("[now: x]"), use("sp", "mcp__app__spawn_thread", name="n", subtask="task-1-1", task=self.brief),
                                       use("sp2", "mcp__app__spawn_thread", name="m", task="no subtask")])
        self.write("thr", "t.jsonl", self.thread())
        # the same brief started by a reviewer-like session with a different start is not matched
        self.write("thr", "u.jsonl", [user("Review something"), use("q", "Read", file_path=WT + "\\zzz.rs"), result("q", "y" * 4000)])
        threads = sr.run(self.proj, self.ws)
        self.assertEqual(len(threads), 1)
        r = threads[0]
        self.assertEqual((r["in_calls"], r["out_calls"]), (5, 2))
        self.assertEqual((r["in_tokens"], r["out_tokens"]), (500, 400))
        self.assertEqual(r["declared"], 2)
        self.assertEqual(sorted(r["out_paths"]), sorted([WT + "\\src\\other.rs", WT + "\\docs"]))
        self.assertAlmostEqual(sr.share(r), 400 / 900)

    def test_no_subtask_file_or_no_session(self):
        self.write("orch", "o.jsonl", [user("[now: x]"), use("sp", "mcp__app__spawn_thread", name="n", subtask="task-9-9", task=self.brief)])
        self.write("thr", "t.jsonl", self.thread())
        self.assertEqual(sr.run(self.proj, self.ws), [])
        self.write("orch", "o.jsonl", [user("[now: x]"), use("sp", "mcp__app__spawn_thread", name="n", subtask="task-1-1", task="Another brief")])
        self.assertEqual(sr.run(self.proj, self.ws), [])

    def test_main_output_and_decision(self):
        self.write("orch", "o.jsonl", [user("[now: x]"), use("sp", "mcp__app__spawn_thread", name="n", subtask="task-1-1", task=self.brief)])
        self.write("thr", "t.jsonl", self.thread())
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(sr.main([self.proj, self.ws]), 0)
        text = out.getvalue()
        self.assertIn("task-1-1", text)
        self.assertIn("median out-of-scope share 44%", text)
        self.assertIn("plan better briefs", text)  # 44% >= 30%
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            sr.main([self.proj, self.ws, "--json"])
        j = json.loads(out.getvalue())
        self.assertEqual(j["summary"]["threads"], 1)

    def test_decision_closes_below_threshold(self):
        brief = self.brief
        self.write("orch", "o.jsonl", [user("[now: x]"), use("sp", "mcp__app__spawn_thread", name="n", subtask="task-1-1", task=brief)])
        self.write("thr", "t.jsonl", [user(brief), use("a", "Read", file_path=WT + "\\src\\a.rs"), result("a", "x" * 4000),
                                      use("b", "Read", file_path=WT + "\\src\\o.rs"), result("b", "x" * 400)])
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            sr.main([self.proj, self.ws])
        self.assertIn("close the item", out.getvalue())


class Summary(unittest.TestCase):
    def test_median_and_pooled_differ(self):
        # shares 10%, 50%, 95%: median 50%, max 95%, pooled 250 out of 400 tokens = 62.5%.
        th = [{"in_tokens": 90, "out_tokens": 10}, {"in_tokens": 50, "out_tokens": 50}, {"in_tokens": 10, "out_tokens": 190}]
        s = sr.summarize(th)
        self.assertEqual(s["threads"], 3)
        self.assertAlmostEqual(s["median_share"], 0.5)
        self.assertAlmostEqual(s["pooled_share"], 250 / 400)
        self.assertEqual(s["median_out_tokens"], 50)
        self.assertNotAlmostEqual(s["median_share"], 0.95)  # not the max
        self.assertNotAlmostEqual(s["median_share"], s["pooled_share"])


if __name__ == "__main__":
    unittest.main()
