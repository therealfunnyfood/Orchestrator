"""Guarded release build: one release at a time, reviewed commits only (modelled on another project's swap script).

    python tools/guard/release.py status
    python tools/guard/release.py build --sha <commit on main> --owner <id> [--report-only]
    python tools/guard/release.py unlock --owner <id> [--stale]

What it guarantees:
  * one release at a time: a lock file in the shared git folder (orch-release.lock); a second thread is refused;
  * the commit must be on main (an ancestor of, or equal to, refs/heads/main), so nothing off-branch ships;
  * it builds a throwaway detached worktree of exactly that commit under %TEMP%, never the working tree, so
    unreviewed edits sitting on top cannot ship;
  * the build runs release.ps1 there WITHOUT -SkipReviewCheck, so tools/release-check.ps1 must pass: every
    commit since the last v* tag has a PASS/PASS-WITH-NITS line in docs/review-log-*.md, and cargo test passes
    on a clean export. There is no skip flag here;
  * the installer is copied to <repo>/dist under a name that doesn't exist yet (never overwrites an earlier one);
  * next to it, dist/orchestrator.exe.sha256 holds the sha256 of the app exe the installer installs (refused unless
    the installer holds those bytes verbatim), a release asset for apps that pin the installed binary;
  * --owner is a self-declared label, not an identity: it only stops an honest second thread by accident (a speed bump,
    like the rest of the guards); anyone can pass someone else's name to unlock;
  * it never installs, launches or stops the installed app, never tags, never pushes. Tagging and publishing
    stay with the release owner, after this reports success.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

REPO = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
STALE = 2 * 3600


class ReleaseError(Exception):
    pass


def git(*args, cwd=None, check=True):
    r = subprocess.run(["git", "-C", cwd or REPO, *args], capture_output=True, text=True)
    if check and r.returncode:
        raise ReleaseError(f"git {' '.join(args)} failed: {r.stderr.strip()}")
    return r.returncode, r.stdout.strip()


def common_dir():
    return git("rev-parse", "--path-format=absolute", "--git-common-dir")[1]


def lock_path():
    return os.path.join(common_dir(), "orch-release.lock")


def read_lock(path):
    try:
        with open(path, encoding="utf-8") as f:
            d = json.load(f)
        return d if isinstance(d, dict) else {}
    except (OSError, ValueError):
        return {}


def lock_age(held, path):
    """Seconds since the lock was taken; a missing or non-numeric "since" falls back to the file's mtime."""
    try:
        since = float(held.get("since"))
    except (TypeError, ValueError):
        since = os.path.getmtime(path)
    return time.time() - since


def acquire(owner, what):
    path = lock_path()
    try:
        fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError:
        held = read_lock(path)
        age = lock_age(held, path)
        hint = (f" It looks abandoned; if that release is really gone: release.py unlock --owner {owner} --stale."
                if age > STALE else "")
        raise ReleaseError(f"another release holds the lock: {held.get('owner', '(unreadable lock)')} "
                           f"({held.get('what', '?')}), {int(age)} s ago.{hint}")
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump({"owner": owner, "what": what, "since": time.time()}, f)


def release_lock(owner):
    path = lock_path()
    if os.path.exists(path) and read_lock(path).get("owner") == owner:
        os.remove(path)


def free_name(folder, name):
    stem, ext = os.path.splitext(name)
    out, n = os.path.join(folder, name), 1
    while os.path.exists(out):
        n += 1
        out = os.path.join(folder, f"{stem}-{n}{ext}")
    return out


def write_sums(exe):
    """dist/SHA256SUMS.txt for the installer as finally named: `<sha256 lowercase>  <name>` + newline.
    Lists only the newest installer: older ones in dist/ lose their entry, by design."""
    h = hashlib.sha256()
    with open(exe, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    with open(os.path.join(os.path.dirname(exe), "SHA256SUMS.txt"), "wb") as f:
        f.write(f"{h.hexdigest()}  {os.path.basename(exe)}\n".encode())


def app_hash(app, installer):
    """sha256 of the app exe the installer installs. The installer embeds those bytes unchanged (include_bytes!) and
    writes them as-is, so this is the installed file's hash. Refuses unless the installer holds them byte for byte."""
    if not os.path.isfile(app):
        raise ReleaseError(f"{app} is missing; nothing was published")
    with open(app, "rb") as f:
        data = f.read()
    with open(installer, "rb") as f:
        if not data or data not in f.read():
            raise ReleaseError(f"{os.path.basename(installer)} doesn't hold {app} byte for byte; nothing was published")
    return hashlib.sha256(data).hexdigest()


def write_app_hash(path, digest):
    """orchestrator.exe.sha256, a release asset: one sha256sum line, `<sha256 lowercase>  orchestrator.exe` + newline,
    so apps that pin the installed binary can verify an update."""
    with open(path, "wb") as f:
        f.write(f"{digest}  orchestrator.exe\n".encode())


def build(a):
    full = git("rev-parse", "--verify", "-q", a.sha + "^{commit}", check=False)[1]
    if not full:
        raise ReleaseError(f"{a.sha} is not a commit in this repo")
    if git("merge-base", "--is-ancestor", full, "refs/heads/main", check=False)[0] != 0:
        raise ReleaseError(f"{full[:7]} is not on main; only commits on main are released")
    acquire(a.owner, f"build {full[:7]}")
    wt = os.path.join(tempfile.gettempdir(), f"orch-release-{full[:7]}")
    created = False                      # only a worktree this run made is ever removed
    try:
        if os.path.exists(wt):
            raise ReleaseError(f"{wt} already exists (a leftover?); inspect and remove it yourself, then retry")
        git("worktree", "add", "--detach", wt, full)
        created = True
        # release.ps1 and the installer expect cargo's default target dirs (installer/src/main.rs embeds
        # ../../target/release/orchestrator.exe; release.ps1 copies installer/target/release/orchestrator-setup.exe), so
        # no CARGO_TARGET_DIR: drop an inherited one too.
        env = {k: v for k, v in os.environ.items() if k.upper() not in ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR")}
        if a.report_only:
            cmd = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                   os.path.join(wt, "tools", "release-check.ps1"), "-ReportOnly"]
        else:
            cmd = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", os.path.join(wt, "release.ps1")]
        code = subprocess.run(cmd, cwd=wt, env=env).returncode
        if code:
            raise ReleaseError(f"{'release check' if a.report_only else 'release build'} failed (exit {code}); nothing was published")
        if a.report_only:
            print("report-only: review check listed above; no build made.")
            return
        dist = os.path.join(wt, "dist")
        exes = [f for f in os.listdir(dist) if f.startswith("Orchestrator-Setup-") and f.endswith(".exe")] if os.path.isdir(dist) else []
        if len(exes) != 1:
            raise ReleaseError(f"expected one installer in {dist}, found {exes}")
        digest = app_hash(os.path.join(wt, "target", "release", "orchestrator.exe"), os.path.join(dist, exes[0]))
        os.makedirs(os.path.join(REPO, "dist"), exist_ok=True)
        out = free_name(os.path.join(REPO, "dist"), exes[0])
        # the app hash is written to a temp file before the installer lands and renamed over the old one after it,
        # so a failed write never leaves a new installer next to an old hash; rewritten by every build, like the sums
        app_sum = os.path.join(REPO, "dist", "orchestrator.exe.sha256")
        try:
            write_app_hash(app_sum + ".tmp", digest)
            shutil.copy2(os.path.join(dist, exes[0]), out)
        except BaseException:
            for f in (app_sum + ".tmp", out):
                if os.path.exists(f):
                    os.remove(f)
            raise
        write_sums(out)                  # from the copied file and its final name, not the worktree's sums
        os.replace(app_sum + ".tmp", app_sum)
        print(f"Built {out} from {full}. Not installed, not tagged, not pushed: the release owner does those.")
    finally:
        if created and os.path.isdir(wt):
            git("worktree", "remove", "--force", wt, check=False)
        release_lock(a.owner)


def status(_):
    held = read_lock(lock_path()) if os.path.exists(lock_path()) else None
    print(json.dumps({"lock": held, "head": git("rev-parse", "HEAD")[1], "main": git("rev-parse", "refs/heads/main")[1]}))


def unlock(a):
    path = lock_path()
    if not os.path.exists(path):
        print("no lock")
        return
    held = read_lock(path)
    age = lock_age(held, path)
    if held.get("owner") != a.owner and not (a.stale and age > STALE):
        raise ReleaseError(f"lock is held by {held.get('owner')} ({int(age)} s); only the owner, or --stale after {STALE} s, can unlock")
    os.remove(path)
    print("unlocked")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build")
    b.add_argument("--sha", required=True)
    b.add_argument("--owner", required=True)
    b.add_argument("--report-only", action="store_true")
    b.set_defaults(fn=build)
    sub.add_parser("status").set_defaults(fn=status)
    u = sub.add_parser("unlock")
    u.add_argument("--owner", required=True)
    u.add_argument("--stale", action="store_true")
    u.set_defaults(fn=unlock)
    a = ap.parse_args()
    try:
        a.fn(a)
    except ReleaseError as e:
        print(f"release.py: {e}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
