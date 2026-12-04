"""release.py in a throwaway repository under Temp, with a fake release.ps1 (no cargo, no installer, nothing real).
    python -I tools/guard/test_release.py
One case runs the REAL release.ps1 + tools/release-check.ps1 against an unreviewed commit: it must refuse before any build."""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

GUARD = Path(__file__).resolve().parent
ROOT = GUARD.parents[1]
ENV = {k: v for k, v in os.environ.items() if not k.startswith("ORCH_")}

APP = b"fake app"
# like the real build: the app exe in target\release, and an installer that embeds it verbatim
FAKE_OK = r"""
New-Item -ItemType Directory -Force (Join-Path $PSScriptRoot 'dist'), (Join-Path $PSScriptRoot 'target\release') | Out-Null
[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'target\release\orchestrator.exe'), [Text.Encoding]::ASCII.GetBytes('fake app'))
[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'dist\Orchestrator-Setup-1.0.exe'), [Text.Encoding]::ASCII.GetBytes('installer[fake app]'))
"""
# the installer doesn't hold the app's bytes (e.g. stale or altered after the app build)
FAKE_MISMATCH = FAKE_OK.replace("installer[fake app]", "installer[fake apX]")
FAKE_FAIL = "Write-Host 'build failed'; exit 1\n"


def git(cwd, *args, check=True):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=check, env=ENV)


@unittest.skipUnless(shutil.which("git") and shutil.which("powershell"), "needs git and powershell")
class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.repo = Path(self.tmp.name) / "repo"
        (self.repo / "tools" / "guard").mkdir(parents=True)
        git(self.repo, "init", "-q", "-b", "main")
        for k, v in (("user.email", "r@test"), ("user.name", "release test"), ("core.autocrlf", "false")):
            git(self.repo, "config", k, v)
        shutil.copy(GUARD / "release.py", self.repo / "tools" / "guard" / "release.py")
        (self.repo / "docs").mkdir()
        (self.repo / "docs" / "a.md").write_text("a\n")
        self.set_build(FAKE_OK)
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "first")
        git(self.repo, "tag", "v0.0.1")
        self.sha = git(self.repo, "rev-parse", "HEAD").stdout.strip()
        self.wt = Path(tempfile.gettempdir()) / f"orch-release-{self.sha[:7]}"
        self.addCleanup(lambda: shutil.rmtree(self.wt, ignore_errors=True))

    def set_build(self, text):
        (self.repo / "release.ps1").write_text(text)

    def commit_build(self, text):
        self.set_build(text)
        git(self.repo, "add", "release.ps1")
        git(self.repo, "commit", "-q", "-m", "build script")
        self.sha = git(self.repo, "rev-parse", "HEAD").stdout.strip()
        self.wt = Path(tempfile.gettempdir()) / f"orch-release-{self.sha[:7]}"
        self.addCleanup(lambda: shutil.rmtree(self.wt, ignore_errors=True))

    def run_tool(self, *args):
        return subprocess.run([sys.executable, "-I", str(self.repo / "tools" / "guard" / "release.py"), *args],
                              cwd=self.repo, capture_output=True, text=True, env=ENV)

    def lock(self):
        return self.repo / ".git" / "orch-release.lock"

    def test_success_copies_the_installer_and_cleans_up(self):
        r = self.run_tool("build", "--sha", self.sha, "--owner", "t1")
        self.assertEqual(0, r.returncode, r.stdout + r.stderr)
        exe = self.repo / "dist" / "Orchestrator-Setup-1.0.exe"
        self.assertTrue(exe.is_file())
        sums = (self.repo / "dist" / "SHA256SUMS.txt").read_bytes()
        self.assertEqual(f"{hashlib.sha256(exe.read_bytes()).hexdigest()}  Orchestrator-Setup-1.0.exe\n".encode(), sums)
        self.assertEqual(f"{hashlib.sha256(APP).hexdigest()}  orchestrator.exe\n".encode(),
                         (self.repo / "dist" / "orchestrator.exe.sha256").read_bytes(), "hash of the installed app exe")
        self.assertFalse(self.lock().exists(), "lock released")
        self.assertFalse(self.wt.exists(), "temp worktree removed")
        self.assertNotIn(str(self.wt).replace("\\", "/"), git(self.repo, "worktree", "list").stdout)

    def test_an_earlier_installer_is_never_overwritten(self):
        for _ in range(2):
            self.assertEqual(0, self.run_tool("build", "--sha", self.sha, "--owner", "t1").returncode)
        names = sorted(p.name for p in (self.repo / "dist").iterdir())
        self.assertEqual(["Orchestrator-Setup-1.0-2.exe", "Orchestrator-Setup-1.0.exe", "SHA256SUMS.txt",
                          "orchestrator.exe.sha256"], names)
        exe = self.repo / "dist" / "Orchestrator-Setup-1.0-2.exe"
        self.assertEqual(f"{hashlib.sha256(exe.read_bytes()).hexdigest()}  Orchestrator-Setup-1.0-2.exe\n".encode(),
                         (self.repo / "dist" / "SHA256SUMS.txt").read_bytes(), "sums name the renamed installer")

    def test_a_failed_build_publishes_nothing_and_frees_the_lock(self):
        self.commit_build(FAKE_FAIL)
        r = self.run_tool("build", "--sha", self.sha, "--owner", "t1")
        self.assertEqual(1, r.returncode)
        self.assertIn("nothing was published", r.stderr)
        self.assertFalse((self.repo / "dist").exists())
        self.assertFalse(self.lock().exists())
        self.assertFalse(self.wt.exists())

    def test_an_installer_without_the_apps_exact_bytes_is_refused(self):
        empty_app = FAKE_OK.replace("ASCII.GetBytes('fake app')", "ASCII.GetBytes('')")   # '' is "in" any installer
        for script in (FAKE_MISMATCH, FAKE_OK.replace("[IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'target", "#"),
                       empty_app):
            with self.subTest(script=script[-60:]):
                shutil.rmtree(self.repo / "dist", ignore_errors=True)   # each case judged on its own output
                self.commit_build(script)
                r = self.run_tool("build", "--sha", self.sha, "--owner", "t1")
                self.assertEqual(1, r.returncode, r.stdout + r.stderr)
                self.assertIn("nothing was published", r.stderr)
                self.assertFalse((self.repo / "dist").exists(), "no installer, sums or app hash published")
                self.assertFalse(self.lock().exists())
                self.assertFalse(self.wt.exists())

    def test_a_commit_not_on_main_is_refused(self):
        git(self.repo, "checkout", "-q", "-b", "side")
        (self.repo / "docs" / "b.md").write_text("b\n")
        git(self.repo, "add", "docs/b.md")
        git(self.repo, "commit", "-q", "-m", "side")
        side = git(self.repo, "rev-parse", "HEAD").stdout.strip()
        git(self.repo, "checkout", "-q", "main")
        r = self.run_tool("build", "--sha", side, "--owner", "t1")
        self.assertEqual(1, r.returncode)
        self.assertIn("not on main", r.stderr)
        self.assertFalse(self.lock().exists())

    def test_only_one_release_at_a_time(self):
        self.lock().write_text(json.dumps({"owner": "other", "what": "build abc", "since": time.time()}))
        r = self.run_tool("build", "--sha", self.sha, "--owner", "t2")
        self.assertEqual(1, r.returncode)
        self.assertIn("another release holds the lock: other", r.stderr)
        self.assertFalse((self.repo / "dist").exists())
        self.assertTrue(self.lock().exists(), "the other release's lock is untouched")

    def test_unlock_needs_the_owner_or_a_stale_lock(self):
        self.lock().write_text(json.dumps({"owner": "other", "what": "x", "since": time.time()}))
        self.assertEqual(1, self.run_tool("unlock", "--owner", "t2").returncode)
        self.assertEqual(1, self.run_tool("unlock", "--owner", "t2", "--stale").returncode)   # fresh: not stale
        self.assertEqual(0, self.run_tool("unlock", "--owner", "other").returncode)
        self.lock().write_text(json.dumps({"owner": "gone", "what": "x", "since": time.time() - 3 * 3600}))
        self.assertEqual(0, self.run_tool("unlock", "--owner", "t2", "--stale").returncode)
        self.assertFalse(self.lock().exists())

    def test_build_env_matches_what_release_ps1_and_the_installer_expect(self):
        # the real files say where cargo output must land: the default target dirs, not a CARGO_TARGET_DIR override
        ps1 = (ROOT / "release.ps1").read_text(encoding="utf-8")
        self.assertIn(r"installer\target\release\orchestrator-setup.exe", ps1)
        installer = ROOT / "installer" / "src" / "main.rs"
        if installer.is_file():
            self.assertIn("../../target/release/orchestrator.exe", installer.read_text(encoding="utf-8"))
        self.commit_build("if ($env:CARGO_TARGET_DIR) { Write-Host 'target dir override'; exit 1 }\n" + FAKE_OK)
        r = subprocess.run([sys.executable, "-I", str(self.repo / "tools" / "guard" / "release.py"), "build",
                            "--sha", self.sha, "--owner", "t1"], cwd=self.repo, capture_output=True, text=True,
                           env={**ENV, "CARGO_TARGET_DIR": str(Path(self.tmp.name) / "elsewhere")})   # even an inherited one
        self.assertEqual(0, r.returncode, r.stdout + r.stderr)

    def test_a_leftover_worktree_is_never_removed_by_a_run_that_did_not_make_it(self):
        git(self.repo, "worktree", "add", "-q", "--detach", str(self.wt), self.sha)     # a real worktree, as a crashed run leaves
        (self.wt / "keep.txt").write_text("someone else's work\n")
        r = self.run_tool("build", "--sha", self.sha, "--owner", "t1")
        self.assertEqual(1, r.returncode)
        self.assertIn("already exists", r.stderr)
        self.assertTrue((self.wt / "keep.txt").is_file())
        self.assertFalse(self.lock().exists())

    def test_a_garbled_lock_file_is_reported_not_a_crash(self):
        self.lock().write_text(json.dumps({"owner": "other", "what": "x", "since": "soon"}))
        for args in (("build", "--sha", self.sha, "--owner", "t2"), ("unlock", "--owner", "t2", "--stale")):
            r = self.run_tool(*args)
            self.assertEqual(1, r.returncode, r.stdout + r.stderr)
            self.assertNotIn("Traceback", r.stderr)
        self.assertTrue(self.lock().exists())

    def test_unreviewed_commits_are_refused_by_the_real_release_check(self):
        """The real release.ps1 and release-check.ps1: an unreviewed code commit stops the build before cargo."""
        shutil.copy(ROOT / "release.ps1", self.repo / "release.ps1")
        shutil.copy(ROOT / "tools" / "release-check.ps1", self.repo / "tools" / "release-check.ps1")
        (self.repo / "Cargo.toml").write_text('[package]\nname = "x"\nversion = "1.0.0"\n')
        (self.repo / "src").mkdir()
        (self.repo / "src" / "a.rs").write_text("fn main() {}\n")
        git(self.repo, "add", "release.ps1", "tools/release-check.ps1", "Cargo.toml", "src/a.rs")
        git(self.repo, "commit", "-q", "-m", "code, never reviewed")
        sha = git(self.repo, "rev-parse", "HEAD").stdout.strip()
        wt = Path(tempfile.gettempdir()) / f"orch-release-{sha[:7]}"
        self.addCleanup(lambda: shutil.rmtree(wt, ignore_errors=True))
        r = self.run_tool("build", "--sha", sha, "--owner", "t1")
        self.assertEqual(1, r.returncode)
        self.assertIn("NOT REVIEWED", r.stdout)
        self.assertFalse((self.repo / "dist").exists())
        self.assertFalse(self.lock().exists())
        self.assertFalse(wt.exists())


@unittest.skipUnless(shutil.which("git") and shutil.which("powershell"), "needs git and powershell")
class ReleaseCheckHashFieldTests(unittest.TestCase):
    """release-check.ps1 -ReportOnly: only the hashes field of a PASS line clears a commit, never the notes."""

    def check(self, line_for):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            (repo / "tools").mkdir(parents=True)
            (repo / "docs").mkdir()
            git(repo, "init", "-q", "-b", "main")
            for k, v in (("user.email", "r@test"), ("user.name", "release test"), ("core.autocrlf", "false")):
                git(repo, "config", k, v)
            shutil.copy(ROOT / "tools" / "release-check.ps1", repo / "tools" / "release-check.ps1")
            (repo / "docs" / "a.md").write_text("a\n")
            git(repo, "add", "-A")
            git(repo, "commit", "-q", "-m", "first")
            git(repo, "tag", "v0.0.1")
            (repo / "code.rs").write_text("fn main() {}\n")
            git(repo, "add", "code.rs")
            git(repo, "commit", "-q", "-m", "code")
            short = git(repo, "rev-parse", "--short=9", "HEAD").stdout.strip()
            (repo / "docs" / "review-log-x.md").write_text(line_for(short) + "\n")
            git(repo, "add", "docs/review-log-x.md")
            git(repo, "commit", "-q", "-m", "log")
            r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                                str(repo / "tools" / "release-check.ps1"), "-ReportOnly"],
                               cwd=repo, capture_output=True, text=True, env=ENV)
            self.assertEqual(0, r.returncode, r.stdout + r.stderr)
            return r.stdout

    def test_a_hash_in_the_hashes_field_clears_the_commit(self):
        out = self.check(lambda h: f"- 2026-01-01 | rev | {h} | PASS | fine")
        self.assertIn("Review check: ok.", out)

    def test_a_hash_only_in_the_notes_does_not_clear_the_commit(self):
        out = self.check(lambda h: f"- 2026-01-01 | rev | 1234567 | PASS | merge {h} has no review of its own")
        self.assertIn("NOT REVIEWED", out)

    def test_a_hash_in_the_id_field_does_not_clear_the_commit(self):
        out = self.check(lambda h: f"- 2026-01-01 | rev-{h} | 1234567 | PASS | x")
        self.assertIn("NOT REVIEWED", out)

    def test_a_fix_required_line_does_not_clear_the_commit(self):
        out = self.check(lambda h: f"- 2026-01-01 | rev | {h} | FIX-REQUIRED | 1 MED")
        self.assertIn("NOT REVIEWED", out)

    def test_a_lowercase_pass_does_not_clear_the_commit(self):
        out = self.check(lambda h: f"- 2026-01-01 | rev | {h} | pass | x")
        self.assertIn("NOT REVIEWED", out)

    def test_every_hash_in_a_multi_hash_field_clears_its_commit(self):
        for fmt in ("{h}+1234567", "1234567+{h}", "1234567+{h}+7654321"):
            out = self.check(lambda h: f"- 2026-01-01 | rev | {fmt.format(h=h)} | PASS-WITH-NITS | x")
            self.assertIn("Review check: ok.", out, fmt)


if __name__ == "__main__":
    unittest.main(verbosity=2)
