"""The git hooks (commit guard, privacy scan, ref guard, pre-push) in a throwaway repository under Temp.
    python -I tools/hooks/test_hooks.py
Shaped after Dock's tests/test_commit_guard.py and tests/test_ref_guard.py. Never touches the repo it lives in:
every case runs in its own temp repo, with the hooks installed by tools/install-hooks.ps1.
The Mutations class neuters each guard and confirms the matching scenario stops being blocked, so a guard that
is removed or broken makes the tests fail (run it by itself with: python -I tools/hooks/test_hooks.py Mutations)."""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[1]
INSTALL = TOOLS / "install-hooks.ps1"
BAD_WORD = "ja" + "cob"   # built in pieces so this file passes its own privacy scan
BAD = "x " + BAD_WORD + " y"


def git(cwd, *args, env=None, check=True):
    return subprocess.run(["git", *args], cwd=cwd, env=env, capture_output=True, text=True, check=check)


def clean_env(**extra):
    env = {k: v for k, v in os.environ.items() if not k.startswith("ORCH_")}
    env.update(extra)
    return env


NEEDS = unittest.skipUnless(shutil.which("git") and shutil.which("sh") and shutil.which("powershell"),
                            "needs git, sh and powershell")


class Fixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.main = Path(self.temp.name) / "main"
        self.main.mkdir()
        self.env = clean_env()
        git(self.main, "init", "-q", "-b", "main")
        for k, v in (("user.email", "guard@test"), ("user.name", "guard test"), ("core.autocrlf", "false")):
            git(self.main, "config", k, v)
        # hooks go in AFTER the seed commits, so the seed itself isn't subject to them
        self.base = self.commit(self.main, "docs/a.md")
        self.second = self.commit(self.main, "docs/b.md")
        self.install()

    @property
    def hooks(self):
        return Path(git(self.main, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip()) / "hooks"

    def install(self):
        r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(INSTALL),
                            "-Repo", str(self.main)], capture_output=True, text=True)
        self.assertEqual(0, r.returncode, r.stdout + r.stderr)

    def stage(self, where, name, text=None):
        p = Path(where) / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text((text or name) + "\n")
        git(where, "add", "-f", name)

    def commit(self, where, name, text=None, env=None, check=False):
        self.stage(where, name, text)
        r = git(where, "commit", "-q", "-m", name, env=env or getattr(self, "env", None), check=check)
        if check or r.returncode == 0:
            return git(where, "rev-parse", "HEAD").stdout.strip()
        return r

    def try_commit(self, where, name, text=None, **env):
        self.stage(where, name, text)
        return git(where, "commit", "-q", "-m", "t", env={**self.env, **env}, check=False)

    def rev(self, ref):
        return git(self.main, "rev-parse", ref).stdout.strip()

    def worktree(self, branch="task"):
        tree = Path(self.temp.name) / ("wt-" + branch)
        git(self.main, "worktree", "add", "-q", "-b", branch, str(tree))
        return tree


@NEEDS
class CommitGuardTests(Fixture):
    def test_code_in_the_main_checkout_is_refused(self):
        for path in ("src/a.rs", "ui/app.js", "Cargo.toml", "Cargo.lock", "installer/x.rs", "tools/t.ps1"):
            r = self.try_commit(self.main, path)
            self.assertNotEqual(0, r.returncode, path)
            self.assertIn("refusing to commit code in the main checkout", r.stderr, path)
            git(self.main, "reset", "-q", "--", path, env=self.env)
            (self.main / path).unlink()

    def test_docs_only_and_review_log_commits_pass_in_main(self):
        for path in ("docs/new.md", "docs/review-log-x.md", "README.md", "CHANGELOG.md"):
            r = self.try_commit(self.main, path)
            self.assertEqual(0, r.returncode, (path, r.stderr))

    def test_code_in_a_worktree_passes(self):
        tree = self.worktree()
        r = self.try_commit(tree, "src/a.rs")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_override_for_one_commit(self):
        r = self.try_commit(self.main, "src/a.rs", ORCH_ALLOW_MAIN_COMMIT="1")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_merge_commit_is_guarded_too(self):
        tree = self.worktree()
        self.commit(tree, "src/b.rs", check=True)
        self.commit(self.main, "docs/c.md", check=True)       # so the merge is not a fast-forward
        r = git(self.main, "merge", "--no-ff", "-m", "m", "task", env=self.env, check=False)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("refusing to commit code in the main checkout", r.stderr)
        git(self.main, "merge", "--abort", env=self.env, check=False)

    def test_fast_forward_of_reviewed_work_needs_no_override(self):
        tree = self.worktree()
        new = self.commit(tree, "src/b.rs", check=True)
        r = git(self.main, "merge", "--ff-only", "task", env=self.env, check=False)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(new, self.rev("main"))

    def test_handoff_and_env_files_are_refused(self):
        tree = self.worktree()
        for path in ("HANDOFF.md", ".env", "x/.env.local", "prod.env"):
            r = self.try_commit(tree, path)
            self.assertNotEqual(0, r.returncode, path)
            self.assertIn("forbidden file", r.stderr, path)
            git(tree, "reset", "-q", "--", path, env=self.env)
            (tree / path).unlink()

    def test_big_commit_is_refused_unless_overridden(self):
        tree = self.worktree()
        for i in range(31):
            self.stage(tree, f"docs/f{i}.md")
        r = git(tree, "commit", "-q", "-m", "big", env=self.env, check=False)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("31 files staged", r.stderr)
        r = git(tree, "commit", "-q", "-m", "big", env={**self.env, "ORCH_ALLOW_BIG_COMMIT": "1"}, check=False)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_privacy_hit_is_refused_with_file_and_line(self):
        r = self.try_commit(self.main, "docs/p.md", BAD)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("docs/p.md:1:", r.stderr)

    def test_pre_push_refuses_a_hit_and_passes_a_clean_branch(self):
        remote = Path(self.temp.name) / "remote.git"
        git(self.temp.name, "init", "-q", "--bare", str(remote))
        git(self.main, "remote", "add", "origin", str(remote))
        self.assertEqual(0, git(self.main, "push", "-q", "-u", "origin", "main", env=self.env, check=False).returncode)
        self.commit(self.main, "docs/ok.md", check=True)
        self.assertEqual(0, git(self.main, "push", "-q", env=self.env, check=False).returncode)
        self.stage(self.main, "docs/bad.md", BAD)
        git(self.main, "commit", "-q", "--no-verify", "-m", "bad", env=self.env)
        r = git(self.main, "push", "-q", env=self.env, check=False)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("push refused", r.stderr)


    def test_pre_push_scans_the_pushed_ref_not_head(self):
        remote = Path(self.temp.name) / "remote.git"
        git(self.temp.name, "init", "-q", "--bare", str(remote))
        git(self.main, "remote", "add", "origin", str(remote))
        git(self.main, "branch", "leak")
        tree = Path(self.temp.name) / "wt-leak"
        git(self.main, "worktree", "add", "-q", str(tree), "leak")
        self.stage(tree, "docs/bad.md", BAD)
        git(tree, "commit", "-q", "--no-verify", "-m", "bad", env=self.env)
        r = git(self.main, "push", "origin", "leak", env=self.env, check=False)     # HEAD here is clean main
        self.assertNotEqual(0, r.returncode)
        self.assertIn("push refused", r.stderr)
        self.assertEqual(0, git(self.main, "push", "-q", "origin", "main", env=self.env, check=False).returncode)
        r = git(self.main, "push", "origin", ":leak", env=self.env, check=False)    # deleting a ref pushes no commits
        self.assertNotIn("push refused", r.stderr)

    def test_pre_push_scans_new_commits_on_an_existing_remote_branch(self):
        remote = Path(self.temp.name) / "remote.git"
        git(self.temp.name, "init", "-q", "--bare", str(remote))
        git(self.main, "remote", "add", "origin", str(remote))
        self.assertEqual(0, git(self.main, "push", "-q", "origin", "main", env=self.env, check=False).returncode)
        tree = self.worktree("leak2")
        self.assertEqual(0, git(tree, "push", "-q", "origin", "leak2", env=self.env, check=False).returncode)
        self.stage(tree, "docs/bad.md", BAD)
        git(tree, "commit", "-q", "--no-verify", "-m", "bad", env=self.env)
        r = git(self.main, "push", "origin", "leak2", env=self.env, check=False)    # old sha known: remote..local
        self.assertNotEqual(0, r.returncode)
        self.assertIn("push refused", r.stderr)

    def test_merging_main_into_a_branch_is_not_a_big_commit(self):
        tree = self.worktree()
        self.commit(tree, "docs/own.md", check=True)             # so the merge makes a merge commit, not a fast-forward
        for i in range(31):
            self.stage(self.main, f"docs/m{i}.md")
        git(self.main, "commit", "-q", "-m", "many", env={**self.env, "ORCH_ALLOW_BIG_COMMIT": "1"})
        r = git(tree, "merge", "--no-edit", "main", env=self.env, check=False)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_env_example_templates_are_allowed(self):
        tree = self.worktree()
        self.assertEqual(0, self.try_commit(tree, ".env.example").returncode)

    def test_privacy_scan_sees_an_added_line_that_looks_like_a_file_header(self):
        r = subprocess.run(["sh", str(TOOLS / "hooks" / "privacy-scan")], capture_output=True,
                           input=("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1 @@\n+++ " + BAD_WORD + "\n").encode())
        self.assertEqual(1, r.returncode)

    def words_file(self):
        return Path(git(self.main, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip()) / "privacy-words.txt"

    def scan(self, line):
        return subprocess.run(["sh", str(TOOLS / "hooks" / "privacy-scan")], capture_output=True, cwd=self.main,
                              input=("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1 @@\n+" + line + "\n").encode())

    def test_privacy_scan_reads_extra_words_from_the_common_dir(self):
        self.assertEqual(0, self.scan("by Zorblax").returncode)            # not a known word yet
        self.words_file().write_text("# neutral fake word for the test\nzorblax\n")
        self.assertEqual(1, self.scan("by Zorblax").returncode)            # now it is, case-insensitively
        self.words_file().unlink()
        self.assertEqual(0, self.scan("by Zorblax").returncode)

    def test_privacy_words_are_plain_text_not_regex(self):
        self.words_file().write_text("zorb(lax\nq.x\n")                     # an invalid regex, and a regex-looking word
        self.assertEqual(1, self.scan("by ZORB(LAX").returncode)
        self.assertEqual(0, self.scan("zorblax and qax").returncode)       # `.` is a dot, not any character
        self.assertEqual(1, self.scan("a q.x b").returncode)

    def test_privacy_words_with_bom_crlf_and_capitals_still_match(self):
        self.words_file().write_bytes(b"\xef\xbb\xbfZORBLAX\r\nQuuxer \r\n")
        self.assertEqual(1, self.scan("by zorblax").returncode)            # the BOM is not part of the first word
        self.assertEqual(1, self.scan("a quuxer").returncode)

    def test_a_utf16_words_file_is_refused_loudly_and_the_hooks_refuse(self):
        self.words_file().write_bytes("zorblax\n".encode("utf-16"))
        r = self.scan("clean text")
        self.assertEqual(2, r.returncode)
        self.assertIn("UTF-16", r.stderr.decode())
        tree = self.worktree()
        r = self.try_commit(tree, "docs/clean.md", "clean text")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("privacy scan itself failed", r.stderr)
        remote = Path(self.temp.name) / "remote.git"
        git(self.temp.name, "init", "-q", "--bare", str(remote))
        git(self.main, "remote", "add", "origin", str(remote))
        r = git(self.main, "push", "-q", "-u", "origin", "main", env=self.env, check=False)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("privacy scan itself failed", r.stderr)

    def test_a_crashing_scan_makes_the_commit_fail(self):
        (self.hooks / "privacy-scan").write_text("#!/bin/sh\nexit 2\n")      # a scan that dies without output
        tree = self.worktree()
        r = self.try_commit(tree, "docs/clean.md", "clean text")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("privacy scan itself failed", r.stderr)


@NEEDS
class RefGuardTests(Fixture):
    def log(self):
        return Path(git(self.main, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip()) / "orch-ref-guard.log"

    def test_main_cannot_move_backwards(self):
        r = git(self.main, "reset", "--hard", self.base, env=self.env, check=False)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("refusing to move main backwards", r.stderr)
        self.assertEqual(self.second, self.rev("main"))

    def test_main_cannot_move_sideways(self):
        # sideways = not a descendant of main: task was cut from main, so build a real fork
        fork = git(self.main, "commit-tree", f"{self.base}^{{tree}}", "-p", self.base, "-m", "fork", env=self.env).stdout.strip()
        r = git(self.main, "update-ref", "refs/heads/main", fork, self.second, env=self.env, check=False)
        self.assertNotEqual(0, r.returncode)
        self.assertEqual(self.second, self.rev("main"))

    def test_main_fast_forward_works(self):
        tree = self.worktree()
        new = self.commit(tree, "src/x.rs", check=True)
        r = git(self.main, "merge", "--ff-only", "task", env=self.env, check=False)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(new, self.rev("main"))

    def test_protected_branches_cannot_be_deleted_loose(self):
        self.worktree("task")
        for ref in ("refs/heads/task", "refs/heads/main"):
            r = git(self.main, "update-ref", "-d", ref, env=self.env, check=False)
            self.assertNotEqual(0, r.returncode, ref)
            self.assertIn("refusing to delete", r.stderr)
        self.assertNotEqual(0, git(self.main, "update-ref", "-d", "refs/heads/task", self.rev("task"), env=self.env, check=False).returncode)
        self.assertEqual(self.second, self.rev("task"))

    def test_protected_branches_cannot_be_deleted_when_packed(self):
        self.worktree("task")
        git(self.main, "pack-refs", "--all", env=self.env)
        sha = self.rev("task")
        for args in (["update-ref", "-d", "refs/heads/task"], ["update-ref", "-d", "refs/heads/task", sha],
                     ["update-ref", "-d", "refs/heads/main", self.rev("main")]):
            r = git(self.main, *args, env=self.env, check=False)
            self.assertNotEqual(0, r.returncode, args)
            self.assertIn("refusing to delete", r.stderr)
        self.assertEqual(sha, self.rev("task"))

    def test_unprotected_branches_are_normal(self):
        git(self.main, "branch", "scratch", env=self.env)
        self.assertEqual(0, git(self.main, "branch", "-D", "scratch", env=self.env, check=False).returncode)
        tree = self.worktree("task")                      # amend/reset on a task branch are fine
        self.commit(tree, "src/a.rs", check=True)
        self.assertEqual(0, git(tree, "commit", "-q", "--amend", "-m", "amended", env=self.env, check=False).returncode)
        self.assertEqual(0, git(tree, "reset", "-q", "--hard", self.second, env=self.env, check=False).returncode)

    def test_pack_refs_and_gc_are_allowed(self):
        self.worktree("task")
        before = {r: self.rev(r) for r in ("main", "task")}
        for args in (["pack-refs", "--all"], ["gc", "-q"], ["gc", "-q", "--prune=now"]):
            r = git(self.main, *args, env=self.env, check=False)
            self.assertEqual(0, r.returncode, (args, r.stderr))
            self.assertNotIn("refusing", r.stderr)
        for i in range(2):                                 # make gc --auto run too
            self.commit(self.main, f"docs/g{i}.md", check=True)
            git(self.main, "repack", "-q", env=self.env)
        before["main"] = self.rev("main")
        r = git(self.main, "-c", "gc.auto=1", "-c", "gc.autoPackLimit=1", "-c", "gc.autoDetach=false", "gc", "--auto",
                env=self.env, check=False)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertNotIn("refusing", r.stderr)
        for ref, sha in before.items():
            self.assertEqual(sha, self.rev(ref), ref)

    def test_override_is_logged(self):
        r = git(self.main, "update-ref", "refs/heads/main", self.base, env={**self.env, "ORCH_ALLOW_REF_REWRITE": "1"}, check=False)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(self.base, self.rev("main"))
        text = self.log().read_text()
        self.assertIn("ORCH_ALLOW_REF_REWRITE=1", text)
        self.assertIn("refs/heads/main", text)

    def test_update_ref_stdin_transactions(self):
        """start/update/prepare/abort and commit through `git update-ref --stdin`."""
        def run(script, **env):
            r = subprocess.run(["git", "update-ref", "--stdin"], cwd=self.main, input=script.encode(),  # bytes: keep LF
                               capture_output=True, env={**self.env, **env})
            r.stderr = r.stderr.decode(errors="replace")
            return r
        back = f"start\nupdate refs/heads/main {self.base} {self.second}\nprepare\nabort\n"
        r = run(back)
        self.assertNotEqual(0, r.returncode)
        self.assertIn("refusing to move main backwards", r.stderr)
        self.assertEqual(self.second, self.rev("main"))
        tree = self.worktree()
        new = self.commit(tree, "src/x.rs", check=True)
        r = run(f"start\nupdate refs/heads/main {new} {self.second}\nprepare\ncommit\n")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(new, self.rev("main"))
        r = run(f"start\nupdate refs/heads/main {self.base} {new}\nprepare\nabort\n", ORCH_ALLOW_REF_REWRITE="1")
        self.assertEqual(0, r.returncode, r.stderr)           # override passes prepare; abort leaves main alone
        self.assertEqual(new, self.rev("main"))


@NEEDS
class InstallTests(Fixture):
    NAMES = ("pre-commit", "pre-merge-commit", "pre-push", "privacy-scan", "reference-transaction")

    def check(self):
        return subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                               str(INSTALL), "-Check", "-Repo", str(self.main)], capture_output=True, text=True)

    def test_hooks_are_installed_and_checkable(self):
        for n in self.NAMES:
            self.assertTrue((self.hooks / n).is_file(), n)
        self.assertEqual(0, self.check().returncode)

    def test_check_reports_a_missing_privacy_words_file(self):
        r = self.check()
        self.assertEqual(0, r.returncode)
        self.assertIn("privacy-words.txt is missing", r.stdout)
        (self.hooks.parent / "privacy-words.txt").write_text("zorblax\n")
        self.assertNotIn("privacy-words.txt is missing", self.check().stdout)

    def test_worktrees_share_the_installed_hooks(self):
        tree = self.worktree()
        out = git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip()
        self.assertEqual(os.path.realpath(self.hooks), os.path.realpath(Path(out) / "hooks"))

    def test_check_fails_when_a_hook_is_missing_or_changed(self):
        (self.hooks / "reference-transaction").unlink()
        r = self.check()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("MISSING", r.stdout)
        self.install()
        (self.hooks / "pre-push").write_text("#!/bin/sh\nexit 0\n")
        r = self.check()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("DIFFERS", r.stdout)


@NEEDS
class Mutations(Fixture):
    """Neuter one guard at a time: its scenario must stop being blocked (so the tests above would fail)."""
    def neuter(self, *names):
        for n in names:
            (self.hooks / n).write_text("#!/bin/sh\ncat >/dev/null\nexit 0\n")

    def test_commit_guard_mutation(self):
        self.neuter("pre-commit")
        self.assertEqual(0, self.try_commit(self.main, "src/a.rs").returncode)       # refusal gone
        self.assertEqual(0, self.try_commit(self.main, "docs/p.md", BAD).returncode)  # privacy scan gone too

    def test_privacy_scan_mutation(self):
        self.neuter("privacy-scan")
        self.assertEqual(0, self.try_commit(self.main, "docs/p.md", BAD).returncode)

    def test_merge_guard_mutation(self):
        tree = self.worktree()
        self.commit(tree, "src/b.rs", check=True)
        self.commit(self.main, "docs/c.md", check=True)
        self.neuter("pre-merge-commit")
        self.assertEqual(0, git(self.main, "merge", "--no-ff", "-m", "m", "task", env=self.env, check=False).returncode)

    def test_ref_guard_mutation(self):
        self.worktree("task")
        self.neuter("reference-transaction")
        self.assertEqual(0, git(self.main, "update-ref", "refs/heads/main", self.base, env=self.env, check=False).returncode)
        self.assertEqual(0, git(self.main, "update-ref", "-d", "refs/heads/task", env=self.env, check=False).returncode)

    def test_pre_push_mutation(self):
        remote = Path(self.temp.name) / "remote.git"
        git(self.temp.name, "init", "-q", "--bare", str(remote))
        git(self.main, "remote", "add", "origin", str(remote))
        self.stage(self.main, "docs/bad.md", BAD)
        git(self.main, "commit", "-q", "--no-verify", "-m", "bad", env=self.env)
        self.neuter("pre-push")
        self.assertEqual(0, git(self.main, "push", "-q", "origin", "main", env=self.env, check=False).returncode)


if __name__ == "__main__":
    unittest.main(verbosity=2)
