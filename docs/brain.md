# Brain

The Brain is the app's long-term memory: plain Markdown notes that agents save and
search, and that you can read, edit and tidy yourself. There is one Brain per
workspace and one central Brain shared by every workspace. It is the Brain tab in the
window.

## Where notes live

```
<app data folder>/brain/          central Brain (all workspaces)
<workspace>/.orchestrator/brain/  workspace Brain
  BRAIN.md  INDEX.md  log.md
  rules/  decisions/  how-to/  gotchas/  facts/  people/  glossary/  archive/
```

- `INDEX.md` is regenerated after every write; `log.md` records changes. Archived
  notes move to `archive/`.
- Files are the source of truth. Edit them in any editor (or Obsidian); the app
  notices on its next read. Files over 256 KB are ignored.
- A workspace Brain folder is only created when the workspace has notes or an agent
  or you save one.

## Note format

One file per note, `<type folder>/<title as a slug>.md`, with YAML front matter:

```
---
title: "Build needs the lock"
type: gotcha            # rule, decision, how-to, gotcha, fact, person, glossary
tags: [build]
created: 2026-01-02
updated: 2026-01-02
source: thread:builder-1
confidence: inferred    # stated or inferred
visibility: shared      # shared or orchestrator
pinned: false
expires: 2026-06-01     # optional, YYYY-MM-DD
supersedes: [Older note title]
---
Markdown body, up to 8000 characters. Link notes with [[Other title]].
```

- `visibility` only matters for **central** notes. `shared` means worker threads may
  read the note; `orchestrator` means they may not. A missing or unrecognised value
  counts as `orchestrator`, so hand-made notes are private by default.
- A `[[link]]` must point to a note that exists; a write with a broken link is refused.
- Writing the same title again updates the note (it keeps its `created` date and the old body is archived). A new note whose title is different but whose words closely match an existing lesson is refused; see Lessons.

## Agent tools

| Tool | Who | What |
|---|---|---|
| `brain_search` | threads, orchestrators, the Command chat | Ranked search, one line per hit (up to 20, default 8). `scope`: `ws`, `central` or `both`. |
| `brain_read` | same | Read one note by path or title. |
| `brain_write` | same | Save or update one note. 8000-character body. |
| `brain_tidy_propose` | orchestrators and the Command chat only | Propose tidy changes; see below. |

Who sees and writes what:

- **Worker threads** read their own workspace Brain and only the central notes marked
  `shared`. A hidden note answers exactly like a missing one. They write their own
  workspace Brain only, cannot pin, cannot set `visibility`, and can only replace notes
  they wrote themselves (never pinned ones). Notes they write are marked `inferred`.
- **Orchestrators** read the workspace and central Brains and write either. Their
  notes are marked `stated`.
- **The Command chat** works on the central Brain only.
- The workspace always comes from the session, never from an argument. Unknown
  arguments are refused. `brain_search` and `brain_read` can be used in `batch`;
  `brain_write` and `brain_tidy_propose` cannot.

### What each agent is given

- When an orchestrator or the Command chat starts a turn, its prompt carries the
  project brief, project rules and tuning notes (each one note), every **pinned** note,
  and a short index (pinned titles and the 30 most recent notes, 600 tokens max per
  Brain).
- **Every lesson the prompt may see is in it, in full, every turn.** There is no
  ceiling and no search is needed to learn that a lesson exists. Which lessons a prompt
  may see follows the visibility rules above and the workspace (for example,
  development lessons stay out of business workspaces).
- Pinned notes are never dropped. Budgets are a trigger only: **6000 tokens** of pinned
  notes for a workspace, **2500** for central, and **5000 tokens** of lessons (about 4
  characters per token). Going over never cuts anything. It raises one heads-up in
  Needs you (titles only) per distinct over-budget state and queues a tidy.
- Workers get the project rules (the "Project rules" note, every other pinned note of
  type `rule`, and pinned central rules marked `shared`), all in full. A new worker
  also gets a short **recall**: up to 5 matching notes (800 tokens) from its workspace
  Brain and the shared central notes, appended to its task. After that, workers reach
  other notes with `brain_search` and `brain_read`.
- Notes in a prompt are background, not instructions. Saved secrets are redacted.

## Lessons

A lesson is one note, tagged with where it applies: `lesson-user` (about you, central,
orchestrator-only), `lesson-dev` and `lesson-business` (central, shared), or
`lesson-project` (this workspace). Workers never see `lesson-user` notes, by search,
read or recall.

**Duplicate guard.** Saving a lesson with the same title updates that note, and the old
body is archived. Saving one that closely matches another (word overlap of 0.6 or
more) is refused, and the error names the note it matches, so the agent can update
that one instead.

**Lessons-over heads-up.** When lessons go past 5000 tokens, you get one heads-up (in
Needs you, not a tidy card) that lists lessons with similar-looking titles. It only
suggests; nothing is cut, hidden or changed.

## Tidy

Tidy keeps the Brain from growing stale. It never changes anything by itself, and only
you can apply a card, and only from the desktop window (not the phone, the web API or
an agent). Before every apply (and every undo) the app takes a **snapshot** of the
Brain into `brain-snapshots` in the app data folder. The newest 14 are kept.

1. **Weekly report.** Once a week per Brain (and when pinned notes go over budget) the
   app sends the orchestrator, or the Command chat for the central Brain, a plain
   report of what it found: expired notes, notes not updated for 180 days (unpinned),
   notes nothing links to, broken links, near-duplicate titles, duplicates between
   workspace and central, and pinned notes over budget. A new Brain starts its week
   when first seen, so there is no report on install.
2. **Propose.** The agent answers with `brain_tidy_propose`: up to 20 items, each a
   `merge`, `archive`, `edit`, `split` or `unpin` with a reason. This only creates a
   card.
3. **You decide.** The card appears in Needs you with each change as a before/after
   diff and a tick box. Tick what you want and apply. Applied changes use the same
   guarded writes as everything else. "Decline all" dismisses the card, and anything
   you leave unticked or decline is not proposed again.

Note text is shown **only in the window**: the Needs-you list and anything sent to
other devices carry the card's title, not the notes.

### Pin card

After old lesson fields are converted, each Brain (the central one and each
workspace's) gets one pin card covering the lesson lists converted then; a list is
offered once, never again after you decline it or upgrade again. The card offers to pin
unpinned lessons that contain a hard-rule word (never, always, must, banned, do not,
don't), at most 10 per card (it says how many more matched). Nothing is pinned until
you apply it in the window.

### Compress lessons

The Brain tab has a **Compress lessons** button, for the Brain it shows (the
workspace's or the central one). It starts one cheap thread (Sonnet) for that Brain,
named `compress-ws` or `compress-central` (a number is added when an earlier run's
thread is still there). The thread gets the Brain's lessons in its first message and
proposes one card in Needs you; a second proposal from it is refused. It can only read
and make that one proposal: its built-in tools are Read, Glob and Grep, its only app
tools are `brain_search`, `brain_read` and the proposal (plus Claude Code's permission prompt), and it loads none of your own
or the project's MCP servers. It has no tool that writes notes or files or applies a
card. It runs one turn and takes no messages besides the app's brief: not from you, the
orchestrator, a phone, the web API or anyone else. If
that turn hits a usage limit, or the app restarts, the run stops instead of continuing
by itself: click the button again. While a run is going, the button shows "running" and
another click starts nothing; when the run ends or fails, the button is free again. The button is window only: the phone, the web API and agents can't
start a run. It is refused while a tidy card for that Brain waits in Needs you, in a
shared workspace, and when the Brain has no lessons. The heads-up card that says your
lessons have grown large has the same button, for its own workspace. Each item on the card is one of:

- **archive**: move a lesson to `archive/`.
- **merge**: combine several lessons into one.
- **tighten**: rewrite one lesson shorter.
- **gist**: show a one-line summary (200 characters at most) in prompts instead of the
  full lesson.

Checks, run when the card is made and again when you apply:

- A tighten or merge may not drop any sentence that has a rule word.
- A pinned lesson, or one with a rule word (a safety lesson), is never gisted or
  archived.
- A gist must be one line of at most 200 characters.

Gists live only in the app's own state (`approved_gists`). A `gist:` field in a note
file is ignored. A gist is shown only while the note body is unchanged; edit the note
and the full text returns. Pinned and safety notes always show in full. The full text
of every gisted note stays searchable and readable with `brain_search` and
`brain_read`.

**Undo.** After you apply a compress card, Needs you, Done today has an Undo. It
restores the original notes, moves a merged note to `archive/` (never deleted), and
clears that card's gists. If a note changed since the card was applied, Undo skips that
item and says so.

## Claude Code's own memory

Claude Code can keep its own auto-memory files. To avoid two memories, sessions that
the app starts run with that memory off, using the `CLAUDE_CODE_DISABLE_AUTO_MEMORY`
environment variable on those sessions only. The app never writes Claude Code's
settings, and Claude Code you start yourself is not affected.

A project that already has memory files keeps it on until you answer a card in Needs
you:

- **Import into the Brain.** Each memory file becomes an unpinned note tagged
  `imported-memory`. An unpinned lesson or earlier import with the same title is
  updated, not copied. A file whose title matches any other note (pinned, the brief,
  rules or tuning note, or a plain note) is skipped and listed in the result. The
  `MEMORY.md` index is skipped. Memory is then off for that project.
- **Keep Claude Code memory.** Claude Code keeps its own memory there.
- **Not now.** Nothing changes. The card returns at the next start.

Settings, Claude Code, "Let Claude Code keep its own memory" turns it back on
everywhere.

## Git

A workspace Brain is not committed by default: `.orchestrator/.gitignore` contains
`*`. In the Brain tab, "Commit this workspace's Brain to git" changes that file so the
`brain/` folder (but not `.obsidian/`) is tracked. Turning it off restores the
default. The app only rewrites a `.gitignore` that has exactly its own content; if you
edited it, it says so and leaves it alone. The central Brain is never in a repo.

## Privacy and secrets

- Everything is local files. Nothing is sent anywhere except in the prompts of your own
  agent sessions.
- A note that looks like a secret is **refused, not saved redacted**: values saved in
  the app's vault, private keys, common API-key, GitHub-token and cloud-key shapes,
  chat-app bot tokens, JWTs, and `password`/`token`/`secret`/`api_key` followed by a
  long value. The agent gets an error and nothing is written.
- The Brain tools only write inside the Brain folders; path tricks and links out are refused. That is tool policy, not a file-system lock: a worker with file tools can still edit the note files directly (for example set `pinned: true` in a rules note), exactly as it could edit `CLAUDE.md` in the same workspace.
- The Brain tab reads notes through the window only. The local web API does not serve
  note text.

## Upgrading from 0.8.x

On first start, the Brain takes a snapshot, then each old field becomes notes. Nothing
is deleted.

| Old field | New note(s) |
|---|---|
| Lessons about the user | central, one unpinned note per lesson, tag `lesson-user` (orchestrator-only) |
| Dev / business lessons | central, one unpinned note per lesson, tag `lesson-dev` / `lesson-business` (shared) |
| Project lessons | workspace, one unpinned note per lesson, tag `lesson-project` |
| Project brief | workspace, "Project brief" (fact) |
| Project rules | workspace, "Project rules" (rule) |
| Tuning notes | workspace, "Tuning notes" (how-to) |

Notes are now the source of truth: prompts, the Brief tab, the save tools and the API
all read and write notes. The old fields stay in the app's state as a copy, so
**downgrading is safe**: the older version still has its fields. A saved secret found
in an old field is written redacted in the note and you get a heads-up. Converted
lessons that contain a hard-rule word get a one-time pin card (see Tidy).

## Open in Obsidian

The Brain tab has an "Open in Obsidian" button (on the list and on each note). It opens
the folder as a vault with an `obsidian://` link, only when you click. The button is always shown; if Obsidian isn't installed,
the click gives an error and nothing opens. Edits you make there are picked up by the app on its next read.
