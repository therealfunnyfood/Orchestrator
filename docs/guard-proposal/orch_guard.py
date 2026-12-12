"""PreToolUse hook for this project's agent threads (modelled on another project's guard; proposal, not installed).

Claude Code runs it for Bash, PowerShell, Write, Edit, NotebookEdit: JSON on stdin; exit 2 plus a message
on stderr blocks the call. A speed bump against accidents, not a security boundary.

  S1  git writes that bypass the worktree flow: git add -A/./-u, commit -a, and in the SHARED main checkout
      reset (other than unstaging paths)/clean/checkout/switch/restore/stash/rebase/pull/merge (not --ff-only)/
      commit --amend. Worktrees and unrelated clones are fine; the git hooks guard what gets committed.
  S2  using a PROTECTED folder as a workspace (also when the session's cwd is there); only plain reads (cat, grep,
      git log ...) pass there: any interpreter or other command is blocked. The list is local, never in the repo:
      ORCH_GUARD_PROTECTED (paths separated by `;`) in the hook's environment, plus ~/.claude/orch-guard-protected.txt
      (one absolute path per line, # comments). Both only ADD folders: a missing file or a bad line removes nothing.
      Writing that file is H6.
  S3  recursive delete of /, a drive root or top-level folder, home, the repo, .git, a bare wildcard, an unset variable
  S4  killing orchestrator or claude by name (pkill -f, killall, taskkill /IM, Stop-Process -Name/-ProcessName,
      `gps x | Stop-Process`, wmic ... delete) unless the WHOLE command is exactly
      `Get-Process <name> | Where-Object Path -like '*target\\debug*' | Stop-Process` (-clike also; nothing else)
  S5  cargo test with --ignored/--include-ignored/--run-ignored, or a filter naming native_allow/allow_dialog,
      unless ORCH_UI_TESTS=hidden is assigned in the command. Bare `cargo test` passes.
  S6  input injection calls (SendInput(, SetCursorPos(, keybd_event(, SendKeys::, pyautogui ...) in a command or
      in a script you write (.ps1/.py/.bat ...; Rust sources and read-only/text commands are not scanned)
  S7  launching orchestrator.exe / cargo run without ORCH_HOME=<scratch dir> assigned in the command
  H1  any git push except plain `git push` or `git push origin main` (never forced, no refspec deletes)
  H4  writing the app's DATA (%LOCALAPPDATA%\\Orchestrator, %APPDATA%\\Orchestrator); reading is fine
  H5  touching the INSTALLED app (%LOCALAPPDATA%\\Programs\\Orchestrator), install.ps1, Orchestrator-Setup exes
  H6  writing this guard, the allow file, running its `allow` command, .claude/settings*.json, the user's
      ~/.claude/settings*.json or .git/hooks; also skipping the hooks (git commit --no-verify, core.hooksPath)

S rules: self-serve. Start a command with ORCH_GUARD_ALLOW=<rule>[,<rule>] (PowerShell: $env:ORCH_GUARD_ALLOW='S1';).
H rules (and "ALL") can never be lifted from inside a command. They need the user's quoted go: THE USER runs, in their
own terminal (the command is itself H6, so an agent cannot run it):
    python docs/guard-proposal/orch_guard.py allow H4 --minutes 30 --user "<the user's own words>" --by <owner>
which writes an allow-file that expires in at most 60 minutes. Every block, override and grant is appended to
<git common dir>/orch-guard.log (JSON lines), and so is a crash of the guard.
"""
import functools
import json
import os
import re
import subprocess
import sys
import time

BLOCK = 2       # the exit code Claude Code treats as "block this call"


def _crash_blocks(kind, value, tb):
    """Any exception the hook didn't handle (at import time too) blocks the call: a broken guard fails closed."""
    sys.stderr.write(f"orch_guard crashed, so this call is blocked: {value!r}\n")
    os._exit(BLOCK)


if __name__ == "__main__":
    sys.excepthook = _crash_blocks

_HERE = os.path.dirname(os.path.abspath(__file__))


def _find_common():
    """The shared .git folder of the repo this script belongs to (also when it runs from a worktree)."""
    try:
        r = subprocess.run(["git", "-C", _HERE, "rev-parse", "--path-format=absolute", "--git-common-dir"],
                           capture_output=True, text=True, timeout=10)
        if r.returncode == 0 and r.stdout.strip():
            return os.path.realpath(r.stdout.strip())
    except Exception:
        pass
    return os.path.realpath(os.path.join(_HERE, "..", "..", ".git"))


def norm(p):
    p = p.strip().strip("\"'")
    p = re.sub(r"^/([a-zA-Z])/", r"\1:/", p)           # /c/Users -> c:/Users
    return os.path.normcase(os.path.normpath(p)).replace("/", "\\")


COMMON = os.environ.get("ORCH_GUARD_COMMON") or _find_common()   # the env var is for the tests
REPO = os.path.normcase(os.path.dirname(COMMON))
HOME = norm(os.path.expanduser("~"))
DEFAULT_PROTECTED = []      # generic on purpose: each user lists their own folders locally (see S2 above)
PROTECTED_FILE = HOME + "\\.claude\\orch-guard-protected.txt"
USER_SETTINGS = [HOME + "\\.claude\\settings.json", HOME + "\\.claude\\settings.local.json", PROTECTED_FILE]
H_RULES = {"H1", "H4", "H5", "H6"}
READ_VERBS = {"sed", "awk", "cut", "sort", "uniq", "tr", "nl", "column", "jq", "od", "xxd", "hexdump", "strings", "less",
              "more", "ls", "dir", "cat", "type", "head", "tail", "grep", "rg", "egrep", "fgrep", "wc", "stat", "file",
              "get-childitem", "gci", "get-content", "gc", "test-path", "select-string", "get-item", "gi",
              "get-itemproperty", "get-filehash", "tree", "find", "diff", "fc", "echo", "write-host", "sls",
              "measure-object", "resolve-path", "get-acl", "sha256sum", "md5sum", "du", "realpath", "basename",
              "dirname", "get-date", "tasklist", "get-process", "ps", "pgrep", "cd", "pushd", "set-location",
              "push-location"}
TEXT_ONLY = {"git", "gh", "echo", "printf", "write-host", "write-output"}    # their quoted text is prose, not code
GIT_READ = {"log", "show", "status", "diff", "rev-parse", "rev-list", "ls-files", "ls-tree", "cat-file", "blame",
            "describe", "branch", "tag", "worktree", "config", "remote", "grep", "shortlog", "reflog", "merge-base",
            "for-each-ref", "name-rev", "count-objects", "check-ignore", "cherry", "show-ref", "diff-tree", "range-diff"}
GIT_READ_FLAGS_BAD = re.compile(r"\s(-d|-D|-m|-M|--delete|-f|--force|remove|prune|move|add|expire)\b")
UI_TEST_FILTER = re.compile(r"(?i)\b(native_allow|allow_dialog)")
INPUT_API = re.compile(
    r"(?i)(\b(SendInput|SendMessage[AW]?|PostMessage[AW]?|keybd_event|mouse_event|SetCursorPos|SetForegroundWindow|"
    r"BlockInput|ClipCursor|SendWait)\s*\(|SendKeys\]?::|\bSendKeys\.Send|\.SendKeys\s*\(|\bAppActivate\s*[(\"']|"
    r"\b(import|from)\s+(pyautogui|pynput)\b|\bpyautogui\.\w+\(|\bpynput\.|\b(nircmd|autohotkey)(\.exe)?\s+\S|"
    r"System\.Windows\.Automation|UIAutomationClient|\bInvokePattern\b)")
SCRIPT_EXT = (".ps1", ".psm1", ".py", ".bat", ".cmd", ".js", ".vbs", ".ahk", ".sh")
APP_INSTALLED = re.compile(r"(?i)programs[\\/]+orchestrator(?![\w-])")
APP_DATA = re.compile(r"(?i)(local|roaming)[\\/]+orchestrator(?![\w-])")
KILL = re.compile(
    r"(?i)(\bpkill\s+-\w*f|\bkillall\b|\btaskkill\b.*[/-]im\s+\S*(orchestrator|claude)|"
    r"\b(Stop-Process|spps|kill)\b.*\s-(n|na|nam|name|p|pr|pro|proc|process|processname)\s+\S*(orchestrator|claude)|"
    r"\b(Get-Process|gps|ps)\b\s+\S*(orchestrator|claude)\S*.*\|\s*(Stop-Process|spps|kill)\b|"
    r"\bwmic\b.*(orchestrator|claude).*\bdelete\b)")
# the one exempt kill, as an allow-list: the whole command must be exactly this (our own test instance, by its path)
OWN_KILL_EXACT = re.compile(r"(?i)\s*(Get-Process|gps)\s+[\w.-]+\s*\|\s*Where-Object\s+Path\s+-c?like\s+"
                            r"(['\"])\*target\\debug\*\2\s*\|\s*Stop-Process\s*")
# the one exempt run of a guard-folder script, as an allow-list: the whole command must be exactly this shape. Spaces/tabs only
# (no newline), no quotes, `;`, `&`, `|`, `<`, `>`, `$` or backticks can match, so chains, pipes and redirects fall through.
RELEASE_BUILD_EXACT = re.compile(r"python3?[ \t]+(\./)?tools[\\/]guard[\\/]release\.py[ \t]+build[ \t]+--sha[ \t]+[0-9a-f]{7,40}"
                                 r"[ \t]+--owner[ \t]+[\w.-]{1,64}([ \t]+--report-only)?", re.ASCII | re.IGNORECASE)
WRITE_HINT = re.compile(r"(?i)open\(|\.write|WriteAll|Set-Content|Add-Content|Out-File|New-Item|json\.dump|shutil|"
                        r"os\.(remove|unlink|rename|replace)|\.unlink|copy|move|rename|-pi\b")
INTERPRETERS = ("python", "python3", "py", "perl", "node", "ruby", "powershell", "pwsh")
INLINE_FLAG = re.compile(r"(?i)\s-([A-Za-z]*[ce]|command)(?=[\s\"']|$)")      # -c, -Ic, -pe, -c"..." (masked: -c"\x01..")
RM_REC = re.compile(
    r"(?i)(\brm\s+(-\w*[rR]\w*|--recursive)\b|\b(Remove-Item|ri|rd|rmdir|del|erase)\b.*\s-r(e(c(u(r(s(e)?)?)?)?)?)?\b|"
    r"\b(rd|rmdir|del)\s+/s\b|\bfind\s+\S+.*-delete\b)")
_PUSH_FORCE = re.compile(r"(?i)(^|\s)(--force\S*|--delete|--mirror|-d|-[a-z]*f[a-z]*)(\s|$)")


# ---------- text helpers ----------

def expand(text):
    """Resolve ~, $HOME, $X, ${X}, $env:X, ${env:X}, %X% from the real environment (unknown names stay as written)."""
    env = {k.upper(): v for k, v in os.environ.items()}

    def sub(m):
        name = next(g for g in m.groups() if g)
        return env.get(name.upper(), m.group(0))
    text = re.sub(r"\$\{env:(\w+)\}|\$env:(\w+)|\$\{(\w+)\}|\$([A-Za-z]\w+)|%(\w+)%", sub, text)
    return re.sub(r"(?<![\w$])~(?=[/\\\s\"']|$)", os.path.expanduser("~").replace("\\", "/"), text)


def _protected_entry(line):
    """One configured folder as a normalized absolute path, or None for a blank, comment or malformed line."""
    t = line.strip().strip("\"'").strip()
    if not t or t.startswith("#") or "\x00" in t:
        return None
    p = norm(expand(t)).rstrip("\\")
    return p if re.match(r"^([a-z]:\\.|\\\\[^\\]+\\[^\\]+)", p) else None    # a folder on a drive, or a UNC share


class ProtectedListError(Exception):
    """The protected-folders file exists but can't be read (a folder, no permission, locked): fail closed."""


def _decode_list(data):
    """UTF-8, or UTF-8/16/32 with a BOM (Notepad "Unicode", PowerShell 5.1 `>`). Strict: a bad byte raises."""
    for bom, enc in ((b"\xff\xfe\x00\x00", "utf-32"), (b"\x00\x00\xfe\xff", "utf-32"), (b"\xef\xbb\xbf", "utf-8-sig"),
                     (b"\xff\xfe", "utf-16"), (b"\xfe\xff", "utf-16")):
        if data.startswith(bom):
            text = data.decode(enc)
            break
    else:
        text = data.decode("utf-8")
    if "\x00" in text:          # e.g. UTF-16 saved with no BOM: it "decodes", but every line would be skipped
        raise UnicodeError("NUL characters: probably UTF-16 without a BOM")
    return text


def load_protected(path=None, env=None):
    """DEFAULT_PROTECTED + ORCH_GUARD_PROTECTED + the local file. Additive only: a MISSING file adds nothing, and a
    malformed entry is skipped on its own (the entries that do parse still protect). Any other read error raises
    ProtectedListError, and the guard then blocks every call until it is fixed."""
    out = list(DEFAULT_PROTECTED)
    entries = (os.environ.get("ORCH_GUARD_PROTECTED", "") if env is None else env).split(";")
    path = PROTECTED_FILE if path is None else path
    try:
        with open(path, "rb") as f:
            entries += _decode_list(f.read()).splitlines()
    except FileNotFoundError as e:
        if os.path.lexists(path):       # a dangling link or similar: something is there but unreadable
            raise ProtectedListError(f"the protected-folders file {path} couldn't be read ({e!r})") from e
    except Exception as e:
        hint = "; save it as UTF-8" if isinstance(e, UnicodeError) else ""
        raise ProtectedListError(f"the protected-folders file {path} couldn't be read ({e!r}{hint})") from e
    for e in entries:
        try:
            p = _protected_entry(e)
        except Exception:
            continue
        if p and p not in out:
            out.append(p)
    return out


try:
    PROTECTED_WS, PROTECTED_ERROR = load_protected(), ""
except ProtectedListError as _e:
    PROTECTED_WS, PROTECTED_ERROR = [], str(_e)


def mask(cmd):
    """Drop heredoc bodies; replace each quoted string by a numbered placeholder. Returns (masked text, quoted list)."""
    cmd = re.sub(r"<<-?\s*(['\"]?)(\w+)\1[^\n]*\n.*?\n\s*\2\b", " ", cmd, flags=re.S)
    cmd = re.sub(r"@(['\"])\s*\n.*?\n\1@", '""', cmd, flags=re.S)        # PowerShell here-strings
    quoted = []

    def keep(m):
        quoted.append(m.group(0))
        return '"\x01%d\x01"' % (len(quoted) - 1)
    cmd = re.sub(r'"(?:[^"\\]|\\.)*"', keep, cmd)
    cmd = re.sub(r"'[^']*'", keep, cmd)
    return cmd, quoted


def unmask(text, quoted, paths_only=False):
    """Put quoted strings back. paths_only: only those that are a single path-looking token (not prose)."""
    def back(m):
        q = quoted[int(m.group(1))]
        if paths_only and not re.fullmatch(r"[\"']?([A-Za-z]:[\\/]|/|~|\$|%)[^\s\"']*[\"']?", q):
            return '""'
        return q
    for _ in range(3):                      # a quoted string can hold another one (sh -c '... "x" ...')
        text = re.sub(r'"\x01(\d+)\x01"', back, text)
    return text


def strip_comments(masked):
    return re.sub(r"(?m)(^|\s)#.*$", "", masked)


def segments(masked):
    return [s.strip() for s in re.split(r"\r?\n|;|&&|\|\||\||(?<![>&])&(?![>&\d])", masked) if s.strip()]


def assigned(cmd, name, want=None):
    """True if a part of the command starts with NAME=<value> (bash) or $env:NAME='<value>' (PowerShell), value non-empty."""
    for part in re.split(r"\r?\n|;|&&", cmd):
        m = re.match(r"\s*(?:\w+=\S*\s+)*(?:" + name + r"=(?!\s)(\S+)|\$env:" + name + r"\s*=\s*(\S+))", part)
        if m:
            val = (m.group(1) or m.group(2)).strip("\"'")
            if val and (want is None or val == want):
                return True
    return False


def core(seg):
    """The command itself: leading VAR=x / $env:X='x' assignments removed."""
    return re.sub(r"^(\s*\$env:\w+\s*=\s*\S+\s*;?|\s*\w+=\S*\s+)+", "", seg).strip()


def first_word(seg):
    m = re.match(r"[&.]?\s*['\"]?([^\s'\"]+)", core(seg))
    w = os.path.basename(m.group(1).replace("\\", "/")).lower() if m else ""
    return w[:-4] if w.endswith(".exe") else w


def _writes(seg):
    """A redirection to a real file, tee, -delete, -exec or Out-File makes a 'read' command a write."""
    s = re.sub(r"\d*>&\d|\d*>>?\s*(/dev/null|\$null|nul)\b", " ", seg, flags=re.I)
    return bool(re.search(r">|\btee\b|-delete\b|-exec\b|\bOut-File\b|\bSet-Content\b|\bAdd-Content\b", s, re.I))


def is_read_only(seg):
    if _writes(seg):
        return False
    w = first_word(seg)
    if w in ("sed", "perl") and re.search(r"\s-[a-zA-Z]*i", seg):
        return False
    if w == "git":
        sub, _ = git_parts(seg)
        return bool(sub in GIT_READ and not GIT_READ_FLAGS_BAD.search(" " + seg))
    return w in READ_VERBS


def git_parts(seg):
    """(subcommand, args) of a git invocation, skipping global options; (None, []) if this isn't one."""
    m = re.search(r"(?:^|[\s&(])git(?:\.exe)?\s+(.*)$", seg)
    if not m:
        return None, []
    toks = m.group(1).split()
    i = 0
    while i < len(toks):
        t = toks[i]
        if t in ("-C", "-c", "--git-dir", "--work-tree", "--namespace"):
            i += 2
        elif t.startswith("-") and t != "--":
            i += 1
        else:
            break
    return (toks[i], toks[i + 1:]) if i < len(toks) else (None, [])


def git(cwd, *args):
    try:
        r = subprocess.run(["git", "-C", cwd, *args], capture_output=True, text=True, timeout=10)
        return r.stdout.strip() if r.returncode == 0 else ""
    except Exception:
        return ""


@functools.lru_cache(maxsize=256)
def repo_kind(d):
    """'shared' (this repo's main checkout), 'worktree' (a worktree of this repo) or '' (anything else)."""
    if not d or not os.path.isdir(d):
        return ""
    common = git(d, "rev-parse", "--path-format=absolute", "--git-common-dir")
    if not common or norm(os.path.dirname(common.rstrip("/\\"))) != REPO:
        return ""
    gitdir = git(d, "rev-parse", "--path-format=absolute", "--git-dir")
    return "shared" if norm(gitdir) == norm(common) else "worktree"


def under(path_text, root):
    p = norm(path_text) if path_text else ""
    return p == root or p.startswith(root + "\\")


def mentions(text, root):
    t = text.lower().replace("/", "\\")
    t = re.sub(r"(^|[\s\"'=(])\\([a-z])\\", r"\1\2:\\", t)
    return re.search(re.escape(root) + r"(?![\w.-])", t) is not None


def protected_kinds(text):
    kinds = set()
    if any(mentions(text, ws) for ws in PROTECTED_WS):
        kinds.add("S2")
    if APP_INSTALLED.search(text):
        kinds.add("H5")
    elif APP_DATA.search(text):
        kinds.add("H4")
    return kinds


# ---------- allow / log ----------

def common_dir():
    return COMMON


def log(kind, rule, text):
    try:
        with open(os.path.join(common_dir(), "orch-guard.log"), "a", encoding="utf-8") as f:
            f.write(json.dumps({"t": time.strftime("%Y-%m-%dT%H:%M:%S"), "kind": kind, "rule": rule,
                                "text": text[:300]}) + "\n")
    except OSError:
        pass


def allow_file_rules():
    """Live grants from the allow-file. Only real rule names count (no ALL)."""
    try:
        with open(os.path.join(common_dir(), "orch-guard-allow.json"), encoding="utf-8") as f:
            return {k for k, exp in json.load(f).items() if re.fullmatch(r"[SH]\d+", k) and float(exp) > time.time()}
    except (OSError, ValueError, TypeError, AttributeError):
        return set()


def inline_allowed(text):
    """S rules named by an ORCH_GUARD_ALLOW=... assignment at the start of a command part. H rules and ALL: never."""
    got = set()
    for part in re.split(r"\r?\n|;|&&", text):
        m = re.match(r"\s*(?:\$env:)?ORCH_GUARD_ALLOW\s*=\s*['\"]?([A-Za-z0-9,]+)", part)
        if m:
            got |= {x.upper() for x in m.group(1).split(",") if re.fullmatch(r"[sS]\d+", x)}
    return got


# ---------- the checks ----------

def push_ok(args):
    flags = " ".join(a for a in args if a.startswith("-"))
    if {"--tags", "--all", "--prune", "--mirror"} & set(a for a in args if a.startswith("-")):
        return False
    if _PUSH_FORCE.search(" " + flags + " "):
        return False
    pos = [a for a in args if not a.startswith("-") and not re.match(r"\d*>", a)]
    if any(a.startswith(("+", ":")) or ":" in a for a in pos):
        return False
    if len(pos) == 2 and pos[0] == "origin" and re.fullmatch(r"v\d+\.\d+\.\d+(-\d+)?", pos[1]):
        return True                          # the release flow pushes its version tag
    return pos in ([], ["origin"], ["origin", "main"])


def reset_ok(args):
    """`git reset [-q] [--] <paths>` only unstages. Anything that moves HEAD or the files is not ok."""
    if any(a in ("--hard", "--merge", "--keep") for a in args):
        return False
    if "--" in args:
        i = args.index("--")
        before = [a for a in args[:i] if not a.startswith("-")]
        return before in ([], ["HEAD"]) and len(args) > i + 1      # `reset HEAD~1 --` still moves HEAD
    return not [a for a in args if not a.startswith("-")]


def write_targets(seg):
    """Paths this segment writes or deletes (best effort), expanded."""
    toks = core(seg).split()
    w = first_word(seg)
    out = [t for t in re.findall(r">>?\s*(\S+)", re.sub(r"\d*>&\d", " ", seg)) if t not in ("/dev/null", "$null", "nul")]
    if w in ("tee", "rm", "del", "erase", "ri", "remove-item", "rd", "rmdir", "set-content", "add-content", "out-file", "sc", "ac"):
        out += [t for t in toks[1:] if not t.startswith("-")]
    if w in ("sed", "perl") and any(t.startswith(("-i", "-pi")) for t in toks):
        out += [t for t in toks[1:] if not t.startswith("-")]
    if w in ("cp", "mv", "copy", "move", "copy-item", "move-item", "cpi", "mi", "install"):
        pos = [t for t in toks[1:] if not t.startswith("-")]
        out += pos if w in ("mv", "move", "move-item", "mi") else pos[-1:]      # a moved source disappears too
    if w.startswith(("python", "perl", "node", "ruby", "powershell", "pwsh")) and re.search(
            r"open\(|\.write|WriteAll|Set-Content|Out-File|-pi", seg):
        out += toks
    return [expand(t.strip("\"'")) for t in out]


def guard_paths():
    """(regex over text) of the files only the user may change."""
    return re.compile(r"(?i)(tools[\\/]+guard[\\/]|docs[\\/]+guard-proposal[\\/]|\.claude[\\/]+settings[\w.]*\.json|"
                      r"\.git[\\/]+hooks|orch-guard-allow|orch-guard-protected|orch-guard\.log)")


def is_guard_path(p):
    n = norm(p) if p else ""
    if guard_paths().search(p.replace("/", "\\")) is None and n not in USER_SETTINGS:
        return False
    if n in USER_SETTINGS:
        return True
    # a path that belongs to some other clone (a temp clone's .git/hooks) is not ours
    if os.path.isabs(p) or re.match(r"^[A-Za-z]:", n):
        return under(n, REPO) or n.startswith(os.path.normcase(os.path.dirname(COMMON)).rstrip("\\") + "\\")
    return True


def _names_guard(seg, quoted, cur):
    """A segment that is not a plain read names the guard, the allow file or .git/hooks ANYWHERE in its text (inline code
    in quotes included): H6. Interpreters (python tools/x.py runs) need a write-looking call too; git/echo text is prose."""
    w = first_word(seg)
    if w in TEXT_ONLY or is_read_only(seg):
        return False
    text = expand(unmask(seg, quoted))
    if w.startswith(INTERPRETERS) and not WRITE_HINT.search(text) and not INLINE_FLAG.search(seg):
        return False                       # (an inline -c/-e snippet naming a guard path is always H6)
    for tok in re.split(r"[\s'\"(),=]+", text):
        if tok and guard_paths().search(tok.replace("/", "\\")):
            if is_guard_path(tok if os.path.isabs(tok) or re.match(r"[A-Za-z]:", tok) else os.path.join(cur, tok)):
                return True
    return False


def check_shell(cmd, cwd, depth=0):
    """Return a list of (rule, reason)."""
    hits = []
    masked, quoted = mask(cmd)
    segs = segments(strip_comments(masked))
    cur = cwd or "."
    inherited = protected_kinds(cur)
    release_ok = len(segs) == 1 and RELEASE_BUILD_EXACT.fullmatch(cmd.strip(" \t")) is not None
    for seg in segs:
        raw = expand(unmask(seg, quoted, paths_only=True))      # path-looking quoted tokens restored, vars expanded
        w = first_word(seg)
        # directory tracking
        m = re.match(r"(?i)(?:cd|pushd|set-location|push-location)\s+(?:-path\s+)?(\S+)", core(seg))
        if m:
            p = expand(unmask(m.group(1), quoted)).strip("\"'")
            p = re.sub(r"^/([a-zA-Z])/", r"\1:/", p)
            cur = p if os.path.isabs(p) else os.path.join(cur, p)
            inherited = protected_kinds(cur)
            continue
        gdir = cur
        mc = re.search(r"\bgit(?:\.exe)?\s+(?:-\S+\s+)*?-C\s+(\"\x01\d+\x01\"|\S+)", seg)
        if mc:
            p = expand(unmask(mc.group(1), quoted)).strip("\"'")
            p = re.sub(r"^/([a-zA-Z])/", r"\1:/", p)
            gdir = p if os.path.isabs(p) else os.path.join(cur, p)
        mg = re.search(r"--(?:git-dir|work-tree)[= ]\s*(\"\x01\d+\x01\"|\S+)", seg)     # --git-dir=<main>/.git names the repo too
        if mg:
            p = expand(unmask(mg.group(1), quoted)).strip("\"'")
            p = re.sub(r"^/([a-zA-Z])/", r"\1:/", p)
            p = (p if os.path.isabs(p) else os.path.join(cur, p)).rstrip("/\\")
            gdir = os.path.dirname(p) if re.search(r"[\\/]\.git$", p) else p
        kind = repo_kind(gdir)
        sub, args = git_parts(seg)

        # bash -c '...' / powershell -c "..." : check the inner script too
        mi = re.match(r"(?i)(bash|sh|zsh|pwsh|powershell|cmd)(\.exe)?\s+(?:-\S+\s+)*-(?:c|command|/c)\s+(\"\x01\d+\x01\")", core(seg))
        if mi and depth < 2:
            inner = unmask(mi.group(3), quoted)[1:-1]
            hits += check_shell(inner, cur, depth + 1)

        if sub:
            hits += _git_hits(seg, sub, args, kind, gdir)
        # launching / testing
        cw = core(seg)
        launches = (w in ("orchestrator", "start-process", "start") and re.search(r"(?i)orchestrator", seg)) or \
            re.match(r"(?i)cargo\s+run\b", cw)
        if launches and not assigned(cmd, "ORCH_HOME"):
            hits.append(("S7", "launch only with ORCH_HOME=<scratch dir> assigned in the same command"))
        if re.search(r"(?i)(--ignored|--include-ignored|--run-ignored)", seg) and re.search(r"(?i)\bcargo\b|\.exe\b|deps[\\/]", seg) \
                or re.match(r"(?i)cargo\s+(test|t|nextest)\b", cw) and UI_TEST_FILTER.search(cw):
            if not assigned(cmd, "ORCH_UI_TESTS", "hidden"):
                hits.append(("S5", "this run would execute the UI/native_allow tests (windows on the user's desktop); "
                                   "run them only through the hidden-desktop runner, with ORCH_UI_TESTS=hidden assigned in the command"))
        # protected places (reading is fine; a redirect makes a read a write)
        own = protected_kinds(raw)
        kinds = own | inherited
        # anything that isn't read-only is blocked, whether the place is named here or we only cd'd into it (or the
        # session started there). No exceptions for interpreters: reading is cat/grep/git log and friends.
        if kinds and not is_read_only(raw if _writes(raw) else seg):
            for rule in sorted(kinds):
                hits.append((rule, {"S2": "that folder is protected (not a workspace for this project); reading is fine",
                                    "H5": "never launch, stop, install over or change the installed app",
                                    "H4": "never write the app's data dir; use a scratch ORCH_HOME"}[rule]))
        if re.match(r"(?i)(&\s*)?\S*orchestrator-setup[\w.-]*\.exe", core(seg)) or \
                re.match(r"(?i)(start-process|start|&|cmd\s+/c|(powershell|pwsh)(\.exe)?\s+(-\S+\s+)*-file)\s*\S*"
                         r"(orchestrator-setup[\w.-]*\.exe|install\.ps1)", core(seg)) or \
                re.match(r"(?i)(\.[\\/])?install\.ps1\b", core(seg)):    # run, not merely hashed or copied
            hits.append(("H5", "the installer replaces the installed app"))
        # deletes
        if RM_REC.search(seg):
            toks = [t for t in re.findall(r"\"\x01\d+\x01\"|\S+", core(seg))[1:] if not t.startswith(("-", "/s", "/q"))]
            if w == "find":
                toks = toks[:1]                  # only the starting folder matters
            for t in toks:
                orig = unmask(t, quoted).strip("\"'")
                var = re.match(r"\$\{?(\w+)\}?[\\/]", orig)
                unset = var and var.group(1).upper() not in {k.upper() for k in os.environ} and \
                    not re.search(r"\b" + re.escape(var.group(1)) + r"\s*=", cmd)
                x = expand(orig)
                if w == "find" and x in (".", ".."):
                    x = os.path.normpath(os.path.join(cur, x))        # find . : whatever folder we are in
                nx = norm(x) if x not in ("*", ".", "..", "~") else x
                parts = [p for p in re.split(r"[\\/]", nx) if p and not p.endswith(":")]
                top = bool(re.match(r"^[a-z]:", nx)) and len(parts) <= 1
                bad = (x in ("*", ".", "..", "~", "/") or unset or top or nx in (HOME, REPO) or
                       re.search(r"(^|[\\/])\.git$", x) or re.fullmatch(r"/[a-zA-Z]", x))
                if bad:
                    hits.append(("S3", f"recursive delete of '{orig}'"))
        # the guard itself, and the hooks it relies on
        if any(is_guard_path(t if os.path.isabs(t) or re.match(r"[A-Za-z]:", t) else os.path.join(cur, t))
               for t in write_targets(raw)) or (not release_ok and _names_guard(seg, quoted, cur)) or (
                re.search(r"orch_guard\.py\s+allow\b", seg) and first_word(seg) in ("python", "python3", "py")):
            hits.append(("H6", "the guard, its allow file, project/user settings and git hooks change only with the user's go"))

    # kills by name (the whole command: `gps x | Stop-Process` spans a pipe)
    full = expand(unmask(strip_comments(masked), quoted, paths_only=False))
    if KILL.search(full) and not OWN_KILL_EXACT.fullmatch(cmd):
        hits.append(("S4", "kill by PID, or filter on our own test instance's path; never by name (it would hit the installed app or other claude sessions)"))
    # input injection: real calls, not words in a grep, a commit message or a doc
    code_text = " ".join(unmask(s, quoted) for s in segs if first_word(s) not in TEXT_ONLY and not is_read_only(s))
    if INPUT_API.search(code_text):
        hits.append(("S6", "input injection would act on the user's desktop"))
    for m in re.finditer(r"(?:-File\s+|\bpython3?\s+(?:-\w+\s+)*|\bpowershell(?:\.exe)?\s+[^|;]*?)([^\s\"']+\.(?:ps1|py|bat|cmd|vbs|ahk|js))", cmd):
        p = expand(m.group(1))
        p = p if os.path.isabs(p) else os.path.join(cwd or ".", p)
        if is_guard_path(p):
            continue                          # the guard's own files name the APIs they look for
        try:
            with open(p, encoding="utf-8", errors="ignore") as f:
                if INPUT_API.search(f.read(400000)):
                    hits.append(("S6", f"{os.path.basename(p)} contains input-injection calls"))
        except OSError:
            pass
    return hits


def _git_hits(seg, sub, args, kind, gdir):
    hits = []
    flags = [a for a in args if a.startswith("-")]
    pos = [a for a in args if not a.startswith("-")]
    if sub == "add" and ((not pos and any(f in ("--all", "--update") or re.fullmatch(r"-[a-zA-Z]*[Au][a-zA-Z]*", f) for f in flags))
                         or any(p in (".", "./", ":/", "*") for p in pos)):     # -A with named paths is pathspec-limited
        hits.append(("S1", "stage named paths only (no git add -A / . / -u)"))
    if sub == "commit" and any(f == "--all" or re.fullmatch(r"-[a-zA-Z]*a[a-zA-Z]*", f) for f in flags):
        hits.append(("S1", "no git commit -a; stage named paths"))
    if kind == "shared":
        if (sub == "restore" and "--staged" in flags and not {"--worktree", "-W"} & set(flags)):
            pass                                  # `git restore --staged <paths>` only unstages
        elif sub in ("clean", "checkout", "switch", "restore", "stash", "rebase", "pull", "filter-branch", "filter-repo",
                   "cherry-pick", "revert") or (sub == "merge" and "--ff-only" not in flags) or \
                (sub == "reset" and not reset_ok(args)):
            hits.append(("S1", "history/worktree-changing git in the shared main checkout; work in a worktree"))
        if sub == "commit" and "--amend" in flags:
            hits.append(("S1", "no amend on main; fix with a new commit"))
    if kind and ("--no-verify" in flags or (sub == "commit" and any(re.fullmatch(r"-[a-zA-Z]*n[a-zA-Z]*", f) for f in flags))
                 or re.search(r"core\.hooksPath", seg, re.I)):
        hits.append(("H6", "skipping the git hooks (--no-verify, core.hooksPath) needs the user's go"))
    if kind and sub == "push" and not push_ok(args):
        hits.append(("H1", "the only push allowed is plain `git push` or `git push origin main`, never forced"))
    return hits


def check_write(tool_input, cwd):
    hits = []
    path = tool_input.get("file_path") or tool_input.get("notebook_path") or ""
    if not path:
        return hits
    p = expand(path)
    p = p if os.path.isabs(p) else os.path.join(cwd or ".", p)
    np = norm(p)
    if APP_INSTALLED.search(p):
        hits.append(("H5", "never write the installed app"))
    elif APP_DATA.search(p):
        hits.append(("H4", "never write the app's data dir"))
    for ws in PROTECTED_WS:
        if under(np, ws):
            hits.append(("S2", f"{ws} is not a workspace for this project"))
    if is_guard_path(p):
        hits.append(("H6", "the guard, its allow file, project/user settings and git hooks change only with the user's go"))
    if np.endswith(SCRIPT_EXT):
        body = " ".join(str(tool_input.get(k, "")) for k in ("content", "new_string")) + \
            " ".join(str(e.get("new_string", "")) for e in tool_input.get("edits", []) or [])
        if INPUT_API.search(body):
            hits.append(("S6", "input injection in a script"))
    return hits


def evaluate(payload):
    name = payload.get("tool_name", "")
    ti = payload.get("tool_input", {}) or {}
    cwd = payload.get("cwd") or os.getcwd()
    if name not in ("Bash", "PowerShell", "Write", "Edit", "MultiEdit", "NotebookEdit"):
        return 0, ""
    if PROTECTED_ERROR:     # first, and with no override: an unreadable list must not mean "nothing is protected"
        log("block", "S2", str(ti)[:200])
        return BLOCK, (f"Orchestrator guard blocked this (S2: {PROTECTED_ERROR}). Every call is blocked until the user "
                       "fixes or removes that file in their own terminal; no override.")
    if name in ("Bash", "PowerShell"):
        subject = ti.get("command", "")
        hits = check_shell(subject, cwd)
        allow = allow_file_rules() | inline_allowed(subject)
    elif name in ("Write", "Edit", "MultiEdit", "NotebookEdit"):
        subject = ti.get("file_path", "")
        hits = check_write(ti, cwd)
        allow = allow_file_rules() | inline_allowed(" ".join(str(ti.get(k, "")) for k in ("content", "new_string")))
    else:
        return 0, ""
    blocked, seen = [], set()
    for rule, why in hits:
        if rule in seen:
            continue
        seen.add(rule)
        if rule in allow:
            log("override", rule, subject)
        else:
            blocked.append((rule, why))
    if not blocked:
        return 0, ""
    for rule, why in blocked:
        log("block", rule, subject)
    s_rules = [r for r, _ in blocked if r not in H_RULES]
    how = []
    if s_rules:
        how.append(f"S rules: start the command with ORCH_GUARD_ALLOW={','.join(s_rules)} (PowerShell: $env:ORCH_GUARD_ALLOW='...';)")
    if any(r in H_RULES for r, _ in blocked):
        how.append("H rules can't be lifted from inside a command: ask the user for their go (they run `orch_guard.py allow` themselves)")
    return 2, ("Orchestrator guard blocked this (" + "; ".join(f"{r}: {w}" for r, w in blocked) + "). Don't work around it. "
               + " | ".join(how) + ". Rules: docs/guard-proposal/orch_guard.py header.")


def cmd_allow(argv):
    import argparse
    ap = argparse.ArgumentParser(prog="orch_guard.py allow")
    ap.add_argument("rule")
    ap.add_argument("--minutes", type=int, default=30)
    ap.add_argument("--user", required=True, help="the user's own words approving this")
    ap.add_argument("--by", required=True, help="who is granting it")
    a = ap.parse_args(argv)
    if not re.fullmatch(r"[SHsh]\d+", a.rule):
        sys.exit("rule must look like H4 or S1")
    path = os.path.join(common_dir(), "orch-guard-allow.json")
    try:
        with open(path, encoding="utf-8") as f:
            cur = json.load(f)
    except (OSError, ValueError):
        cur = {}
    cur = {k: v for k, v in cur.items() if float(v) > time.time()}   # drop expired grants
    cur[a.rule.upper()] = time.time() + min(max(a.minutes, 1), 60) * 60
    with open(path, "w", encoding="utf-8") as f:
        json.dump(cur, f)
    log("allow-file", a.rule.upper(), f"by {a.by}: {a.user}")
    print(f"allowed {a.rule.upper()} for {min(max(a.minutes, 1), 60)} min (by {a.by}): {a.user}")


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "allow":
        return cmd_allow(sys.argv[2:])
    try:
        payload = json.load(sys.stdin)
        code, msg = evaluate(payload)
    except Exception as e:   # a broken guard fails closed: block the call, leave a trace
        try:
            log("crash", "-", repr(e))
        finally:
            sys.stderr.write(f"orch_guard crashed, so this call is blocked: {e!r}\n")
            sys.exit(BLOCK)
    if msg:
        sys.stderr.write(msg + "\n")
    sys.exit(code)


if __name__ == "__main__":
    main()
