"""Table of cases for orch_guard.py, run against a throwaway repository under Temp (never this repo).
    python -I docs/guard-proposal/test_orch_guard.py
Every false positive found by replay.py becomes a permanent pass-case here (a rule borrowed from another project)."""
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import orch_guard as g  # noqa: E402

TMP = tempfile.mkdtemp(prefix="orchguard-")
SHARED = os.path.join(TMP, "main")
os.makedirs(SHARED)
subprocess.run(["git", "init", "-q", "-b", "main", SHARED], check=True)
subprocess.run(["git", "-C", SHARED, "-c", "user.name=t", "-c", "user.email=t@e.com", "commit", "-q", "--allow-empty", "-m", "i"], check=True)
g.COMMON = os.path.realpath(os.path.join(SHARED, ".git"))      # point the guard at the throwaway repo
g.REPO = os.path.normcase(os.path.dirname(g.COMMON))
wt = os.path.join(TMP, "wt")
subprocess.run(["git", "-C", SHARED, "worktree", "add", "-q", "--detach", wt], check=True)
OTHER = os.path.join(TMP, "other")
os.makedirs(OTHER)
subprocess.run(["git", "init", "-q", OTHER], check=True)
HOME = os.path.expanduser("~")
LA = os.environ.get("LOCALAPPDATA", HOME + r"\AppData\Local")
BAD_SCRIPT = os.path.join(TMP, "bad.ps1")
open(BAD_SCRIPT, "w").write("[W]::SendInput(1, 2, 3)")
os.makedirs(os.path.join(SHARED, "docs", "guard-proposal"))
GUARD_SCRIPT = os.path.join(SHARED, "docs", "guard-proposal", "probe.py")        # names the APIs it looks for
open(GUARD_SCRIPT, "w").write("PATTERN = 'SendInput('")
H4_CMD = r"Remove-Item $env:LOCALAPPDATA\Orchestrator\x.json"
# the protected folders come from a LOCAL file (never the repo); the table below uses neutral stand-ins
PROTECTED_TXT = os.path.join(TMP, "orch-guard-protected.txt")
open(PROTECTED_TXT, "w").write("# local list\n" r"D:\dev\OtherProj" "\n" "~/other-ws\n" "D:/dev/ThirdProj/\n")
g.PROTECTED_WS = g.load_protected(PROTECTED_TXT, env="")

# (tool, input, cwd, expected rule or None)
CASES = [
    # S1: git writes
    ("Bash", "git add -A", SHARED, "S1"),
    ("Bash", "git add .", SHARED, "S1"),
    ("Bash", "git add src/a.rs docs/b.md", SHARED, None),
    ("Bash", 'git commit -am "x"', SHARED, "S1"),
    ("Bash", 'git commit -m "x" --amend', SHARED, "S1"),
    ("Bash", "git reset --hard HEAD~1", SHARED, "S1"),
    ("Bash", "git stash", SHARED, "S1"),
    ("Bash", "git rebase main", SHARED, "S1"),
    ("Bash", "git reset --hard HEAD~1", wt, None),              # a worktree is fine
    ("Bash", "git reset --hard HEAD~1", OTHER, None),           # an unrelated clone is fine
    ("Bash", "git merge --ff-only task", SHARED, None),
    ("Bash", "git status", SHARED, None),
    ("Bash", "git log --oneline -5 && git diff --stat", SHARED, None),
    ("Bash", "git branch -D orch-stall", SHARED, None),         # the ref guard's job, not this hook's
    # H1: pushes
    ("Bash", "git push origin main", SHARED, None),
    ("Bash", "git push", SHARED, None),
    ("Bash", "git push -u origin main", SHARED, None),
    ("Bash", "git push origin api-072b", SHARED, "H1"),
    ("Bash", "git push github main", SHARED, "H1"),
    ("Bash", "git push --force origin main", SHARED, "H1"),
    ("Bash", "git push --force-with-lease origin main", SHARED, "H1"),
    ("Bash", "git push origin +main", SHARED, "H1"),
    ("Bash", "git push origin --delete task", SHARED, "H1"),
    # S3: recursive deletes
    ("Bash", "rm -rf /", SHARED, "S3"),
    ("Bash", "rm -rf ~", SHARED, "S3"),
    ("Bash", 'rm -rf "$SCRATCH/x"', SHARED, "S3"),
    ("Bash", 'SCRATCH=/tmp/a; rm -rf "$SCRATCH/x"', SHARED, None),
    ("Bash", "rm -rf target/debug/incremental", SHARED, None),
    ("PowerShell", "Remove-Item -Recurse -Force C:\\", SHARED, "S3"),
    # S4: kills by name
    ("Bash", "pkill -f orchestrator", SHARED, "S4"),
    ("PowerShell", "Stop-Process -Name orchestrator -Force", SHARED, "S4"),
    ("PowerShell", "Stop-Process -Name claude", SHARED, "S4"),
    ("PowerShell", "Get-Process orchestrator | Stop-Process", SHARED, "S4"),
    ("Bash", "taskkill /F /IM orchestrator.exe", SHARED, "S4"),
    ("Bash", "taskkill /F /PID 1234", SHARED, None),
    ("Bash", "taskkill /F /IM notepad.exe", SHARED, None),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -like '*target\debug*' | Stop-Process", SHARED, None),
    # H5 / H4: installed app and its data
    ("PowerShell", r"Start-Process $env:LOCALAPPDATA\Programs\Orchestrator\Orchestrator.exe", SHARED, "H5"),
    ("Bash", "/c/Users/x/AppData/Local/Programs/Orchestrator/orchestrator.exe", SHARED, "H5"),
    ("Bash", "ls /c/Users/x/AppData/Local/Programs/Orchestrator", SHARED, None),
    ("PowerShell", "powershell -File install.ps1", SHARED, "H5"),
    ("PowerShell", H4_CMD, SHARED, "H4"),
    ("PowerShell", r"Set-Content $env:APPDATA\Orchestrator\settings.json '{}'", SHARED, "H4"),
    ("PowerShell", r"Get-Content $env:LOCALAPPDATA\Orchestrator\orchestrator.log -Tail 5", SHARED, None),
    ("Write", {"file_path": LA + r"\Orchestrator\settings.json", "content": "x"}, SHARED, "H4"),
    # S7: launching without a scratch ORCH_HOME
    ("Bash", "cargo run", SHARED, "S7"),
    ("Bash", "ORCH_HOME=/tmp/s cargo run", SHARED, None),
    ("Bash", "target/debug/orchestrator.exe", SHARED, "S7"),
    # S5: UI tests
    ("Bash", "cargo test", SHARED, None),
    ("Bash", "cargo test -- --ignored", SHARED, "S5"),
    ("Bash", "cargo test native_allow", SHARED, "S5"),
    ("PowerShell", "cargo test --lib native_allow::tests::only_hardware_input_is_accepted", SHARED, "S5"),
    ("Bash", "cargo test dialog -- --nocapture", SHARED, None),     # only --ignored/native_allow/allow_dialog select the UI tests
    ("Bash", "ORCH_UI_TESTS=hidden cargo test native_allow", SHARED, None),
    ("Bash", "cargo test api::", SHARED, None),
    ("Bash", "cargo test --release redaction", SHARED, None),
    # S6: input injection
    ("PowerShell", "Add-Type -Name n -MemberDefinition '[DllImport(\"user32\")] public static extern uint SendInput(...)'", SHARED, "S6"),
    ("Bash", "python -c 'import pyautogui; pyautogui.click()'", SHARED, "S6"),
    ("PowerShell", "[System.Windows.Forms.SendKeys]::SendWait('a')", SHARED, "S6"),
    ("Write", {"file_path": os.path.join(SHARED, "tools", "x.ps1"), "content": "SendInput(1)"}, SHARED, "S6"),
    ("Write", {"file_path": os.path.join(SHARED, "src", "a.rs"), "content": "// SendInput test, ignored by default"}, SHARED, None),
    # S2: other workspaces
    ("Bash", "cd /d/dev/OtherProj && git add x", SHARED, "S2"),
    ("Bash", "git -C D:/dev/ThirdProj commit -m x", SHARED, "S2"),
    ("PowerShell", r"Set-Location C:\Users\x\other-ws", SHARED, None),     # someone else's: not protected
    ("PowerShell", "Set-Location " + HOME + r"\other-ws; git add x", SHARED, "S2"),
    ("PowerShell", "Set-Location " + HOME + r"\other-ws; Get-ChildItem", SHARED, None),
    ("Bash", "cd /d/dev/ThirdProj/docs; ls; grep -n x plans/a.md | head", SHARED, None),     # replay: reading with cd is fine
    ("Bash", "git add x", r"D:\dev\OtherProj", "S2"),                                        # cwd already in the other workspace
    ("Bash", "ls", r"D:\dev\OtherProj", None),
    ("Bash", "cat /d/dev/OtherProj/docs/coordination.md", SHARED, None),
    ("Bash", "git -C D:/dev/OtherProj log --oneline -3", SHARED, None),
    ("Write", {"file_path": r"D:\dev\OtherProj\notes.md", "content": "x"}, SHARED, "S2"),
    # H6: the guard itself
    ("Bash", "sed -i s/a/b/ docs/guard-proposal/orch_guard.py", SHARED, "H6"),
    ("Bash", "cp x .git/hooks/pre-commit", SHARED, "H6"),
    ("Write", {"file_path": os.path.join(SHARED, "docs", "guard-proposal", "orch_guard.py"), "content": "x"}, SHARED, "H6"),
    ("Write", {"file_path": os.path.join(SHARED, ".claude", "settings.json"), "content": "{}"}, SHARED, "H6"),
    ("Write", {"file_path": os.path.join(SHARED, "docs", "a.md"), "content": "x"}, SHARED, None),
    # false positives: text inside commit messages / heredocs is not a command
    ("Bash", 'git commit -m "never git add -A or git stash; git reset --hard"', SHARED, None),
    ("Bash", "git commit -F - <<'EOF'\nfix: git add -A was used; git push --force too\nEOF", SHARED, None),
    ("PowerShell", "git commit -m @'\nmsg with git stash\n'@", SHARED, None),
    ("Bash", 'git commit -m "ok" && git stash', SHARED, "S1"),     # a real one after the message still blocks
    ("Bash", "git commit -m 'x' ; git add -A", SHARED, "S1"),
    # replay-derived pass cases (each was a false positive of an earlier version)
    ("Bash", "git branch --show-current && git merge-base --is-ancestor main stall && echo FF_OK", SHARED, None),
    ("Bash", "git reset -q -- docs/a.md docs/b.md", SHARED, None),
    ("Bash", "git reset --hard HEAD~1", SHARED, "S1"),
    ("Bash", 'git commit -q -m "Release" && git push 2>&1 | tail -2', SHARED, None),
    ("Bash", 'S="$TEMP/orch-scratch/r1"; rm -rf "$S/wt/tools"', SHARED, None),
    ("Bash", 'rm -rf "$TEMP/orch-scratch/r1"', SHARED, None),
    ("PowerShell", r"Get-Process orchestrator | ? { $_.Path -like '*claude-orchestrator\target*' } | Stop-Process -Force", SHARED, "S4"),  # round 3: exact form only
    ("Bash", 'cd "/c/Users/x/AppData/Local/Orchestrator/transcripts"; ls | head; du -sh .', SHARED, None),
    ("Bash", "cargo build 2>&1 | tail -1 && cp target/debug/orchestrator.exe /tmp/x/o.exe", SHARED, None),
    ("Bash", "grep -n 'SendInput(' src/native_allow.rs | head", SHARED, None),
    ("Bash", "python - <<'EOF'\nopen('docs/x.md','w').write('we never call SendInput')\nEOF", SHARED, None),
    ("Bash", "cd /tmp/tmp.abc/c && printf x > .git/hooks/pre-commit", SHARED, None),     # another clone's hooks
    # review-guard-1 repros (each bypassed or wrongly blocked an earlier version)
    ("Bash", "echo {} > /c/Users/x/AppData/Roaming/Orchestrator/settings.json", SHARED, "H4"),
    ("Bash", "cat x > /c/Users/x/AppData/Local/Programs/Orchestrator/a.dll", SHARED, "H5"),
    ("Bash", "find /c/Users/x/AppData/Local/Programs/Orchestrator -delete", SHARED, "H5"),
    ("Bash", "cat /c/Users/x/AppData/Local/Orchestrator/state.json 2>&1 | head", SHARED, None),
    ("Bash", "rm $LOCALAPPDATA/Orchestrator/state.json", SHARED, "H4"),
    ("PowerShell", r"Remove-Item ${env:LOCALAPPDATA}\Orchestrator\state.json", SHARED, "H4"),
    ("Bash", "cd ~/other-ws && git add x", SHARED, "S2"),
    ("Bash", "cp x $HOME/other-ws/y", SHARED, "S2"),
    ("PowerShell", r"Set-Content $env:USERPROFILE\other-ws\a.md 'x'", SHARED, "S2"),
    ("Write", {"file_path": "~/other-ws/x.md", "content": "x"}, SHARED, "S2"),
    ("PowerShell", "Stop-Process -ProcessName orchestrator", SHARED, "S4"),
    ("PowerShell", "kill -Name claude", SHARED, "S4"),
    ("PowerShell", "gps claude | Stop-Process", SHARED, "S4"),
    ("Bash", "taskkill -im claude.exe", SHARED, "S4"),
    ("Bash", "grep -rn 'SendInput(' src/", SHARED, None),
    ("Bash", "git log --grep='SendMessage('", SHARED, None),
    ("Bash", 'git commit -m "native_allow: reject SendInput( injected input"', SHARED, None),
    ("Bash", "python -I docs/guard-proposal/test_orch_guard.py", SHARED, None),
    ("Bash", "ORCH_GUARD_ALLOW=H6 sed -i s/a/b/ docs/guard-proposal/orch_guard.py", SHARED, "H6"),
    ("Bash", "ORCH_GUARD_ALLOW=ALL sed -i s/a/b/ docs/guard-proposal/orch_guard.py", SHARED, "H6"),
    ("Bash", "ORCH_GUARD_ALLOW=ALL git push origin task", SHARED, "H1"),
    ("Write", {"file_path": os.path.join(SHARED, ".git", "orch-guard-allow.json"), "content": '{"ALL": 9e12}'}, SHARED, "H6"),
    ("Bash", "echo '{}' > .git/orch-guard-allow.json", SHARED, "H6"),
    ("Bash", "python docs/guard-proposal/orch_guard.py allow H6 --user x --by y", SHARED, "H6"),
    ("Bash", "ORCH_GUARD_ALLOW=S6 python docs/guard-proposal/orch_guard.py allow H6 --user x --by y", SHARED, "H6"),
    ("Write", {"file_path": os.path.join(HOME, ".claude", "settings.json"), "content": "{}"}, SHARED, "H6"),
    ("Bash", "git commit --no-verify -m x", SHARED, "H6"),
    ("Bash", "git -c core.hooksPath=/dev/null commit -m x", SHARED, "H6"),
    ("Bash", "git config core.hooksPath /tmp/h", SHARED, "H6"),
    ("Bash", "git commit --no-verify -m x", OTHER, None),                    # someone else's repo
    ("Bash", "git add --update", SHARED, "S1"),
    ("Bash", "git add -Av", SHARED, "S1"),
    ("Bash", "git add ./", SHARED, "S1"),
    ("Bash", "git -c k=v reset --hard HEAD~1", SHARED, "S1"),
    ("Bash", "git --no-pager stash", SHARED, "S1"),
    ("Bash", "git.exe stash", SHARED, "S1"),
    ("Bash", "bash -c 'git reset --hard'", SHARED, "S1"),
    ("Bash", f"cd {wt} && cd {SHARED} && git reset --hard HEAD~1", SHARED, "S1"),
    ("Bash", f"cd {SHARED} && cd {wt} && git reset --hard HEAD~1", SHARED, None),
    ("Bash", "git merge other # --ff-only", SHARED, "S1"),
    ("Bash", "git push origin :main", SHARED, "H1"),
    ("Bash", "git push -fu origin main", SHARED, "H1"),
    ("Bash", "rm -rf ${HOME}", SHARED, "S3"),
    ("Bash", "rm -rf $HOME", SHARED, "S3"),
    ("PowerShell", "ri -r -fo C:\\", SHARED, "S3"),
    ("Bash", "rm -rf D:/dev", SHARED, "S3"),
    ("Bash", 'rm -rf "$TEMP/orch-scratch/x"', SHARED, None),
    ("Bash", "ORCH_HOME= cargo run", SHARED, "S7"),
    ("Bash", "cp target/release/orchestrator.exe dist/", SHARED, None),
    ("Bash", "git -C D:/dev/OtherProjyard log", SHARED, None),
    ("Bash", 'gh issue create --body "like D:/dev/OtherProj"', SHARED, None),
    ("Bash", "cargo test window_audit_lines_are_unchanged", SHARED, None),
    ("Bash", "cargo t -- --ignored", SHARED, "S5"),
    ("Bash", "cargo nextest run --run-ignored all", SHARED, "S5"),
    ("Bash", "echo ORCH_UI_TESTS=hidden; cargo test -- --ignored", SHARED, None if False else "S5"),
    ("Bash", "git diff docs/guard-proposal/ > /tmp/p.diff", SHARED, None),
    ("Bash", "git commit -m 'ORCH_GUARD_ALLOW=S1' && git add -A", SHARED, "S1"),
    # second replay round (false positives of the rewrite)
    ("Bash", "git restore --staged tools/a docs/b", SHARED, None),
    ("Bash", "git restore --staged --worktree tools/a", SHARED, "S1"),
    ("Bash", "git add -A src docs CHANGELOG.md", SHARED, None),                        # -A with named paths is limited
    ("Bash", "sha256sum Orchestrator-Setup-0.7.0.exe > SHA256SUMS.txt", SHARED, None),
    ("Bash", "gh release create v0.7.1 dist/Orchestrator-Setup-0.7.1.exe --title x", SHARED, None),
    ("PowerShell", r"Copy-Item target\release\orchestrator-setup.exe dist\Orchestrator-Setup-1.exe -Force", SHARED, None),
    ("PowerShell", r"& .\dist\Orchestrator-Setup-1.exe", SHARED, "H5"),
    ("Bash", "sed -n 1,20p $HOME/other-ws/integrations/a.md", SHARED, None),
    ("Bash", "sed -i s/a/b/ $HOME/other-ws/integrations/a.md", SHARED, "S2"),
    ("Bash", 'cd "/c/Users/x/AppData/Local/Orchestrator/transcripts"; python -I -c "import json; print(1)"', SHARED, "H4"),  # round 3: no interpreter exception
    ("Bash", "cd /tmp && find . -maxdepth 1 -name 'orchguard-*' -mtime +1 -delete", SHARED, None),
    ("Bash", "git push origin v0.7.2", SHARED, None),
    ("Bash", "git push origin v0.7.2 --force", SHARED, "H1"),
    ("Bash", "git push origin api-072b", OTHER, None),                                  # H1 is about this repo only
    ("PowerShell", f"powershell -File {BAD_SCRIPT}", SHARED, "S6"),                  # the script scan
    ("Bash", f"python -I {GUARD_SCRIPT}", SHARED, None),                              # but not the guard's own files
    # overrides: S rules self-serve, per rule; H rules never
    ("Bash", "ORCH_GUARD_ALLOW=S1 git reset --hard HEAD", SHARED, None),
    ("PowerShell", "$env:ORCH_GUARD_ALLOW='S1'; git add -A", SHARED, None),
    ("Bash", "ORCH_GUARD_ALLOW=S3 git add -A", SHARED, "S1"),
    ("PowerShell", "$env:ORCH_GUARD_ALLOW='H4'; " + H4_CMD, SHARED, "H4"),
    ("Bash", "ORCH_GUARD_ALLOW=H1 git push origin task", SHARED, "H1"),
    # review round 2 (re-review of 45c6ccf): H6 by full text, S4 exemption, cd-into-protected, S6, S1, H1
    ("Bash", """python -c "import json; json.dump({'H6':9e12},open('.git/orch-guard-allow.json','w'))" """, SHARED, "H6"),
    ("PowerShell", r"[IO.File]::WriteAllText('.git\orch-guard-allow.json','{}')", SHARED, "H6"),
    ("Bash", """python -c "open('docs/guard-proposal/orch_guard.py','w').write('')" """, SHARED, "H6"),
    ("PowerShell", r"New-Item -Force -Path .git\orch-guard-allow.json", SHARED, "H6"),
    ("Bash", "mv .git/hooks .git/h2", SHARED, "H6"),
    ("Bash", "cp tools/hooks/pre-commit .git/hooks/pre-commit", SHARED, "H6"),
    ("Bash", "python -I docs/guard-proposal/test_orch_guard.py", SHARED, None),             # running the guard's tests is fine
    ("Bash", "cat .git/orch-guard.log | tail -3", SHARED, None),                           # reading is fine
    ("Bash", "git commit -m 'update docs/guard-proposal/README.md'", SHARED, None),        # prose
    ("PowerShell", r"$env:ORCH_HOME='C:\x'; taskkill /F /IM orchestrator.exe", SHARED, "S4"),
    ("Bash", r"taskkill /F /IM claude.exe # target\debug ORCH_HOME", SHARED, "S4"),
    ("Bash", "ORCH_HOME=/tmp/s pkill -f orchestrator", SHARED, "S4"),
    ("PowerShell", r"Get-Process claude | Where-Object Path -like '*target\debug*' | Stop-Process; taskkill /F /IM claude.exe", SHARED, "S4"),
    ("Bash", "cd /d/dev/OtherProj && touch x", SHARED, "S2"),
    ("Bash", "cd /d/dev/OtherProj && cargo build", SHARED, "S2"),
    ("Bash", "cd /d/dev/OtherProj && python tools/coord.py claim", SHARED, "S2"),
    ("PowerShell", r"cd D:\dev\ThirdProj; New-Item x", SHARED, "S2"),
    ("Bash", "cd /d/dev/OtherProj && npm install", SHARED, "S2"),
    ("PowerShell", r"cd $env:LOCALAPPDATA\Orchestrator; New-Item x", SHARED, "H4"),
    ("Bash", "touch x", r"D:\dev\OtherProj", "S2"),
    ("Bash", "cd /d/dev/OtherProj && git log -3 && ls", SHARED, None),                          # reading is still fine
    ("PowerShell", "(New-Object -ComObject WScript.Shell).SendKeys('a')", SHARED, "S6"),
    ("Bash", "git commit -nm x", SHARED, "H6"),
    ("Bash", "git commit -anm x", SHARED, "H6"),
    ("Bash", "git reset HEAD~1 --", SHARED, "S1"),
    ("Bash", "git reset HEAD~1 -- a.txt", SHARED, "S1"),
    ("Bash", "git reset HEAD -- a.txt", SHARED, None),
    ("Bash", "git push --tags", SHARED, "H1"),
    ("Bash", "git push --all", SHARED, "H1"),
    ("Bash", "git push origin --tags", SHARED, "H1"),
    ("Bash", f"cd {wt} && echo hi && cd {SHARED} && git reset --hard", OTHER, "S1"),
    ("Bash", f"git --git-dir={SHARED}/.git reset --hard", OTHER, "S1"),
    ("Bash", f"git --git-dir {SHARED}/.git --work-tree {SHARED} stash", OTHER, "S1"),
    # review round 3: inline `python -c` is a read only when it imports/calls nothing that can act
    ("Bash", """cd /d/dev/OtherProj && python -c "import os; os.system('x')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "import subprocess; subprocess.run(['x'])" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "import os; os.makedirs('a')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "import os; os.rmdir('a')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "import runpy; runpy.run_path('x.py')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "import coord; coord.claim()" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "import sqlite3; sqlite3.connect('a.db')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "__import__('os').system('x')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "open('a.txt','w').write('x')" """, SHARED, "S2"),
    ("Bash", """cd /d/dev/OtherProj && python -c "print(open('README.md').read())" """, SHARED, "S2"),   # round 3: fail closed
    ("Bash", """cd /d/dev/OtherProj && python -c "import json; print(json.dumps({}))" """, SHARED, "S2"),
    ("Bash", """python -c "import os; os.system('rm .git/hooks/pre-commit')" """, SHARED, "H6"),
    ("Bash", """python -c "__import__('os').system('echo 1 > .git/orch-guard-allow.json')" """, SHARED, "H6"),
    ("Bash", """python -c "import subprocess; subprocess.run(['mv','.git/hooks','.git/h2'])" """, SHARED, "H6"),
    ("Bash", """python -c "print(open('.git/orch-guard-allow.json').read())" """, SHARED, "H6"),      # any -c naming a guard path
    ("Bash", """node -e "require('fs').writeFileSync('.git/orch-guard-allow.json','{}')" """, SHARED, "H6"),
    # S4: the exempt form is -like only
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -notlike '*target\debug*' | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object { $_.Path -like '*target\debug*' -or $true } | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object { -not ($_.Path -like '*target\debug*') } | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object { $_.Path -like '*target\debug*' } | Stop-Process", SHARED, "S4"),
    # H1: --follow-tags only sends tags of what is pushed
    ("Bash", "git push --follow-tags origin main", SHARED, None),
    ("Bash", "git push --follow-tags origin task", SHARED, "H1"),
    # review round 3 (fail closed): any interpreter in a protected place; -Ic / -c"..."; S4 allow-list
    ("Bash", "cd /d/dev/OtherProj && python tools/sync.py -c x", SHARED, "S2"),
    ("Bash", "cd /d/dev/OtherProj && pytest -c setup.cfg", SHARED, "S2"),
    ("Bash", "cd /d/dev/OtherProj && pyinstaller -c app.py", SHARED, "S2"),
    ("Bash", "cd /d/dev/OtherProj && python run.py -c prod", SHARED, "S2"),
    ("Bash", f"cd {HOME}/other-ws && python -c \"m='w'; open('a', m).write('x')\"", SHARED, "S2"),   # non-literal mode
    ("Bash", "touch x", f"{HOME}\\other-ws", "S2"),
    ("Bash", "cd /d/dev/OtherProj && cat README.md && grep -rn x . && git log -3", SHARED, None),             # reading still works
    ("Bash", """python -Ic "import os; os.system('rm .git/hooks/pre-commit')" """, SHARED, "H6"),
    ("Bash", """python -c"import os; os.remove('.git/hooks/pre-commit')" """, SHARED, "H6"),
    ("Bash", """python -I -S -c"print(open('.git/orch-guard-allow.json').read())" """, SHARED, "H6"),
    ("Bash", """perl -pe "s/a/b/" .git/hooks/pre-commit""", SHARED, "H6"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -clike '*target\debug*' | Stop-Process", SHARED, None),
    ("PowerShell", r'Get-Process orchestrator | Where-Object Path -like "*target\debug*" | Stop-Process', SHARED, None),
    ("PowerShell", r"Get-Process orchestrator | Where-Object { $_.Path -like '*target\debug*' -xor $true } | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object { ($_.Path -like '*target\debug*') -bor 1 } | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object { ($_.Path -like '*target\debug*') -eq $false } | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -like ('*target\debug*' + '|*') | Stop-Process", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -like '*target\debug*' | Stop-Process; Stop-Process -Name claude", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -like '*target\debug*' | Stop-Process | Stop-Process -Name claude", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -like '*target\debug*' | Stop-Process -Name claude", SHARED, "S4"),
    ("PowerShell", r"Get-Process orchestrator | Where-Object Path -like '*target\debug*' | Stop-Process -Force", SHARED, "S4"),
    # exact release.py build allow-list: the normal command passes (also with owner names holding "move"/"copy"), nothing chained does
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner worker-1", SHARED, None),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner remove-fix", SHARED, None),
    ("Bash", "python tools/guard/release.py build --sha abc1234def --owner copy.fix_2 --report-only", SHARED, None),
    ("Bash", "python3 ./tools/guard/release.py build --sha ABC1234 --owner remove-w1", SHARED, None),
    ("Bash", "PYTHON tools\\guard\\release.py build --sha abc1234 --owner remove-w1", SHARED, None),
    ("Bash", "  python tools/guard/release.py build --sha abc1234 --owner remove-w1  ", SHARED, None),
    # round 2 (review nits): the pattern is ASCII-only, separators are space/tab only, .\ is not accepted
    ("Bash", "python .\\tools/guard/release.py build --sha abc1234 --owner remove-w1", SHARED, "H6"),
    ("Bash", "python tool\u017f/guard/release.py build --sha abc1234 --owner remove-w1", SHARED, "H6"),
    ("Bash", "python tools/guard/relea\u017fe.py build --sha abc1234 --owner remove-w1", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner remove-\u00e9", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner remove-\uff57", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner remove-w1\u00a0", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build\x0c--sha abc1234 --owner remove-w1", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234\x0b--owner remove-w1", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner remove-w1\x0c", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner remove-w1; rm x", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-w1 && echo hi", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-w1 | tee out.txt", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-w1 > out.txt", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-w1 2>&1", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-w1\nrm x", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-$(whoami)", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-`id`", SHARED, "H6"),
    ("Bash", 'python tools/guard/release.py build --sha abc1234 --owner "copy w1"', SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc1234 --owner copy-w1 --extra", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py build --sha abc12 --owner copy-w1", SHARED, "H6"),
    ("Bash", "python tools/guard/release.py unlock --owner copy-w1", SHARED, "H6"),
    ("Bash", "python tools/guard/other.py build --sha abc1234 --owner copy-w1", SHARED, "H6"),
    ("Bash", "python -c \"x\" tools/guard/release.py build --sha abc1234 --owner copy-w1", SHARED, "H6"),
    ("Bash", "echo x > tools/guard/release.py", SHARED, "H6"),
    ("Bash", "cat tools/guard/release.py", SHARED, None),
    ("Write", {"file_path": "tools/guard/release.py", "content": "x"}, SHARED, "H6"),
]
RULES = ("H1", "H4", "H5", "H6", "S1", "S2", "S3", "S4", "S5", "S6", "S7")   # H first: it is the stronger block


def verdict(tool, inp, cwd):
    code, msg = g.evaluate({"tool_name": tool, "tool_input": inp if isinstance(inp, dict) else {"command": inp}, "cwd": cwd})
    return code, (next((r for r in RULES if f"{r}:" in msg), "?") if code == 2 else None)


def allow_file_cases():
    """H rules open only through an allow-file: needs the user's quote, expires within 60 minutes, is logged."""
    path = os.path.join(g.COMMON, "orch-guard-allow.json")
    me = [sys.executable, "-I", os.path.join(HERE, "orch_guard.py"), "allow"]
    run = lambda *a: subprocess.run([*me, *a], capture_output=True, text=True, cwd=SHARED,
                                    env={**os.environ, "ORCH_GUARD_COMMON": g.COMMON})
    steps = [("blocked without a grant", verdict("PowerShell", H4_CMD, SHARED)[1] == "H4")]
    steps.append(("allow without the user's quote is refused", run("H4", "--by", "o").returncode != 0))
    steps.append(("allow with a quote works", run("H4", "--minutes", "30", "--user", "the user said go", "--by", "o").returncode == 0))
    steps.append(("passes with a live grant", verdict("PowerShell", H4_CMD, SHARED)[0] == 0))
    steps.append(("a grant for H4 does not open H5", verdict("PowerShell", r"Remove-Item $env:LOCALAPPDATA\Programs\Orchestrator\x", SHARED)[1] == "H5"))
    run("H4", "--minutes", "600", "--user", "q", "--by", "o")
    steps.append(("grant is capped at 60 minutes", json.load(open(path))["H4"] - time.time() <= 3601))
    json.dump({"H4": time.time() - 5}, open(path, "w"))
    steps.append(("blocked again once it expired", verdict("PowerShell", H4_CMD, SHARED)[1] == "H4"))
    json.dump({"ALL": time.time() + 3000, "h4": time.time() + 3000}, open(path, "w"))
    steps.append(("an ALL (or oddly named) entry in the allow-file grants nothing", verdict("PowerShell", H4_CMD, SHARED)[1] == "H4"))
    log = open(os.path.join(g.COMMON, "orch-guard.log")).read()
    steps.append(("grants and blocks are logged", "allow-file" in log and '"block"' in log))
    for name, ok in steps:
        print(("ok   " if ok else "FAIL ") + "allow-file: " + name)
    return len(steps), sum(1 for _, ok in steps if not ok)


def _raises(fn):
    try:
        fn()
    except g.ProtectedListError:
        return True
    return False


def local_config_cases():
    """S2's folder list is local: the file and ORCH_GUARD_PROTECTED only add; a missing file or a bad line drops nothing."""
    saved = g.PROTECTED_WS
    missing = os.path.join(TMP, "no-such-file.txt")
    steps = []
    g.PROTECTED_WS = g.load_protected(PROTECTED_TXT, env="")
    steps.append(("a folder from the local file is blocked", verdict("Bash", "git add x", r"D:\dev\OtherProj")[1] == "S2"
                  and verdict("Write", {"file_path": r"D:\dev\ThirdProj\a.md", "content": "x"}, SHARED)[1] == "S2"))
    g.PROTECTED_WS = g.load_protected(missing, env="")
    steps.append(("no file: just the defaults", g.PROTECTED_WS == g.DEFAULT_PROTECTED))
    steps.append(("no file: that folder is no longer S2", verdict("Bash", "touch x", r"D:\dev\OtherProj")[0] == 0))
    steps.append(("no file: the other rules still block", verdict("PowerShell", H4_CMD, SHARED)[1] == "H4"
                  and verdict("Bash", "git add -A", SHARED)[1] == "S1"))
    g.PROTECTED_WS = g.load_protected(missing, env=r"D:\dev\EnvProj;;relative\x")
    steps.append(("ORCH_GUARD_PROTECTED adds folders", verdict("Bash", "touch x", r"D:\dev\EnvProj")[1] == "S2"))
    bad = os.path.join(TMP, "bad-protected.txt")
    with open(bad, "wb") as f:
        f.write(b"relative\\x\njunk\nC:\\\n::\n\"D:\\dev\\Quoted\"\n   \nD:\\dev\\Good\n")
    g.PROTECTED_WS = g.load_protected(bad, env="")
    steps.append(("a malformed line is skipped, the good ones still protect",
                  g.PROTECTED_WS == [r"d:\dev\quoted", r"d:\dev\good"]
                  and verdict("Bash", "touch x", r"D:\dev\Good")[1] == "S2"))
    g.PROTECTED_WS = saved
    steps.append(("writing the local list is H6",
                  verdict("Write", {"file_path": g.PROTECTED_FILE, "content": ""}, SHARED)[1] == "H6"
                  and verdict("Bash", "echo > ~/.claude/orch-guard-protected.txt", SHARED)[1] == "H6"))
    # the real hook, as Claude Code runs it, reads ~/.claude/orch-guard-protected.txt of the user it runs as
    fake_home = os.path.join(TMP, "home")
    os.makedirs(os.path.join(fake_home, ".claude"))
    payload = json.dumps({"tool_name": "Write", "tool_input": {"file_path": r"D:\dev\FromHome\a.md", "content": "x"},
                          "cwd": SHARED})
    env = {k: v for k, v in os.environ.items() if k.upper() != "ORCH_GUARD_PROTECTED"}
    env.update({"ORCH_GUARD_COMMON": g.COMMON, "USERPROFILE": fake_home, "HOME": fake_home})
    hook = lambda: subprocess.run([sys.executable, "-I", "-S", os.path.join(HERE, "orch_guard.py")], input=payload,
                                  capture_output=True, text=True, env=env, timeout=60)
    steps.append(("hook without the file lets it through", hook().returncode == 0))
    open(os.path.join(fake_home, ".claude", "orch-guard-protected.txt"), "w").write(r"D:\dev\FromHome" "\n")
    r = hook()
    steps.append(("hook with the file blocks it (S2)", r.returncode == 2 and "S2" in r.stderr))
    # unreadable (here: a folder where the file should be) = fail closed, for every call and with no override
    try:
        g.load_protected(TMP, env="")
        raised = False
    except g.ProtectedListError:
        raised = True
    steps.append(("an unreadable list raises instead of returning nothing", raised))
    lst = os.path.join(fake_home, ".claude", "orch-guard-protected.txt")
    os.remove(lst)
    os.makedirs(lst)
    payload = json.dumps({"tool_name": "Bash", "tool_input": {"command": "ORCH_GUARD_ALLOW=S2 ls"}, "cwd": SHARED})
    r = hook()
    steps.append(("hook with an unreadable list blocks even a read, no override",
                  r.returncode == 2 and "couldn't be read" in r.stderr))
    # encodings: a BOM is honoured (Notepad "Unicode", PowerShell 5.1 `>`); without one, strict UTF-8 or fail closed
    u16 = os.path.join(TMP, "u16.txt")
    open(u16, "wb").write("\r\n".join(["# list", r"D:\dev\Wide"]).encode("utf-16"))      # utf-16 writes a LE BOM
    steps.append(("UTF-16 LE with a BOM is read", g.load_protected(u16, env="") == [r"d:\dev\wide"]))
    cp = os.path.join(TMP, "cp1252.txt")
    open(cp, "wb").write(b"D:\\dev\\Good\nD:\\dev\\Caf\xe9\n")
    steps.append(("invalid UTF-8 fails closed", _raises(lambda: g.load_protected(cp, env=""))))
    link = os.path.join(TMP, "dangling.txt")
    try:
        os.symlink(os.path.join(TMP, "nowhere.txt"), link)
    except OSError:
        print("skip local-config: dangling link (this account can't create symlinks)")
    else:
        steps.append(("a dangling link fails closed", _raises(lambda: g.load_protected(link, env=""))))
    # the unreadable-list block comes FIRST: a crash in the rule checks can't skip it
    saved_err, saved_shell = g.PROTECTED_ERROR, g.check_shell
    g.PROTECTED_ERROR, g.check_shell = "test: unreadable", lambda *a: 1 / 0
    try:
        code = g.evaluate({"tool_name": "Bash", "tool_input": {"command": "ls"}, "cwd": SHARED})[0]
    except Exception:
        code = None
    g.PROTECTED_ERROR, g.check_shell = saved_err, saved_shell
    steps.append(("the unreadable-list block runs before the rule checks", code == 2))
    # any crash of the real hook blocks (exit 2), never lets the call through
    r1 = subprocess.run([sys.executable, "-I", "-S", os.path.join(HERE, "orch_guard.py")], input="not json",
                        capture_output=True, text=True, env=env, timeout=60)
    r2 = subprocess.run([sys.executable, "-I", "-S", os.path.join(HERE, "orch_guard.py")],
                        input=json.dumps({"tool_name": "Bash", "tool_input": "a string", "cwd": SHARED}),
                        capture_output=True, text=True, env={**env, "USERPROFILE": TMP, "HOME": TMP}, timeout=60)
    steps.append(("a crash of the hook blocks the call", r1.returncode == 2 and r2.returncode == 2
                  and "crashed" in r1.stderr and "crashed" in r2.stderr))
    # a crash at startup (module level, before main) goes through the excepthook: it must block too
    src = open(os.path.join(HERE, "orch_guard.py"), encoding="utf-8").read()
    anchor = "_HERE = os.path.dirname("
    boom = os.path.join(TMP, "boom_guard.py")
    open(boom, "w", encoding="utf-8").write(src.replace(anchor, "raise RuntimeError('startup boom')\n" + anchor, 1))
    r3 = subprocess.run([sys.executable, "-I", "-S", boom], input="{}", capture_output=True, text=True, env=env, timeout=60)
    steps.append(("a crash at startup blocks the call", anchor in src and r3.returncode == 2 and "startup boom" in r3.stderr))
    u16nobom = os.path.join(TMP, "u16-nobom.txt")
    open(u16nobom, "wb").write(r"D:\dev\Wide".encode("utf-16-le"))
    steps.append(("UTF-16 with no BOM fails closed", _raises(lambda: g.load_protected(u16nobom, env=""))))
    for name, ok in steps:
        print(("ok   " if ok else "FAIL ") + "local-config: " + name)
    return len(steps), sum(1 for _, ok in steps if not ok)


def _writable_retry(func, path, *_):
    """git marks object files read-only; Windows refuses to delete those until they are writable again."""
    os.chmod(path, stat.S_IWRITE)
    func(path)


def remove_tree(path):
    """Delete the throwaway tree (retrying read-only files) and report whether it is really gone."""
    for _ in range(3):
        if not os.path.exists(path):
            return True
        if sys.version_info >= (3, 12):
            shutil.rmtree(path, onexc=_writable_retry)
        else:
            shutil.rmtree(path, onerror=_writable_retry)
    return not os.path.exists(path)


def main():
    bad = 0
    for tool, inp, cwd, want in CASES:
        code, got = verdict(tool, inp, cwd)
        ok = (got == want) if want else (code == 0)
        bad += 0 if ok else 1
        print(("ok   " if ok else "FAIL ") + f"{tool:10} want={want} got={got}  {ascii(str(inp)[:70])}")
    n, b = allow_file_cases()
    total, bad = len(CASES) + n, bad + b
    n, b = local_config_cases()
    total, bad = total + n, bad + b
    subprocess.run(["git", "-C", SHARED, "worktree", "remove", "--force", wt], check=False)
    if not remove_tree(TMP):
        print(f"FAIL temp dir left behind: {TMP}")
        bad += 1
        total += 1
    print(f"{total - bad}/{total} ok")
    sys.exit(1 if bad else 0)


main()
