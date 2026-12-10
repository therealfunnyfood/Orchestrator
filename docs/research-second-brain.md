# Research: a "second brain" for Orchestrator (per workspace + central)

Research only, 2026-12-09. No code changed. Sources are at the end. Most of them are practitioner blogs, so treat them as a sign of the trend, not as proof.

## TL;DR

- The trend is real, and it has settled on **plain markdown folders**: an index file that loads first, one file per topic, `[[wikilinks]]` and YAML frontmatter, and Obsidian as the human viewer. Examples are Karpathy's "LLM Wiki", Basic Memory, Claude Code's own auto memory and the Obsidian + Claude Code guides.
- Vector or graph memory (mem0, Zep/Graphiti, Letta) is aimed at hosted chat products with millions of facts. It is overkill here and would add a runtime, a database and cost.
- The failure everyone reports is **rot**: stale facts, duplicates and hallucinated links. What works is a small always-loaded core, a larger archive read on demand, and a regular "lint/tidy" pass that the user approves.
- Orchestrator already does the core half (brief, rules, tuning and lessons, injected every turn), but it is squeezed into fixed character caps of 3000 to 5000, so every new rule forces lossy trimming (task-12). The vault is the archive half that is missing.
- **Recommendation:** a "Brain" folder per workspace plus one central Brain, in Obsidian-compatible markdown. Add five MCP tools (`brain_search`, `brain_read`, `brain_write`, `brain_link`, `brain_tidy`). Use keyword search (BM25 via SQLite FTS5) with no embeddings in v1. Only the index (titles + one-line hooks) is injected, with a hard budget. This also solves task-12.
- **Naming:** `src/vault.rs` already means the *secret* vault (`vault.json`, redaction). Call this feature "Brain" or "Notes" in code and UI, never "vault".
- **Size: medium.** 4 slices plus 1 optional (see the end of this doc).

## 1. Landscape

| Project / pattern | Storage | How agents read, write and search | How it stays tidy | Privacy | What people report |
|---|---|---|---|---|---|
| **Claude Code auto memory** (built in) | `~/.claude/projects/<proj>/memory/`: `MEMORY.md` index (one line per note, about 200 lines loaded) plus topic `.md` files with frontmatter | The index loads at session start; topic files are read on demand with Read/Grep; the agent writes files itself | The agent is told to update and delete wrong notes; no automatic pass | Local, per user | Cited as the model to copy (an index plus lazy topic files). Personal only, not shared. |
| **Karpathy "LLM Wiki"** (gist, Apr 2026) | 3 layers: raw sources → an LLM-maintained wiki of interlinked `.md` → a schema file (CLAUDE.md/AGENTS.md) | Ingest (summarise, update related pages, cross-link, flag contradictions), query, **lint** | Periodic "lint" health check by the LLM | Local files | Knowledge "compounds" instead of being re-retrieved each time. Many forks and plugins (nvk/llm-wiki, Karpathy-LLM-Wiki-Stack). |
| **Basic Memory** (basicmachines-co) | Markdown, one entity per file; facts as `- [category] text` observations; relations as wikilinks; SQLite index | MCP tools (write_note, read_note, search, build_context via `memory://` URLs); Obsidian opens the same folder | Search index re-syncs from files; edits go both ways with Obsidian | Local first; paid cloud sync is optional | The closest match to what we want. Python runtime (`uvx`). |
| **Obsidian + Claude Code setups** (many guides, the "brain" scaffold, claude-obsidian, obsidian-second-brain skill) | The vault is plain markdown, often PARA folders, with CLAUDE.md at the root | Claude Code's own file tools, sometimes an MCP server or the Obsidian CLI (one unverified claim of an official CLI since Feb 2026) | Skills for "weekly review", orphan and stale detection | Local | Easy to start. Long-term quality and token cost are rarely reported. |
| **Anthropic memory tool** (`memory_20250818`, API) | A client-side `/memories` directory; the developer implements view/create/str_replace/insert/delete/rename | Tool calls; pairs with context editing (Anthropic reports +39% on their eval) | Up to the model and app | The handler must block path traversal outside `/memories` | The file-based approach is endorsed by the model vendor. API only, not Claude Code. |
| **Obsidian Memory MCP** (fork of the reference MCP memory server) | One `.md` per entity with `[[links]]` instead of JSON | MCP knowledge-graph tools | None | Local | Shows that the reference graph memory maps cleanly onto markdown. |
| **qmd** (tobi/qmd) | Indexes any markdown folders | CLI + MCP `query`: BM25 + local vectors + LLM rerank, using local GGUF models | n/a (search only) | Fully local | A popular "search add-on" for LLM wikis. Needs Node and model downloads. |
| **mem0** | Vector store (+ optional graph), with facts extracted by an LLM | SDK/API, `add`/`search` | LLM merges and updates facts | Hosted or self-hosted | Disputed benchmark numbers. Facts are opaque and hard to hand-edit. |
| **Zep / Graphiti** | Temporal knowledge graph (Neo4j etc.) with validity windows | SDK, graph queries | Facts get end dates instead of being deleted | Graphiti is OSS; the hosted Zep core was reported closed in 2026 (single source) | Good for "what was true when". Heavy to run. |
| **Letta (MemGPT)** | Tiered: core memory blocks in the prompt + archival vector store | The agent edits its own memory blocks | Self-managed by the agent | Self-host or cloud | You have to adopt Letta as the agent runtime. Not an option for Claude Code threads. |
| **PARA / Zettelkasten for agents** | Folder conventions (Projects/Areas/Resources/Archive) or atomic linked notes | Conventions in the schema file | Decay rules, orphan and stale finding | n/a | "The method isn't the bottleneck; rot is". Warnings about hallucinated backlinks. |

**What works** (repeated across sources): editable plain text, an index-first design with lazy loading, keyword search first (BM25/FTS, then optional vectors as the store grows past roughly thousands of notes), one schema file telling the agent the conventions, and periodic lint with a human approving merges.

**What doesn't work:** dumping the whole store into context; auto-linking without evidence; memory nobody prunes ("AI on a rotting archive retrieves rot faster"); several agents writing the same file at once; opaque vector stores you can't fix by hand.

## 2. What Orchestrator has today

- **Notes in the store** (`src/store.rs` ~201-213 and ~422-428; written by `save_lessons` and `save_project_notes` in `src/mcp.rs` ~632-700, `App::save_lessons` at `src/app.rs:3254`):
  - user-wide `lessons` (5000), `dev_lessons` (4000), `business_lessons` (4000);
  - per workspace `brief` (5000), `rules` (5000), `tuning` (3000), project `lessons` (4000).
  - The limits are constants at `src/app.rs:6766-6774`. All of these are **injected on every orchestrator turn** (`src/app.rs` ~3030-3065). Rules go into every thread's instructions.
- **Squeeze:** saves over a limit are refused, and existing notes over a limit trigger a housekeeping prompt to "merge duplicates, tighten wording, drop only what's outdated" (`src/app.rs` ~3195-3205). That is lossy by design. task-12 notes that the same rule often sits in four lists (lessons, dev_lessons, project rules, project lessons). Each tool call replaces a whole list, so a partial edit means rewriting the full text.
- **Claude Code memory dir:** `claude_projects::memory_dir(ws)` = `<claude projects root>/<encoded ws>/memory` (`src/claude_projects.rs:456`). It is read during project import (`src/app.rs` ~4083). Claude Code itself loads it into every thread in that folder.
- **Task files:** `<ws>/.orchestrator/tasks/task-N.md` + `task-N/log.md`, plus `queue.md`, `log.md` and `cleanup-log.md`. This is already a markdown "working memory" for in-flight work; ICM evaluation (`docs/icm-evaluation.md`) confirmed it covers ICM's ideas.
- **Past sessions:** `list_past_sessions` / `read_past_session` / `past_user_messages` give raw history (Karpathy's "raw sources" layer).
- **Related open work:** task-12 (size squeeze: two-tier store, Tidy notes, lessons → checks, token budgets). This research is the design input for task-12's option 1 + 2.
- **Guests:** `src/share/scope.rs:23` exposes `save_lessons` to share guests. Any Brain write tool needs the same scoping decision.
- **Redaction:** `crate::vault::redact_clip` already strips secrets from text that reaches agents. Reuse it on Brain writes.

## 3. What fits Orchestrator

- **Fits:** markdown + frontmatter + wikilinks (Obsidian opens it as-is); an index-first design (same as Claude Code memory, which users already know); MCP tools, since the app already runs an MCP server for threads; a pure-Rust BM25 index (no new runtime); a lint/tidy pass with a diff the user approves (task-12 option 2).
- **Doesn't fit:** mem0/Zep/Letta (external services or runtimes, and opaque); depending on Basic Memory or qmd (Python/Node runtimes, which we'd ship or require). Borrow their *formats* and *ideas*, not their code.
- **Optional later:** embeddings through the existing local-AI path (`src/local_ai.rs`) as a re-ranker, only if keyword search measurably misses things. Off by default.

## 4. Recommended design sketch

### 4.1 Layout

```
<ORCH_HOME>/brain/                    central Brain (Command chat + every orchestrator can read)
  INDEX.md                            generated: one line per note: [[title]] — hook
  BRAIN.md                            schema: conventions for agents (like Karpathy's schema file)
  people/  preferences/  decisions/  how-to/  archive/
<workspace>/.orchestrator/brain/      per-workspace Brain (same structure)
  INDEX.md  BRAIN.md
  decisions/  how-to/  gotchas/  glossary/  archive/
```

- Workspace Brains live **in the workspace**, so they travel with the repo if the user chooses to commit them. Default: ignored via `.orchestrator/.gitignore` (question 2). The central one lives in the app's data dir, never in a repo.
- Each Brain is a valid Obsidian vault, and the app never needs `.obsidian/`. A "Open in Obsidian" button uses the `obsidian://open?path=` URI only when the user clicks it; the default is a read-only view in the app.
- Folders stay few and fixed (light PARA, with archive as a real folder). The `type` frontmatter is the real classifier, so wrong folders don't matter much.

### 4.2 Note format

```markdown
---
title: Release flow uses release.py
type: rule | decision | how-to | gotcha | fact | person | glossary
tags: [release]
created: 2026-12-09
updated: 2026-12-09
source: thread:<name> | user | import | tidy
confidence: stated | inferred
pinned: false          # true = part of the always-loaded core
expires:               # optional date; tidy flags it after this
supersedes: [[Old release flow]]
---
One-paragraph fact or rule. Links: [[Signing keys]] (only to notes that exist).
```

- `source` + `confidence` let tidy and the user tell "the user said it" apart from "an agent guessed it". Only `stated` notes may become `pinned` rules.
- No secrets ever: writes go through `redact_clip`, and refusals are reported.

### 4.3 Automatic vs. user writes

| Who | What | How |
|---|---|---|
| Orchestrator (automatic) | Decisions and user rules from chat, gotchas from thread reports, how-tos after a task closes | `brain_write`, prompted by a short line in its system prompt ("when the user states a lasting rule or a decision is made, write a note") |
| Threads | Gotchas and how-tos they discover (e.g. "test X needs flag Y") | `brain_write` limited to their own workspace Brain, `source: thread:<name>`, `confidence: inferred` |
| App (deterministic) | `INDEX.md` regenerated on every write; task close drops a stub decision note linking the task file | No LLM |
| User | Edits anything in Obsidian or the in-app view; pins and unpins; approves tidy diffs | The file watcher re-indexes |
| Command chat | Writes only to the central Brain; promotes a workspace note to central ("applies everywhere") | `brain_write scope=central` |

### 4.4 Agent tools (MCP, added to `src/mcp.rs`)

- `brain_search(query, scope=ws|central|both, limit=8)` → title, path, type, a snippet of about 200 chars, and score. BM25 over title, tags and body, with title and tag matches weighted up.
- `brain_read(path | title)` → the full note, capped at about 8k chars.
- `brain_write(title, body, type, tags, scope, pinned?, supersedes?)` → create or replace one note. It rejects links to missing notes, rejects paths outside the Brain (traversal guard, as the Anthropic memory tool docs warn), redacts secrets, and appends to `brain/log.md`.
- `brain_link(from, to)` (optional) → adds a wikilink only when both exist.
- `brain_tidy()` → produces a **proposal** (duplicates, contradictions, expired and stale notes, orphans, cross-scope duplicates such as the four-list case) as a diff the user approves in a Needs-you card. It never auto-applies.
- Existing `save_lessons` / `save_project_notes` stay. In slice 3 they become thin wrappers that write `pinned` notes, so old prompts keep working.

### 4.5 Getting relevant notes into threads without blowing context

1. **Always-loaded core** (replaces today's char caps with a **token budget per scope**, e.g. about 1.5k tokens each): the `pinned` notes, rendered as today's brief/rules/lessons. The budget is enforced and over-budget notes are flagged for tidy, never silently cut.
2. **Index slice:** the top of `INDEX.md` (pinned notes + the 30 most recently used titles with hooks, about 600 tokens). The agent sees *what exists* and fetches with `brain_read`.
3. **Spawn-time recall:** when the orchestrator spawns a thread, the app runs `brain_search` on the brief's text and appends the top 3-5 titles + snippets (about 800 tokens max) under "Possibly relevant notes". This is deterministic and needs no LLM.
4. Everything else is on demand through the tools. Nothing loads whole folders.

### 4.6 Search approach

- v1: a small pure-Rust BM25 inverted index rebuilt from files on start (fine to roughly 10k notes). SQLite is **not** in Cargo.lock today (checked 2026-12-10), so FTS5 would add `rusqlite` + bundled C. Avoid it unless the in-memory index proves slow. Files are the source of truth and the index is disposable.
- v2 (only if a miss log shows it's needed): optional local embeddings through the existing local-AI supervisor, used to re-rank the top 50 BM25 hits. Off by default, and never needs a network.

### 4.7 Tidy (anti-rot)

- Triggers: manual button, a weekly schedule (existing `src/schedule.rs`), or when the core goes over budget.
- Deterministic checks first: expired `expires`, `updated` older than N days and never read, orphans, broken links, near-duplicate titles (trigram similarity).
- Then one cheap-model pass for contradictions and merges, output as a diff. The user approves per item. Rejected merges are remembered, so they are not proposed again.
- Lessons → automated checks (task-12 option 3): tidy can tag `type: rule` notes that look enforceable ("never X in commits") as check candidates. It suggests only.

### 4.8 Privacy and open-source constraints

- Generic: paths derive from `ORCH_HOME` and the workspace folder, with no hard-coded user paths, names or machines. `BRAIN.md` templates are neutral.
- Local only: no network, no telemetry. The Brain is excluded from share-guest reads unless the host opts in per workspace (mirror `src/share/scope.rs`).
- Secrets: redact on write, and tidy re-scans. Workspace Brains are gitignored by default so personal notes don't land in public repos.
- Uninstall: `src/uninstall.rs` must list the central Brain as user data (keep by default).

## 5. Open questions for the user (with recommended answers)

1. **Name:** "Brain", "Notes" or "Memory"? **Recommend "Brain"**: it's distinct from the existing secret *vault* and from Claude Code's *memory*.
2. **Commit workspace Brains to git?** **Recommend no by default** (gitignored), with a per-workspace toggle for teams who want shared notes.
3. **Should threads write notes, or only the orchestrator?** **Recommend threads may write `inferred` notes to their own workspace Brain**; only the orchestrator and the user can pin or write to central.
4. **Tidy cadence:** **Recommend weekly plus when over budget**, always as an approve-the-diff card, never auto-applied.
5. **Migrate today's lessons/brief/rules into Brain notes?** **Recommend yes, in slice 3**: a one-time split into pinned notes, with the old tools kept as wrappers. This retires the char-cap squeeze (closes task-12).

## 6. Rough size

**Medium**: 4 slices plus 1 optional. Slices 1-2 can run in parallel; 3 depends on 1; 4 depends on 1 and 3.

1. **Store + format + index** (`src/brain.rs` new): read/write notes, frontmatter, traversal guard, redaction, `INDEX.md` generation, BM25/FTS index, file watcher. Unit and mutation tests for the path guard and redaction.
2. **In-app view**: read-only Brain browser per workspace and central, pin/unpin, "Open in Obsidian" on click.
3. **MCP tools + injection**: `brain_search/read/write`, token-budgeted core + index slice + spawn-time recall, `save_lessons`/`save_project_notes` as wrappers, one-time migration, share-guest scoping.
4. **Tidy**: deterministic checks + model diff + approval card + schedule hook.
5. *(optional)* Local-embedding re-rank behind a setting.

Slice 3 touches auth-adjacent scoping (share guests), so per the rules it gets the full plan + Opus review.

## Sources

- Claude Code memory docs: https://code.claude.com/docs/en/memory
- Anthropic memory tool: https://platform.claude.com/docs/en/agents-and-tools/tool-use/memory-tool ; context management: https://www.anthropic.com/news/context-management ; path-traversal note: https://levelup.gitconnected.com/claudes-memory-tool-files-not-a-bigger-context-window-bc3f079d2521
- Karpathy LLM Wiki: https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f ; coverage: https://venturebeat.com/data/karpathy-shares-llm-knowledge-base-architecture-that-bypasses-rag-with-an ; https://www.taskade.com/blog/llm-wiki-explained.md ; stack: https://github.com/ScrapingArt/Karpathy-LLM-Wiki-Stack
- Basic Memory: https://raw.githubusercontent.com/basicmachines-co/basic-memory/main/README.md ; https://www.mintlify.com/basicmachines-co/basic-memory/concepts/knowledge-graph ; Obsidian Memory MCP: https://github.com/YuNaga224/obsidian-memory-mcp
- qmd: https://github.com/tobi/qmd
- Obsidian + Claude Code: https://kennethreitz.org/essays/2026-03-06-obsidian_vaults_and_claude_code ; https://www.mindstudio.ai/blog/ai-second-brain-claude-code-obsidian-architecture ; https://dev.to/starmorph/obsidian-claude-code-the-complete-integration-guide-8c7 ; https://github.com/vinipx/brain ; https://raw.githubusercontent.com/eugeniughelbur/obsidian-second-brain/main/SKILL.md ; https://buttondown.com/dodatathings/archive/the-ai-second-brain-wave-what-claude-code/
- mem0 / Zep / Letta: https://dev.to/agdex_ai/letta-vs-zepgraphiti-vs-mem0-choosing-an-ai-agent-memory-architecture-155a ; https://www.digitalapplied.com/blog/open-source-agent-memory-mem0-letta-zep-compared ; https://atlan.com/know/zep-vs-mem0/ ; https://forum.letta.com/t/agent-memory-solutions-letta-vs-mem0-vs-zep-vs-cognee/85
- Files vs vectors: https://dev.to/naption/why-i-replaced-vector-databases-with-markdown-files-for-ai-agent-memory-4jkn ; https://dev.to/whoffagents/multi-agent-memory-without-a-vector-database-the-markdown-first-approach-2lo0 ; https://dev.to/imaginex/ai-agent-memory-management-when-markdown-files-are-all-you-need-5ekk
- Rot, tidy, PARA: https://notes.dsebastien.net/10+Meta/99+AI+Assistant/Wikis/PKM/AI+Wiki+-+PKM+-+Knowledge+Lifecycle ; https://dev.to/lihsuanlung/memory-curation-keeping-the-knowledge-base-honest-29fh ; https://www.jeffbullas.com/thread/can-an-ai-maintain-my-zettelkasten-backlinks-tags-and-notes/ ; https://pvliesdonk.github.io/markdown-vault-mcp/guides/para/ ; https://rjroy.github.io/ideas/guild-hall/research/agentic-ai-substance-vs-hype
