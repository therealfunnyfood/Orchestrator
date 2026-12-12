//! Persistent state: threads, workspaces and orchestrator sessions (state.json).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Who caused a message, a turn or a thread (docs/plan-shared-workspaces-v2.md §2.5, I17).
/// Set by the app, never from what a request or an agent says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The user at the window (and every record from before provenance).
    #[default]
    Host,
    /// The user's own phone (its fingerprint).
    HostPhone(String),
    /// A shared workspace's guest (its member id).
    Guest(String),
    /// An agent session (`key`) during a turn, with that turn's causes: what it spawns and
    /// sends carries them on, transitively (I17).
    Agent { key: String, cause: Vec<Cause> },
    /// A schedule woke it.
    Schedule,
}

/// Why a turn ran, beyond its sender: a guest whose input it consumed, directly or through
/// other agents (I17). Revoke+stop, approval routing and usage counting read it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    Guest(String),
}

impl Origin {
    /// The causes this origin passes on to the turn that consumes it.
    pub fn causes(&self) -> Vec<Cause> {
        match self {
            Origin::Guest(m) => vec![Cause::Guest(m.clone())],
            Origin::Agent { cause, .. } => cause.clone(),
            Origin::Host | Origin::HostPhone(_) | Origin::Schedule => vec![],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadRow {
    pub name: String,
    pub session_id: Option<String>,
    pub cwd: String,
    pub workspace: String,
    pub backend: String,
    pub model: String,
    pub effort: String,
    pub status: String,
    pub last_prompt: String,
    pub last_result: String,
    pub turns: u32,
    pub cost_usd: f64,
    pub created_at: f64,
    /// Who created the thread, set by the app at creation (I17; revoke-and-stop reads it,
    /// never the first message). Rows from before provenance read as `Host`.
    pub created_by: Origin,
    pub updated_at: f64,
    /// Last transcript entry of the session (where the next turn starts from).
    pub last_uuid: Option<String>,
    /// The session came from Claude Code; fork it on the first turn so the original stays untouched.
    pub fork_pending: bool,
    /// Permission level override ("" = the project's level).
    pub permission: String,
    /// Tools the user chose "always allow" for in this thread.
    pub always_allow: Vec<String>,
    /// Done with (finished, or its work moved elsewhere): listed apart and left out of
    /// waits. Sending it new work reopens it.
    pub resolved: bool,
    pub resolved_at: f64,
    pub resolved_note: String,
    /// "paid-order" threads always run, whatever the budget or usage gates say.
    pub priority: String,
    /// Woken by a schedule (a standing thread): never auto-resolved.
    pub standing: bool,
    /// API-rate cost of this thread's turns that ran on the API.
    pub api_cost: f64,
    /// Week key of the last "checkpoint and stop" request (usage gate), so it's asked once.
    pub stop_asked: String,
    /// Business line this thread works for (a registered line id), if any.
    pub tag: String,
    /// How much of cost_usd has been written to the workspace ledger already.
    pub ledgered: f64,
    /// Task file id this thread executes (`.orchestrator/tasks/task-<id>.md`; 0 = none).
    /// A local thread gets L2+ only with one (docs/local-ai-design.md §5.1).
    pub task_file: u32,
    /// The thread's role (`roles::ROLES`; "" = none), fixed at spawn for its whole life.
    pub role: String,
    /// The subtask file it executes (`task-N-S`, `.orchestrator/tasks/task-N-S.md`; "" = none):
    /// its declared file set is checked for overlap with other builders at spawn.
    pub subtask: String,
    /// Backend the current session started on (plan, api or auto; "" = none yet). A resumed
    /// session keeps it whatever the plan/API mix says now (harness-audit H1).
    pub session_backend: String,
    /// The system prompt the current session started with ("" = none yet). A resumed session
    /// keeps it byte-identical; a rules change reaches it as a message (harness-audit H2).
    pub prompt_frozen: String,
    /// The project rules the current session was last given (in its prompt or a message).
    pub rules_seen: String,
    /// A model change waiting for the handoff it queued: the current session finishes on
    /// `model`, the next one starts on this (harness-audit H5).
    pub next_model: Option<String>,
    /// A Compress lessons run's thread (D18): it runs only as its run's one turn, with read-only
    /// tools and strict MCP, takes no messages and is never resumed (kept across a restart).
    pub compress: bool,
}

impl ThreadRow {
    /// Add a turn's cost to the thread's counters. A stopped turn counts too, with the
    /// results it had before the stop (its cost was really spent).
    pub fn count_turn(&mut self, r: &crate::runner::TurnResult) {
        self.turns += 1;
        self.cost_usd += r.cost_usd;
        if r.backend_used == "api" {
            self.api_cost += (r.cost_usd - r.plan_cost).max(0.0);
        }
    }
}

impl Default for ThreadRow {
    fn default() -> Self {
        ThreadRow {
            name: String::new(),
            session_id: None,
            cwd: String::new(),
            workspace: String::new(),
            backend: "plan".into(),
            model: String::new(),
            effort: String::new(),
            status: "idle".into(),
            last_prompt: String::new(),
            last_result: String::new(),
            turns: 0,
            cost_usd: 0.0,
            created_at: 0.0,
            created_by: Origin::Host,
            updated_at: 0.0,
            last_uuid: None,
            fork_pending: false,
            permission: String::new(),
            always_allow: vec![],
            resolved: false,
            resolved_at: 0.0,
            resolved_note: String::new(),
            priority: String::new(),
            standing: false,
            api_cost: 0.0,
            stop_asked: String::new(),
            tag: String::new(),
            ledgered: 0.0,
            task_file: 0,
            role: String::new(),
            subtask: String::new(),
            session_backend: String::new(),
            prompt_frozen: String::new(),
            rules_seen: String::new(),
            next_model: None,
            compress: false,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchRow {
    pub session_id: Option<String>,
    pub cost_usd: f64,
    pub turns: u32,
    pub last_uuid: Option<String>,
    /// The workspace folder this orchestrator works in.
    pub workspace: String,
    /// Backend the current session started on ("" = none yet); see `ThreadRow::session_backend`.
    pub session_backend: String,
    /// What the current session's system prompt holds (kept across a restart; None = not
    /// known), so a resumed session gets the same prompt (harness-audit H2).
    pub prompt: Option<SessionPrompt>,
}

/// The parts of an orchestrator session's system prompt that change: the saved notes and
/// the settings text, as fixed at the session's start (`*_frozen`) and as last told to it
/// (`*_seen`). Later changes reach the session once, as a block in a message.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionPrompt {
    pub notes_frozen: Vec<(String, String)>,
    pub notes_seen: Vec<(String, String)>,
    pub head_frozen: String,
    pub head_seen: String,
}

/// A standing rule: sessions in `from_ws` may message sessions in `to_ws` without asking.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct XwsRule {
    pub id: String,
    pub from_ws: String,
    pub to_ws: String,
    pub created_at: f64,
}

/// A setting change the user approved with a time limit: at `at` the old value comes back
/// (only if the setting still has the approved value). Kept across restarts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingRevert {
    pub id: String,
    pub workspace: String,
    pub setting: String,
    pub old: serde_json::Value,
    pub new: serde_json::Value,
    pub at: f64,
    /// The session that asked (it hears about the revert).
    pub source: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// The workspace shown in the window (its tab is selected).
    pub workspace: String,
    pub recent_workspaces: Vec<String>,
    /// Workspaces open as tabs; each one's orchestrator and threads run on their own.
    pub open_workspaces: Vec<String>,
    pub threads: Vec<ThreadRow>,
    /// Keyed by orchestrator key (one per workspace).
    pub orchestrators: BTreeMap<String, OrchRow>,
    /// Latest task list per conversation (thread name or orchestrator key).
    pub plans: BTreeMap<String, serde_json::Value>,
    /// Project brief and rules per workspace (written by the orchestrator).
    pub projects: BTreeMap<String, ProjectNotes>,
    /// Recent turns: (time, "plan" | "api", API-rate cost, workspace). Steers the plan/API mix.
    pub usage: Vec<(f64, String, f64, String)>,
    /// Plan/API mix per workspace (0 = all plan, 10 = all API).
    pub mixes: BTreeMap<String, u8>,
    /// Permission level per workspace.
    pub permissions: BTreeMap<String, String>,
    /// Latest plan usage limits reported by Claude Code (rate_limit_info), with when we saw it.
    pub plan_usage: Option<serde_json::Value>,
    /// One record per finished thread turn, for the orchestrator's self-tuning.
    pub efficiency: Vec<EffRecord>,
    /// Claude Code's running cost total per session id, as of its last turn.
    pub session_costs: BTreeMap<String, f64>,
    /// SW2 B1 (I16): the share epoch a session id was started in, for sessions started in a
    /// shared workspace. A shared turn resumes only a session of the current epoch.
    pub session_epochs: BTreeMap<String, u64>,
    /// Version of the cost accounting the saved numbers were counted with.
    pub cost_version: u32,
    /// Brain: 0 = notes not yet migrated from the old fields.
    pub brain_migrated: u32,
    /// Brain: last tidy time per scope key.
    pub brain_tidy_last: BTreeMap<String, f64>,
    /// Brain: sha256 of tidy proposals the user rejected.
    pub brain_tidy_rejected: Vec<String>,
    /// Brain: scope keys whose tidy is due.
    pub brain_tidy_due: std::collections::BTreeSet<String>,
    /// Brain: per scope key, the over-budget state (hash) already reported and shown to the user.
    pub brain_over_seen: BTreeMap<String, String>,
    /// Brain v2: old fields converted into notes (`brain_convert`), by `conv_key` → hash of the
    /// field text converted, or `blocked:<hash>` when a line looked like a secret. Also one-time
    /// flags of the conversion (`mirror-kept:<key>`). The fields stay as they were: they are the
    /// downgrade copy an older app reads.
    pub brain_converted: BTreeMap<String, String>,
    /// Brain v2 D18: gists the user approved on a Compress lessons card, by `gist_key` → note
    /// path → the gist and the hash of the note body it was approved for. Written only by the
    /// window's tidy apply (and cleared by its Undo); a `gist:` field in a note is never read.
    /// A gist shows only while the note's body still hashes to `body_hash`.
    pub approved_gists: BTreeMap<String, BTreeMap<String, ApprovedGist>>,
    /// 0.7.2b: the phone-decisions switch exists in every workspace kind. Set once the
    /// switch was cleared in every non-business workspace (a value left from when it was
    /// business must not turn on there by itself).
    pub phone_decide_all_kinds: bool,
    /// 0.7.3: "Allow settings changes from paired phones" and "Allow spending changes from
    /// paired phones" for the app-wide ops (`PUT /settings/{op}`). Off by default; turned
    /// on in the window only, off by the window or any client with stop on `"*"`.
    pub phone_settings_all: bool,
    pub phone_spend_all: bool,
    /// When the API's `needs_you` event began covering every entry of every workspace kind
    /// (set once, at the first start with it). Entries created before it are never
    /// announced, so an upgrade doesn't send every open entry at once.
    pub needs_ev_since: f64,
    /// `<workspace key>|<entry id>` of open or snoozed entries already announced by the
    /// API's `needs_you` event, so each goes out once. Closed entries drop out.
    pub needs_ev_sent: Vec<String>,
    /// Who turned the app-wide kill switch on last (`by` and `via`), for GET /kill-switch.
    pub outbound_paused_all_by: String,
    pub outbound_paused_all_via: String,
    /// The orchestrator's lessons about working with this user (all workspaces): mistakes
    /// it made and how the user talks. Written with save_lessons.
    pub lessons: String,
    pub lessons_updated_at: f64,
    /// Lessons used to be one shared list; set once an orchestrator has moved the
    /// project-specific ones into their projects.
    pub lessons_split: bool,
    /// Shared lessons about how the user likes development work done (development
    /// workspaces only).
    pub dev_lessons: String,
    /// Shared lessons about how the user likes business work done (business workspaces only).
    pub business_lessons: String,
    /// Set once the old shared lessons were sorted into lessons (about the user),
    /// dev_lessons and project lessons.
    pub lessons_scoped: bool,
    /// The shared lessons when the sort was asked for: each one must survive it.
    pub lesson_sort_before: Vec<String>,
    /// Approval queue items of business workspaces (all workspaces; see queue.rs).
    pub queue: Vec<crate::queue::QueueItem>,
    /// Kill switch for every business workspace at once (tray menu).
    pub outbound_paused_all: bool,
    /// Busy mode (the user is busy elsewhere): every notification but deadline risk is
    /// held until it ends. busy_until 0 = until turned off.
    pub busy_on: bool,
    pub busy_since: f64,
    pub busy_until: f64,
    /// App-side copy of the business audit logs: (time, workspace, line), newest last.
    pub audit: Vec<(f64, String, String)>,
    /// Plan usage readings over time (last 8 days), to learn burn rates.
    pub usage_samples: Vec<crate::capacity::Sample>,
    /// Capacity reserved for accepted paid orders (business workspaces).
    pub reservations: Vec<crate::capacity::Reservation>,
    /// Push hints already sent (keys), so each goes out once.
    pub push_sent: Vec<String>,
    /// Phones enrolled in the window to sign business decisions (all workspaces).
    pub phones: Vec<crate::phone::Phone>,
    /// A phone bundle the user pasted and hasn't confirmed yet (shown with its fingerprint).
    /// Never saved: a pairing must be started and confirmed in the same app session.
    #[serde(skip)]
    pub pending_phone: Option<crate::phone::Phone>,
    /// Nonces phones used: (device, nonce, time), kept a while to refuse replays.
    pub phone_nonces: Vec<(String, String, f64)>,
    /// This install's id for the v1 API (16 random bytes, Crockford), made once (§1.3).
    pub install_id: String,
    /// v1 API clients, paired in the window (public keys only; design §1.1).
    pub clients: Vec<crate::api::clients::Client>,
    /// User messages to the orchestrator since it last reviewed its lessons.
    pub since_lessons: u32,
    /// "Needs you" entries (questions, action steps, heads-ups), all workspaces. Decisions
    /// and manual tasks aren't stored: they're read from the queue (see needs.rs).
    pub needs: Vec<crate::needs::Need>,
    pub need_seq: u64,
    /// Per-entry marks (snooze, Today pin, step progress), by entry id; queue entries too.
    pub need_marks: BTreeMap<String, crate::needs::Mark>,
    /// Content pipelines: the user's approve / redo decisions, by workspace|pipeline|item|stage
    /// (app-owned, never read from a manifest; see pipeline_decide.rs).
    pub pipeline_decisions: BTreeMap<String, crate::pipeline_decide::Decision>,
    /// Content pipelines: the gate floor per workspace|pipeline, by stage id.
    pub pipeline_floors: BTreeMap<String, crate::pipeline_decide::Floors>,
    /// Content pipelines: how long each stage's agent work took, as the app saw it (seconds,
    /// newest last, capped), per workspace|pipeline, by stage id. See pipeline_eta.rs.
    pub pipeline_timing: BTreeMap<String, BTreeMap<String, Vec<f32>>>,
    /// Per workspace|pipeline: when the app last scanned it, and by item|stage the last status
    /// it saw and when it first saw it working (None: already working at its first look).
    /// Not saved; pruned on each scan (pipeline_eta.rs).
    #[serde(skip)]
    pub pipeline_seen: std::collections::HashMap<String, (f64, std::collections::HashMap<String, (String, Option<f64>)>)>,
    /// Per workspace|pipeline, by item|stage: when the app first saw a cell that was already
    /// working at its first look (`pipeline_seen` has no start for it). The stall heads-up
    /// counts from there. Not saved; pruned on each scan (pipeline_status.rs).
    #[serde(skip)]
    pub pipeline_first_look: std::collections::HashMap<String, std::collections::HashMap<String, f64>>,
    /// Per workspace|pipeline, by item|stage: the status the handoff trail saw at its last
    /// scan (a change since then is a trail event). Not saved, so the first look after a
    /// restart records nothing; pruned on each scan (pipeline_trail.rs).
    #[serde(skip)]
    pub pipeline_trail_seen: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    /// The floor keys whose trail file the prune already removed (or found absent): not
    /// tried again until the trail is written again. At most one per floor key; not saved.
    #[serde(skip)]
    pub pipeline_trail_pruned: std::collections::HashSet<String>,
    /// Content pipelines: the items the user archived (P30), per workspace|pipeline
    /// (`floor_key`), at most `MAX_FLOOR_PIPELINES` pipelines of `MAX_ITEMS` items each.
    /// Shown as archived only while still finished (pipeline_status.rs).
    pub pipeline_archived: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// Standing rules for cross-workspace messages (one direction each). Only the user adds
    /// or revokes them, in the window.
    pub xws_rules: Vec<XwsRule>,
    pub xws_seq: u64,
    /// The user's Settings switch: any session may message any session in another open
    /// workspace without asking. Set only from the window (IPC op "xws"); off by default.
    #[serde(default)]
    pub xws_allow_all: bool,
    /// Review packets by id (`rv-<n>`; reviews.rs). The only authority for a packet's binding,
    /// state and verdict: no file in a packet folder is ever read back.
    pub reviews: BTreeMap<String, crate::reviews::Packet>,
    pub review_seq: u64,
    /// Approved temporary setting changes waiting to be undone (request_setting_change).
    pub setting_reverts: Vec<SettingRevert>,
    /// Local AI files the app downloaded and hash-checked itself: path → SHA-256
    /// (local_setup::verified_hash). App state, not a file under local-ai/ a thread could edit.
    pub local_verified: std::collections::BTreeMap<String, String>,
    /// SHA-256 of the server.toml the user approved (local_setup::check_before_launch).
    pub local_server_toml_sha: String,
    /// The thread "Set up for me" started: its created_at bits (0 = none).
    pub local_setup_thread: u64,
    /// Chain tip of the app-wide setting audit log (data folder).
    #[serde(default)]
    pub app_audit_tip: String,
    /// Set when state.json was unreadable at load (a crash mid-write): what was restored
    /// and where the damaged file was kept. App::new shows it on Needs you.
    #[serde(skip)]
    pub recovered_from: Option<String>,
    /// No state.json, no backup and no damaged copy were found at load.
    #[serde(skip)]
    pub first_run: bool,
    /// What a save may do with the file on disk (durable.rs).
    #[serde(skip)]
    saver: std::cell::Cell<crate::durable::Saver>,
    #[serde(skip)]
    path: PathBuf,
    /// The event-scope index the Hub stamps events with, rebuilt on every save (A4).
    #[cfg(test)] // V2 removes this cfg(test)
    #[serde(skip)]
    pub scopes: std::sync::Arc<crate::workspaces::Scopes>,
}

impl Store {
    pub fn load(path: PathBuf) -> Store {
        let loaded = crate::durable::load_or_recover::<Store>(&path);
        let mut store = loaded.value.unwrap_or_default();
        store.recovered_from = loaded.warning;
        store.first_run = loaded.fresh;
        store.saver.set(loaded.saver);
        store.path = path;
        if store.install_id.is_empty() {
            store.install_id = crate::api::clients::new_install_id();
        }
        if store.cost_version < 1 {
            // Before 0.4.4 every resumed turn counted the session's whole running total
            // again, so saved costs were far too high. Start them over.
            store.usage.clear();
            store.efficiency.clear();
            for t in &mut store.threads {
                t.cost_usd = 0.0;
            }
            for o in store.orchestrators.values_mut() {
                o.cost_usd = 0.0;
            }
            store.cost_version = 1;
            store.save();
        }
        if !store.phone_decide_all_kinds {
            store.phone_decide_all_kinds = true;
            for n in store.projects.values_mut() {
                if n.kind != "business" {
                    n.phone_decide = false;
                }
            }
            store.save();
        }
        if store.needs_ev_since <= 0.0 {
            store.needs_ev_since = now();
            store.save();
        }
        // Anything mid-turn when the app last closed was cut off.
        for t in &mut store.threads {
            if t.status == "running" || t.status == "queued" {
                t.status = "interrupted".into();
            }
        }
        store
    }

    pub fn save(&self) {
        #[cfg(test)] // V2 removes this cfg(test)
        self.refresh_scopes();
        let Ok(text) = serde_json::to_string_pretty(self) else { return };
        let mut s = self.saver.get();
        match crate::durable::save(&self.path, text.as_bytes(), &mut s) {
            Ok(()) => s.logged = false,
            Err(e) if !s.logged => {
                s.logged = true;
                if let Some(dir) = self.path.parent() {
                    crate::config::log_line(dir, &format!("can't save {}: {e} (logged once until a save works)", self.path.display()));
                }
            }
            Err(_) => {}
        }
        self.saver.set(s);
    }

    /// Rebuild the event-scope index from the state as it is (every save does).
    #[cfg(test)] // V2 removes this cfg(test)
    pub fn refresh_scopes(&self) {
        let projects = self.projects.iter().map(|(p, n)| (p.as_str(), n.id.as_ref()));
        let convs = self.orchestrators.iter().map(|(k, o)| (k.as_str(), o.workspace.as_str())).chain(self.threads.iter().map(|t| (t.name.as_str(), t.workspace.as_str())));
        self.scopes.rebuild(projects, convs);
    }

    pub fn get(&self, name: &str) -> Option<&ThreadRow> {
        self.threads.iter().find(|t| t.name == name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut ThreadRow> {
        self.threads.iter_mut().find(|t| t.name == name)
    }

    pub fn in_workspace(&self, ws: &str) -> Vec<ThreadRow> {
        self.threads.iter().filter(|t| same_path(&t.workspace, ws)).cloned().collect()
    }

    pub fn open_workspace(&mut self, ws: &str) {
        if !self.open_workspaces.iter().any(|p| same_path(p, ws)) {
            self.open_workspaces.push(ws.to_string());
        }
    }

    pub fn remember_workspace(&mut self, ws: &str) {
        self.recent_workspaces.retain(|p| !same_path(p, ws) && Path::new(p).is_dir());
        self.recent_workspaces.insert(0, ws.to_string());
        self.recent_workspaces.truncate(12);
    }
}

/// Do `a` and `b` name the same workspace folder? The canonical compare (workspaces::same).
pub fn same_path(a: &str, b: &str) -> bool {
    crate::workspaces::same(a, b)
}

/// The key a workspace has in `brain_converted` and the Brain's per-workspace state: today its
/// path as `same_path` compares it (trailing separators dropped, ASCII lowercase). Shared
/// workspaces v2 swaps this for a stable id with a one-time key rename; nothing else builds
/// these keys.
pub fn ws_key(ws: &str) -> String {
    ws.trim_end_matches(['\\', '/']).to_ascii_lowercase()
}

/// One approved gist (D18): the one-line text the prompt shows instead of the lesson's body.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApprovedGist {
    pub gist: String,
    pub body_hash: String,
}

/// The `approved_gists` key of a Brain: `central`, or `ws:<ws_key>`.
pub fn gist_key(central: bool, ws: &str) -> String {
    if central { "central".to_string() } else { format!("ws:{}", ws_key(ws)) }
}

/// The `brain_converted` key of a converted field: `<field>` for a central one,
/// `<field>:<ws_key>` for a workspace's.
pub fn conv_key(field: &str, central: bool, ws: &str) -> String {
    if central { field.to_string() } else { format!("{field}:{}", ws_key(ws)) }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectNotes {
    /// The workspace's stable id (workspaces.rs): made on the first write of these notes,
    /// never derived from the path. Absent in older files; older builds ignore it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<crate::workspaces::WorkspaceId>,
    pub brief: String,
    pub rules: String,
    /// The orchestrator's own lessons about which model/effort fits which work.
    pub tuning: String,
    /// The orchestrator's lessons that only apply to this project (save_lessons
    /// project_lessons); lessons about the user in general are in Store::lessons.
    pub lessons: String,
    /// Which shared lessons reach this workspace: "" (by workspace type), "about_me" (only
    /// lessons about the user) or "none". Project lessons always do.
    pub lesson_scope: String,
    /// Brain: commit this workspace's Brain notes to git (off by default).
    pub brain_commit: bool,
    /// "business" turns on the business features (approval queue, ...); anything else
    /// (the default) is a development workspace and behaves as before.
    pub kind: String,
    /// Business kill switch: approved items aren't handed out while this is on.
    pub outbound_paused: bool,
    /// Business: the workspace is paused (no agent-started turns, schedules or threads).
    pub paused: bool,
    /// Hash at the end of the last line the app wrote to queue/audit.log.
    pub audit_tip: String,
    /// Business budget caps in dollars of API-rate cost (0 = none).
    pub budget_day: f64,
    pub budget_week: f64,
    /// Budget alerts already sent (period:threshold keys), so each goes out once.
    pub budget_alerts: Vec<String>,
    /// Scheduled routines (business workspaces).
    pub schedules: Vec<crate::schedule::Schedule>,
    /// Usage gates for admission control (business workspaces on the plan).
    pub gates: crate::capacity::Gates,
    /// Paid-order threads may finish on the API when the plan runs out (with an API key).
    pub paid_api_fallback: bool,
    /// Dollar cap of API use per paid order (0 = none).
    pub paid_api_cap_usd: f64,
    /// Notifications: set once the user has chosen (until then every event toasts).
    pub notify_set: bool,
    pub notify_events: Vec<String>,
    /// Phone push channel: "" (none), "ntfy" or "telegram" (secrets in the vault).
    pub notify_phone: String,
    /// The phone feed (the companion app Business tab): off unless the user turns it on.
    pub phone_feed: bool,
    /// Signed approve/reject from enrolled phones (needs phone_feed too). Off by default.
    pub phone_decide: bool,
    /// The `PHONE_DECIDE_V` the window turned `phone_decide` on under (0: off, or on from
    /// before 0.8.0, or absent from an older file). Pipeline stage intents need 2 or more.
    pub phone_decide_v: u32,
    /// 0.7.3: this workspace's settings and spending changes from paired phones (signed
    /// `setting` / `spend` / `setreq` intents). Off by default; on in the window only. The
    /// decisions switch doesn't gate them.
    pub phone_settings: bool,
    pub phone_spend: bool,
    /// Business lines (lines.rs).
    pub lines: Vec<crate::lines::Line>,
    /// Day (YYYY-MM-DD) the daily "Needs you" summary last went out.
    pub needs_summary_day: String,
    /// Digests: set once the user chose times (until then 09:00, 13:00, 19:00). Empty
    /// times with digest_set = digests off (everything is sent right away).
    pub digest_set: bool,
    pub digest_times: Vec<String>,
    /// When the last digest went out.
    pub digest_last: f64,
    /// The pipelines' digest line counts from here (P26): when a digest last really went out
    /// (a failed send or an empty slot doesn't move it). 0: not set yet, use `digest_last`.
    #[serde(default)]
    pub digest_line_since: f64,
    /// Notifications waiting for the next digest (never dropped).
    pub held: Vec<crate::digest::Held>,
    /// report_payment: when pushed reports went out (last day), the kind:ref keys already
    /// reported (bounded, apart from push_sent), and reports held back by the rate limit.
    pub payment_ts: Vec<f64>,
    pub payment_keys: Vec<String>,
    pub payment_held: u32,
    pub payment_held_since: f64,
    /// When an unsigned (token-only) pause last sent a push.
    pub unsigned_pause_push_at: f64,
    /// Device preview panel state (preview/mod.rs); older files load it empty.
    pub preview: crate::preview::PreviewState,
    pub imported_at: Option<f64>,
    pub updated_at: f64,
}

impl Store {
    pub fn notes(&self, ws: &str) -> Option<&ProjectNotes> {
        self.projects.iter().find(|(k, _)| same_path(k, ws)).map(|(_, v)| v)
    }

    pub fn notes_mut(&mut self, ws: &str) -> &mut ProjectNotes {
        let key = self.projects.keys().find(|k| same_path(k, ws)).cloned().unwrap_or_else(|| ws.to_string());
        let n = self.projects.entry(key).or_default();
        n.id.get_or_insert_with(crate::workspaces::WorkspaceId::new);
        n
    }
}

pub const MIX_WINDOW_SECS: f64 = 24.0 * 3600.0;

impl Store {
    /// Remember a session's running total for its next turn (and forks of it).
    pub fn note_session_cost(&mut self, session: Option<&str>, total: f64) {
        if let Some(s) = session {
            self.session_costs.insert(s.to_string(), total);
        }
    }

    /// SW2 B1 (I16): note that session `sid` started in share epoch `epoch`, and drop the
    /// entries of sessions no thread or orchestrator holds any more.
    pub fn note_session_epoch(&mut self, sid: &str, epoch: u64) {
        let live: std::collections::BTreeSet<&str> =
            self.threads.iter().filter_map(|t| t.session_id.as_deref()).chain(self.orchestrators.values().filter_map(|o| o.session_id.as_deref())).collect();
        self.session_epochs.retain(|s, _| live.contains(s.as_str()));
        self.session_epochs.insert(sid.to_string(), epoch);
    }

    pub fn session_cost(&self, session: Option<&str>) -> Option<f64> {
        session.and_then(|s| self.session_costs.get(s).copied())
    }

    /// Record a finished turn's cost; the part that ran on the plan before an auto
    /// fallback counts as plan.
    pub fn record_turn_usage(&mut self, ws: &str, r: &crate::runner::TurnResult) {
        if r.plan_cost > 0.0 {
            self.record_usage(ws, "plan", r.plan_cost);
        }
        self.record_usage(ws, &r.backend_used, r.cost_usd - r.plan_cost);
        self.note_session_cost(r.session_id.as_deref(), r.session_total);
    }

    pub fn record_usage(&mut self, ws: &str, backend: &str, cost: f64) {
        let t = now();
        self.usage.retain(|(ts, ..)| t - ts < 7.0 * 86400.0);
        self.usage.push((t, backend.to_string(), cost.max(0.0), ws.to_string()));
    }

    /// (plan cost, api cost) for workspace `w` over the mix window.
    pub fn usage_split(&self, w: &str) -> (f64, f64) {
        let t = now();
        self.usage
            .iter()
            .filter(|(ts, _, _, ws)| t - ts < MIX_WINDOW_SECS && same_path(ws, w))
            .fold((0.0, 0.0), |(p, a), (_, b, c, _)| match b.as_str() {
                "api" => (p, a + c),
                "plan" | "auto" => (p + c, a),
                _ => (p, a), // "local" and anything unknown: neither plan nor API
            })
    }

    /// Local turns for workspace `w` over the mix window (their cost is always 0).
    pub fn local_turns(&self, w: &str) -> usize {
        let t = now();
        self.usage.iter().filter(|(ts, b, _, ws)| t - ts < MIX_WINDOW_SECS && b == "local" && same_path(ws, w)).count()
    }

    /// `local_turns` over every workspace.
    pub fn local_turns_all(&self) -> usize {
        let t = now();
        self.usage.iter().filter(|(ts, b, ..)| t - ts < MIX_WINDOW_SECS && b == "local").count()
    }

    /// `usage_split` over every workspace.
    pub fn usage_split_all(&self) -> (f64, f64) {
        let t = now();
        self.usage
            .iter()
            .filter(|(ts, _, _, _)| t - ts < MIX_WINDOW_SECS)
            .fold((0.0, 0.0), |(p, a), (_, b, c, _)| match b.as_str() {
                "api" => (p, a + c),
                "plan" | "auto" => (p + c, a),
                _ => (p, a), // "local" and anything unknown: neither plan nor API
            })
    }

    /// This project's plan/API mix, or `default` if it hasn't been set.
    pub fn mix(&self, ws: &str, default: u8) -> u8 {
        self.mixes.iter().find(|(k, _)| same_path(k, ws)).map(|(_, v)| *v).unwrap_or(default)
    }

    pub fn permission(&self, ws: &str, default: &str) -> String {
        self.permissions.iter().find(|(k, _)| same_path(k, ws)).map(|(_, v)| v.clone()).unwrap_or_else(|| default.to_string())
    }

    pub fn set_permission(&mut self, ws: &str, value: &str) {
        self.permissions.retain(|k, _| !same_path(k, ws));
        self.permissions.insert(ws.to_string(), value.to_string());
    }

    pub fn set_mix(&mut self, ws: &str, value: u8) {
        self.mixes.retain(|k, _| !same_path(k, ws));
        self.mixes.insert(ws.to_string(), value.min(10));
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EffRecord {
    pub ts: f64,
    pub workspace: String,
    pub thread: String,
    pub task: String,
    pub model: String,
    pub effort: String,
    pub steps: u64,
    pub duration_ms: u64,
    pub cost: f64,
    pub ok: bool,
    /// The orchestrator's verdict: right | too_weak | too_strong.
    pub verdict: String,
    pub note: String,
    /// Wall-clock seconds the turn (or, for a job, the whole request) took.
    pub wall_s: f64,
    /// The orchestrator's estimate, in seconds (0 = none given).
    pub est_low_s: f64,
    pub est_high_s: f64,
    /// Kind of work, e.g. bugfix, feature, tests (set with the estimate).
    pub kind: String,
    /// A whole request the orchestrator estimated (all its threads), not one thread turn.
    pub job: bool,
    /// Backend the turn ran on (plan | api | auto | local); empty for old records and jobs.
    pub backend: String,
    /// Ms from the CLI's spawn to its `system/init` and to its first `stream_event`; `None`
    /// when not seen (and for old records and jobs).
    pub init_ms: Option<u64>,
    pub first_event_ms: Option<u64>,
}

impl Store {
    pub fn record_efficiency(&mut self, ws: &str, mut r: EffRecord) {
        r.ts = now();
        r.workspace = ws.to_string();
        self.efficiency.push(r);
        let len = self.efficiency.len();
        if len > 3000 {
            self.efficiency.drain(..len - 3000);
        }
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    fn turn(backend: &str, cost: f64) -> crate::runner::TurnResult {
        crate::runner::TurnResult { backend_used: backend.into(), cost_usd: cost, ..Default::default() }
    }

    #[test]
    fn local_turns_form_their_own_bucket_and_leave_plan_api_alone() {
        let mut st = Store::default();
        st.record_turn_usage("w", &turn("plan", 3.0));
        st.record_turn_usage("w", &turn("api", 1.0));
        let before = st.usage_split("w");
        for _ in 0..5 {
            st.record_turn_usage("w", &turn("local", 0.0));
        }
        assert_eq!(st.usage_split("w"), before, "local turns don't change plan/API");
        assert_eq!(st.usage_split_all(), before);
        assert_eq!(before, (3.0, 1.0));
        assert_eq!(st.local_turns("w"), 5);
        assert_eq!(st.local_turns_all(), 5);
        // The API share (what mix routing compares to its target) is unchanged: 25%.
        let (p, a) = st.usage_split("w");
        assert_eq!(a / (p + a), 0.25);
    }

    /// cloud -> local -> cloud on one session: only the new cloud turn is charged.
    #[test]
    fn a_local_turn_mid_session_does_not_recharge_the_session() {
        let mut st = Store::default();
        let mut cloud = turn("plan", 5.0);
        cloud.session_id = Some("s".into());
        cloud.session_total = 5.0;
        st.record_turn_usage("w", &cloud);
        // The CLI priced the local turn too (total 5.3); the app zeroes the turn's cost only.
        let mut local = turn("local", 0.3);
        local.session_id = Some("s".into());
        local.session_total = 5.3;
        crate::runner::zero_local_cost(&mut local, "http://127.0.0.1:8080");
        st.record_turn_usage("w", &local);
        // Next cloud turn: the CLI reports total 5.8; the runner charges total - prior.
        let prior = st.session_cost(Some("s")).unwrap();
        assert!((5.8 - prior - 0.5).abs() < 1e-9, "only the new turn is charged, prior = {prior}");
    }

    #[test]
    fn a_local_only_workspace_has_no_plan_or_api_share() {
        let mut st = Store::default();
        st.record_turn_usage("w", &turn("local", 0.0));
        assert_eq!(st.usage_split("w"), (0.0, 0.0));
    }

    /// Even if a local record ever carried a cost, it must not leak into plan or API.
    #[test]
    fn a_costed_local_record_still_stays_out_of_plan_and_api() {
        let mut st = Store::default();
        st.record_usage("w", "plan", 3.0);
        st.record_usage("w", "local", 9.0);
        assert_eq!(st.usage_split("w"), (3.0, 0.0));
        assert_eq!(st.usage_split_all(), (3.0, 0.0));
    }
}

#[cfg(test)]
mod durable_tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-store-durable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A saved state that's recognisable after loading (need_seq = `seq`).
    fn good(seq: u64) -> String {
        let st = Store { need_seq: seq, ..Default::default() };
        serde_json::to_string_pretty(&st).unwrap()
    }

    fn corrupt_copies(d: &Path) -> Vec<Vec<u8>> {
        std::fs::read_dir(d).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("state.corrupt-"))
            .map(|e| std::fs::read(e.path()).unwrap()).collect()
    }

    /// The damaged state.json is kept, the .bak loaded, and the user told.
    fn recovers_from_bak(name: &str, damaged: &[u8]) {
        let d = dir(name);
        std::fs::write(d.join("state.json"), damaged).unwrap();
        std::fs::write(d.join("state.json.bak"), good(7)).unwrap();
        let st = Store::load(d.join("state.json"));
        assert_eq!(st.need_seq, 7, "{name}: the .bak was loaded");
        assert!(st.recovered_from.as_deref().is_some_and(|w| w.contains("state.json.bak")), "{name}: warning {:?}", st.recovered_from);
        assert_eq!(corrupt_copies(&d), vec![damaged.to_vec()], "{name}: the damaged file is kept as it was");
        // Load's own migration saves rotate the restored state into the backups: each one
        // is still the good data, never the damaged bytes.
        for b in ["state.json.bak", "state.json.bak2"] {
            let t = std::fs::read_to_string(d.join(b)).unwrap();
            assert_eq!(serde_json::from_str::<Store>(&t).unwrap().need_seq, 7, "{name}: {b} is good");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_zero_length_state_loads_the_backup() {
        recovers_from_bak("zero", b"");
    }

    #[test]
    fn a_truncated_state_loads_the_backup() {
        let g = good(3);
        recovers_from_bak("trunc", &g.as_bytes()[..g.len() / 2]);
    }

    #[test]
    fn a_nul_filled_state_loads_the_backup() {
        recovers_from_bak("nul", &[0u8; 4096]);
    }

    #[test]
    fn a_missing_state_with_a_good_backup_loads_it_and_warns() {
        let d = dir("missing");
        std::fs::write(d.join("state.json.bak"), good(9)).unwrap();
        let st = Store::load(d.join("state.json"));
        assert_eq!(st.need_seq, 9);
        assert!(st.recovered_from.is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// rereview-durable LOW: a .bak deleted while the app runs doesn't stop rotation.
    #[test]
    fn a_backup_deleted_mid_run_is_made_again() {
        let d = dir("bakgone");
        let mut st = Store::load(d.join("state.json"));
        for seq in 1..=3 {
            st.need_seq = seq;
            let mut s = st.saver.get();
            s.rotate_now();
            st.saver.set(s);
            st.save();
            if seq == 2 {
                std::fs::remove_file(d.join("state.json.bak")).unwrap();
            }
        }
        let t = std::fs::read_to_string(d.join("state.json.bak")).expect("the .bak is made again");
        assert_eq!(serde_json::from_str::<Store>(&t).unwrap().need_seq, 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_first_backup_falls_back_to_the_second() {
        let d = dir("bak2");
        std::fs::write(d.join("state.json"), b"").unwrap();
        std::fs::write(d.join("state.json.bak"), [0u8; 64]).unwrap();
        std::fs::write(d.join("state.json.bak2"), good(5)).unwrap();
        let st = Store::load(d.join("state.json"));
        assert_eq!(st.need_seq, 5);
        assert!(st.recovered_from.as_deref().is_some_and(|w| w.contains("state.json.bak2")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn first_run_starts_empty_without_a_warning() {
        let d = dir("first");
        let st = Store::load(d.join("state.json"));
        assert_eq!(st.need_seq, 0);
        assert_eq!(st.recovered_from, None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// No backup at all: it starts empty, but says so and keeps the damaged file.
    #[test]
    fn a_damaged_state_without_backups_is_kept_and_reported() {
        let d = dir("nobak");
        std::fs::write(d.join("state.json"), [0u8; 128]).unwrap();
        let st = Store::load(d.join("state.json"));
        assert_eq!(st.need_seq, 0);
        assert!(st.recovered_from.is_some(), "the user is told");
        assert_eq!(corrupt_copies(&d), vec![vec![0u8; 128]]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A damaged state.json that could only be copied aside (the rename failed) stays on
    /// disk: a save never rotates it into a backup, and the good .bak stays.
    #[test]
    fn save_never_rotates_a_damaged_file() {
        let d = dir("rot-bad");
        std::fs::write(d.join("state.json.bak"), good(42)).unwrap();
        std::fs::write(d.join("state.json"), [0u8; 32]).unwrap();
        crate::durable::FAIL_QUARANTINE.with(|f| f.set(1));
        let mut st = Store::load(d.join("state.json"));
        crate::durable::FAIL_QUARANTINE.with(|f| f.set(0));
        assert_eq!(st.need_seq, 42);
        for seq in [43, 44] {
            st.need_seq = seq;
            let mut s = st.saver.get();
            s.rotate_now();
            st.saver.set(s);
            st.save();
        }
        for b in ["state.json.bak", "state.json.bak2"] {
            let t = std::fs::read_to_string(d.join(b)).unwrap();
            assert!(serde_json::from_str::<Store>(&t).is_ok_and(|s| s.need_seq >= 42), "{b} is good");
        }
        assert_eq!(corrupt_copies(&d), vec![vec![0u8; 32]], "the damaged file is kept");
        assert_eq!(Store::load(d.join("state.json")).need_seq, 44);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// review-durable MED: state.json is MBs and saved under the store lock on every rate
    /// limit event. In steady state a save is one synced write: no re-read of the file, and
    /// backups aren't rewritten on every save.
    #[test]
    fn a_steady_state_save_is_one_synced_write() {
        let d = dir("steady");
        let mut st = Store::load(d.join("state.json"));
        st.save();
        st.save();
        let bak = std::fs::read(d.join("state.json.bak")).ok();
        crate::durable::SYNCS.with(|n| n.set(0));
        for seq in 1..=3 {
            st.need_seq = seq;
            st.save();
        }
        assert_eq!(crate::durable::SYNCS.with(|n| n.get()), 3, "one synced write per save");
        assert_eq!(std::fs::read(d.join("state.json.bak")).ok(), bak, "no rotation within the interval");
        assert_eq!(Store::load(d.join("state.json")).need_seq, 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// review-durable LOW: a crash moved the only state.json aside (a corrupt copy is there)
    /// and there's no backup: that's not a first run, so the user is told.
    #[test]
    fn a_corrupt_copy_means_it_is_not_a_first_run() {
        let d = dir("history");
        std::fs::write(d.join("state.corrupt-20260101-000000.json"), b"").unwrap();
        let st = Store::load(d.join("state.json"));
        assert!(st.recovered_from.is_some(), "a warning, not a silent fresh start");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// review-durable LOW: temp files left by a crash mid-save are cleaned up at load.
    #[test]
    fn stale_temp_files_are_removed_at_load() {
        let d = dir("stale");
        let old = d.join("state.json.tmp-0123456789abcdef");
        std::fs::write(&old, b"half").unwrap();
        let f = std::fs::File::options().write(true).open(&old).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
        drop(f);
        let fresh = d.join("other.json.tmp-0123456789abcdef");
        std::fs::write(&fresh, b"not ours").unwrap();
        let _ = Store::load(d.join("state.json"));
        assert!(!old.exists(), "the stale temp file is removed");
        assert!(fresh.exists(), "another file's temp is left alone");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// review-durable LOW: if the damaged file can't be moved aside, it's never overwritten.
    #[test]
    fn a_damaged_file_that_cant_be_kept_is_never_overwritten() {
        let d = dir("nokeep");
        std::fs::write(d.join("state.json"), [0u8; 64]).unwrap();
        crate::durable::FAIL_QUARANTINE.with(|f| f.set(2));
        let st = Store::load(d.join("state.json"));
        st.save();
        crate::durable::FAIL_QUARANTINE.with(|f| f.set(0));
        assert_eq!(std::fs::read(d.join("state.json")).unwrap(), vec![0u8; 64], "the damaged file is untouched");
        assert!(st.recovered_from.as_deref().is_some_and(|w| w.contains("couldn't be moved aside")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_keeps_two_backups_and_no_temp_files() {
        let d = dir("rot");
        let mut st = Store::load(d.join("state.json"));
        crate::durable::SYNCS.with(|n| n.set(0));
        for seq in 1..=4 {
            st.need_seq = seq;
            let mut s = st.saver.get();
            s.rotate_now();
            st.saver.set(s);
            st.save();
        }
        assert_eq!(crate::durable::SYNCS.with(|n| n.get()), 4, "each save is synced to disk");
        let seq = |f: &str| serde_json::from_str::<Store>(&std::fs::read_to_string(d.join(f)).unwrap()).unwrap().need_seq;
        assert_eq!((seq("state.json"), seq("state.json.bak"), seq("state.json.bak2")), (4, 3, 2));
        let mut names: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["state.json", "state.json.bak", "state.json.bak2"]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
