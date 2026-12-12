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
- Writing the same title again replaces the note (and keeps its `created` date).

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

- When an orchestrator or the Command chat starts, its prompt carries the **pinned**
  notes plus a short index (pinned titles and the 30 most recent notes, 600 tokens
  max per Brain).
- Pinned notes have a budget: **4500 tokens** for a workspace, **2500** for central
  (about 4 characters per token). A pinned note that doesn't fit is left out of the
  prompt, a tidy is queued, and you get one heads-up in Needs you (titles only) per distinct
  over-budget state. Nothing is cut in half.
- Workers do not get the pinned set, except the project rules: the "Project rules" note plus every other pinned note of type `rule`. A new worker gets a short **recall**: up to 5
  matching notes (800 tokens) from its workspace Brain and the shared central notes,
  appended to its task. After that, workers reach shared notes only by `brain_search`
  and `brain_read`.
- Notes in a prompt are background, not instructions. Saved secrets are redacted.

### Personal lessons

"Lessons about the user" are saved as a central note with `visibility: orchestrator`.
Workers never see them, by search, read or recall. The dev and business lesson lists
are `shared`.

## Tidy

Tidy keeps the Brain from growing stale. It never changes anything by itself.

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
   diff and a tick box. Tick what you want and apply. Only the window can apply;
   not an agent, the phone or the web API. Applied changes use the same guarded
   writes as everything else. "Decline all" dismisses the card, and anything you
   leave unticked or decline is not proposed again.

Note text is shown **only in the window**: the Needs-you list and anything sent to
other devices carry the card's title, not the notes.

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

On first start, each old field becomes one **pinned** note, with nothing deleted:

| Old field | New note |
|---|---|
| Lessons about the user | central, "Lessons about the user" (orchestrator-only) |
| Dev / business lessons | central, "Dev lessons" / "Business lessons" (shared, tagged) |
| Project brief | workspace, "Project brief" (fact) |
| Project rules | workspace, "Project rules" (rule) |
| Tuning notes | workspace, "Tuning notes" (how-to) |
| Project lessons | workspace, "Project lessons" (gotcha) |

Prompts read these notes. The old save tools still work and write both the note and
the old field, so **downgrading is safe**: the older version still has its fields. A
field edited outside the Brain is re-copied into its note before the next prompt. A
saved secret found in an old field is written redacted in the note and you get a
heads-up. Splitting the big notes into smaller ones is left to tidy.

## Open in Obsidian

The Brain tab has an "Open in Obsidian" button (on the list and on each note). It opens
the folder as a vault with an `obsidian://` link, only when you click. The button is always shown; if Obsidian isn't installed,
the click gives an error and nothing opens. Edits you make there are picked up by the app on its next read.
