//! Content pipelines: stage timings and per-item progress + ETA (docs/pipeline-wave2-plan.md,
//! slice 2, P24) and what the item timeline card (P7) needs beyond the board.
//!
//! The app keeps its own record of how long each stage's agent work took: from when a scan
//! first sees a cell working to when it sees it in review or done. The manifest's
//! `started`/`finished` are agent-written, so they are only a fallback when the app missed the
//! start, and are clamped. Time waiting for the user's review is never counted. Display only:
//! nothing here decides anything.

use super::App;
use crate::pipeline::Manifest;
use crate::pipeline_decide as pd;
use serde_json::{json, Map, Value};

/// Runs kept per stage (newest last).
pub const MAX_RUNS: usize = 50;
/// Runs a stage needs before its time counts towards an ETA.
pub const MIN_RUNS: usize = 3;
/// The longest a run can count for: 30 days.
pub const MAX_SECS: f64 = 30.0 * 86_400.0;
/// A pipeline the scan hasn't seen for this long is forgotten (in memory only): 1 day.
pub const SEEN_FOR: f64 = 86_400.0;

/// A stage status that ends the agent's work on it (what follows is the user's or nobody's).
fn finished(status: &str) -> bool {
    status == "review" || status == "done"
}

impl App {
    /// Called by `pipeline_scan` for every pipeline file with no errors (the 30 s tick and
    /// after each `pipeline_update`): records stage timings as the app sees them change.
    pub(super) fn pipeline_observe(&self, ws: &str, file_id: &str, m: &Manifest) {
        self.pipeline_observe_at(ws, file_id, m, crate::store::now());
    }

    /// `pipeline_observe` at the time `t`. A run is recorded once, when a scan sees a cell
    /// that wasn't in review or done now in one of them: the app's own time since it first saw
    /// it working, or the manifest's times when it missed the start. Nothing on a cell's first
    /// look (an app restart, a new file): the app can't tell a new run from an old one, and
    /// nothing when the clock went back since it saw the start.
    /// Pruned on the way: cells no longer in the file, pipelines not scanned for `SEEN_FOR`
    /// (in memory), and the saved timings of stages no longer in the file.
    fn pipeline_observe_at(&self, ws: &str, file_id: &str, m: &Manifest, t: f64) {
        let key = pd::floor_key(ws, file_id);
        let mut runs: Vec<(String, f64)> = vec![];
        let mut st = self.store.lock().unwrap();
        let old = st.pipeline_seen.remove(&key).map(|p| p.1).unwrap_or_default();
        let mut seen = std::collections::HashMap::new();
        for it in &m.items {
            for s in &m.stages {
                let Some(cell) = it.stages.get(&s.id) else { continue };
                let k = format!("{}|{}", it.id, s.id);
                let prev = old.get(&k);
                let since = match (prev, cell.status.as_str()) {
                    (Some((p, since)), "working") if p == "working" => *since,
                    (Some(_), "working") => Some(t),
                    _ => None,
                };
                if let Some((p, since)) = prev {
                    if finished(&cell.status) && !finished(p) {
                        let secs = match since {
                            Some(t0) if p == "working" => (t >= *t0).then(|| t - t0),
                            _ => manifest_secs(cell.started.as_deref(), cell.finished.as_deref()).map(f64::from),
                        };
                        if let Some(secs) = secs {
                            runs.push((s.id.clone(), secs));
                        }
                    }
                }
                seen.insert(k, (cell.status.clone(), since));
            }
        }
        st.pipeline_seen.retain(|_, p| t - p.0 <= SEEN_FOR);
        st.pipeline_seen.insert(key.clone(), (t, seen));
        let mut changed = false;
        if let Some(stages) = st.pipeline_timing.get_mut(&key) {
            let n = stages.len();
            stages.retain(|id, _| m.stages.iter().any(|s| s.id == *id));
            changed = stages.len() != n;
        }
        if !runs.is_empty() && (st.pipeline_timing.contains_key(&key) || st.pipeline_timing.len() < pd::MAX_FLOOR_PIPELINES) {
            let stages = st.pipeline_timing.entry(key).or_default();
            for (stage, secs) in runs {
                push_run(stages.entry(stage).or_default(), secs);
            }
            changed = true;
        }
        if changed {
            st.save();
        }
    }

    /// Per item progress and ETA for the board's `extras.eta`, each stage's median and the
    /// app's decisions with their source (for the timeline card):
    /// `{stages: {id: {median, runs}}, items: {id: {done, total, eta_lo, eta_hi, reviews,
    /// note}}, decisions: {"item/stage": {verdict, note, at, source, ..}}}`. Times in seconds.
    /// An item's ETA is p25..p75 of each remaining stage's runs, summed; null ("no history
    /// yet") while one of them has fewer than `MIN_RUNS`. `reviews`: a stage left still
    /// waits for the user, whose time isn't in the ETA. A user-gated stage counts from the
    /// app's review state, as on the board: done once approved, waiting while awaiting,
    /// agent work after a redo, whatever the file's status says.
    pub(super) fn pipeline_eta(&self, ws: &str, file_id: &str, m: &Manifest) -> Value {
        let key = pd::floor_key(ws, file_id);
        let prefix = format!("{key}|");
        let floors = self.pipeline_floors(ws, file_id, m);
        let dirs = crate::api::v1_media::served_dirs(self);
        let decided = self.pipeline_decisions(ws, file_id);
        let review: std::collections::HashMap<(String, String), &str> = pd::cells(std::path::Path::new(ws), file_id, m, &floors, &decided, &dirs, false)
            .into_iter().filter(|c| !c.state.is_empty()).map(|c| ((c.item, c.stage), c.state)).collect();
        let st = self.store.lock().unwrap();
        let timing = st.pipeline_timing.get(&key);
        let sorted = |stage: &str| -> Option<Vec<f32>> {
            let mut r = timing.and_then(|t| t.get(stage)).filter(|r| r.len() >= MIN_RUNS)?.clone();
            r.sort_by(f32::total_cmp);
            Some(r)
        };
        let stages: Map<String, Value> = m.stages.iter().map(|s| {
            let n = timing.and_then(|t| t.get(&s.id)).map_or(0, Vec::len);
            (s.id.clone(), json!({"median": sorted(&s.id).map(|r| percentile(&r, 0.5)), "runs": n}))
        }).collect();
        let items: Map<String, Value> = m.items.iter().map(|it| {
            let (mut done, mut total, mut reviews) = (0, 0, false);
            let mut eta = Some((0.0f32, 0.0f32));
            for s in &m.stages {
                let file = it.stages.get(&s.id).map_or("todo", |c| c.status.as_str());
                if file == "skipped" {
                    continue;
                }
                total += 1;
                let rs = review.get(&(it.id.clone(), s.id.clone())).copied();
                // A check that didn't pass waits on the user like a user gate (P20).
                let gated = match pd::effective(&floors, m, &s.id).gate.as_str() {
                    "user" => true,
                    "check" => rs == Some("awaiting"),
                    _ => false,
                };
                let status = match rs {
                    Some("approved") => "done",
                    Some("awaiting") => "review",
                    Some(_) => "redo",
                    None => file,
                };
                if status == "done" {
                    done += 1;
                    continue;
                }
                reviews |= gated;
                if status == "review" {
                    continue;
                }
                eta = match (eta, sorted(&s.id)) {
                    (Some((lo, hi)), Some(r)) => Some((lo + percentile(&r, 0.25), hi + percentile(&r, 0.75))),
                    _ => None,
                };
            }
            (it.id.clone(), json!({"done": done, "total": total, "eta_lo": eta.map(|e| e.0), "eta_hi": eta.map(|e| e.1),
                "reviews": reviews, "note": if eta.is_none() { "no history yet" } else { "" }}))
        }).collect();
        let decisions: Map<String, Value> = decided.iter().map(|(k, d)| {
            let mut v = serde_json::to_value(d).unwrap_or_default();
            if let Some(o) = v.as_object_mut() {
                o.remove("fingerprint");
                o.remove("hashes");
            }
            (k.strip_prefix(&prefix).unwrap_or(k).replacen('|', "/", 1), v)
        }).collect();
        json!({"stages": stages, "items": items, "decisions": decisions})
    }
}

/// The `p` (0..=1) percentile of sorted values, linearly interpolated.
pub(super) fn percentile(sorted: &[f32], p: f32) -> f32 {
    let Some(last) = sorted.len().checked_sub(1) else { return 0.0 };
    let x = p.clamp(0.0, 1.0) * last as f32;
    let (i, f) = (x.floor() as usize, x.fract());
    match sorted.get(i + 1) {
        Some(next) => sorted[i] + (next - sorted[i]) * f,
        None => sorted[i],
    }
}

/// A run's length from the manifest's (agent-written) times: None if either is missing or
/// unreadable or it finished before it started; at most `MAX_SECS`.
pub(super) fn manifest_secs(started: Option<&str>, finished: Option<&str>) -> Option<f32> {
    let at = |s: Option<&str>| chrono::DateTime::parse_from_rfc3339(s?).ok();
    let secs = (at(finished)? - at(started)?).num_milliseconds() as f64 / 1000.0;
    (secs >= 0.0).then(|| secs.min(MAX_SECS) as f32)
}

/// Add one run to a stage's history (clamped to 0..`MAX_SECS`), keeping the newest `MAX_RUNS`.
fn push_run(runs: &mut Vec<f32>, secs: f64) {
    runs.push(secs.clamp(0.0, MAX_SECS) as f32);
    while runs.len() > MAX_RUNS {
        runs.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn new_app() -> (crate::pipeline::tests::Tmp, Arc<App>, String) {
        let root = crate::pipeline::tests::tmp("peta");
        let (data, ws) = (root.join("data"), root.join("ws"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&ws).unwrap();
        let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
        (root, app, ws.to_string_lossy().to_string())
    }

    /// One item `i1` (plus `more` items), stages a, b, c (c gated by the user), with the
    /// given status of stage a (b and c todo).
    fn man(a: &str, started: Option<&str>, finished: Option<&str>) -> Manifest {
        serde_json::from_value(json!({
            "schema": crate::pipeline::SCHEMA, "id": "p", "title": "P",
            "stages": [{"id": "a", "gate": "auto"}, {"id": "b", "gate": "auto"}, {"id": "c", "gate": "user"}],
            "items": [{"id": "i1", "stages": {
                "a": {"status": a, "started": started, "finished": finished},
                "b": {"status": "todo"}, "c": {"status": "todo"}}}],
        })).unwrap()
    }

    fn runs(app: &App, ws: &str, stage: &str) -> Vec<f32> {
        let st = app.store.lock().unwrap();
        st.pipeline_timing.get(&pd::floor_key(ws, "p")).and_then(|m| m.get(stage)).cloned().unwrap_or_default()
    }

    #[test]
    fn percentiles_interpolate() {
        let v = [10.0, 20.0, 30.0, 40.0, 50.0];
        assert_eq!(percentile(&v, 0.5), 30.0);
        assert_eq!(percentile(&v, 0.25), 20.0);
        assert_eq!(percentile(&v, 0.75), 40.0);
        assert_eq!(percentile(&[10.0, 20.0], 0.5), 15.0);
        assert_eq!(percentile(&[10.0, 20.0, 40.0], 0.25), 15.0);
        assert_eq!(percentile(&[7.0], 0.75), 7.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn manifest_times_are_checked_and_clamped() {
        assert_eq!(manifest_secs(Some("2026-12-02T10:00:00Z"), Some("2026-12-02T10:01:30Z")), Some(90.0));
        assert_eq!(manifest_secs(Some("2026-12-02T10:00:00Z"), Some("2026-12-02T09:00:00Z")), None, "finished before started");
        assert_eq!(manifest_secs(Some("yesterday"), Some("2026-12-02T09:00:00Z")), None);
        assert_eq!(manifest_secs(None, Some("2026-12-02T09:00:00Z")), None);
        assert_eq!(manifest_secs(Some("2026-12-02T10:00:00Z"), None), None);
        assert_eq!(manifest_secs(Some("2020-01-01T00:00:00Z"), Some("2026-12-02T10:00:00Z")), Some(MAX_SECS as f32));
    }

    #[test]
    fn runs_are_clamped_and_trimmed() {
        let mut r = vec![];
        push_run(&mut r, -5.0);
        push_run(&mut r, 1e12);
        assert_eq!(r, vec![0.0, MAX_SECS as f32]);
        for i in 0..MAX_RUNS + 7 {
            push_run(&mut r, i as f64);
        }
        assert_eq!(r.len(), MAX_RUNS);
        assert_eq!(*r.last().unwrap(), (MAX_RUNS + 6) as f32, "newest kept");
        assert_eq!(r[0], 7.0, "oldest dropped");
    }

    /// The app's own clock counts: working seen at t, review seen at t+120 → 120 s, whatever
    /// the manifest's times say. Scans that see nothing new record nothing more.
    #[test]
    fn observe_records_what_the_app_saw_once() {
        let (_root, app, ws) = new_app();
        let lie = (Some("2026-12-02T10:00:00Z"), Some("2026-12-02T10:00:01Z"));
        app.pipeline_observe_at(&ws, "p", &man("todo", None, None), 1000.0);
        app.pipeline_observe_at(&ws, "p", &man("working", None, None), 1030.0);
        app.pipeline_observe_at(&ws, "p", &man("working", None, None), 1060.0);
        app.pipeline_observe_at(&ws, "p", &man("review", lie.0, lie.1), 1150.0);
        app.pipeline_observe_at(&ws, "p", &man("review", lie.0, lie.1), 1180.0);
        app.pipeline_observe_at(&ws, "p", &man("done", lie.0, lie.1), 5000.0);
        app.pipeline_observe_at(&ws, "p", &man("done", lie.0, lie.1), 6000.0);
        assert_eq!(runs(&app, &ws, "a"), vec![120.0], "one run, the app's time; the review wait not counted");
        assert!(runs(&app, &ws, "b").is_empty());
        // Saved: a reload has it.
        let saved = crate::store::Store::load(app.paths.data_dir.join("state.json"));
        assert_eq!(saved.pipeline_timing[&pd::floor_key(&ws, "p")]["a"], vec![120.0]);
    }

    /// A run the app didn't see start (already working at its first look, or straight from
    /// todo to done between scans) falls back to the manifest's times; bad ones are dropped.
    #[test]
    fn observe_falls_back_to_manifest_times_only_when_it_missed_the_start() {
        let (_root, app, ws) = new_app();
        let ok = (Some("2026-12-02T10:00:00Z"), Some("2026-12-02T10:00:45Z"));
        app.pipeline_observe_at(&ws, "p", &man("working", None, None), 1000.0);
        app.pipeline_observe_at(&ws, "p", &man("review", ok.0, ok.1), 1500.0);
        assert_eq!(runs(&app, &ws, "a"), vec![45.0]);
        app.pipeline_observe_at(&ws, "p", &man("redo", None, None), 1600.0);
        app.pipeline_observe_at(&ws, "p", &man("done", ok.0, ok.1), 1700.0);
        assert_eq!(runs(&app, &ws, "a"), vec![45.0, 45.0], "todo/redo → done between scans");
        app.pipeline_observe_at(&ws, "p", &man("redo", None, None), 1800.0);
        app.pipeline_observe_at(&ws, "p", &man("done", ok.1, ok.0), 1900.0);
        assert_eq!(runs(&app, &ws, "a"), vec![45.0, 45.0], "finished before started: dropped");
        // First look at a done cell (an app restart): nothing.
        let (_root2, app2, ws2) = new_app();
        app2.pipeline_observe_at(&ws2, "p", &man("done", ok.0, ok.1), 1000.0);
        assert!(runs(&app2, &ws2, "a").is_empty());
    }

    /// The scan (what the 30 s tick and every `pipeline_update` run) records runs.
    #[test]
    fn the_scan_records_runs() {
        let (_root, app, ws) = new_app();
        let w = std::path::Path::new(&ws);
        crate::pipeline::update(w, &json!({"pipeline": "p", "stages": [{"id": "a", "gate": "auto"}],
            "items": [{"id": "i1"}], "updates": [{"item": "i1", "stage": "a", "status": "todo"}]})).unwrap();
        app.pipeline_scan(&ws);
        crate::pipeline::update(w, &json!({"pipeline": "p", "updates": [{"item": "i1", "stage": "a", "status": "working"}]})).unwrap();
        app.pipeline_scan(&ws);
        app.pipeline_scan(&ws);
        assert!(runs(&app, &ws, "a").is_empty());
        crate::pipeline::update(w, &json!({"pipeline": "p", "updates": [{"item": "i1", "stage": "a", "status": "done"}]})).unwrap();
        app.pipeline_scan(&ws);
        app.pipeline_scan(&ws);
        assert_eq!(runs(&app, &ws, "a").len(), 1);
    }

    /// The timing map is capped like the floors: a new pipeline past the cap isn't kept.
    #[test]
    fn timing_map_is_capped() {
        let (_root, app, ws) = new_app();
        {
            let mut st = app.store.lock().unwrap();
            for i in 0..pd::MAX_FLOOR_PIPELINES {
                st.pipeline_timing.insert(format!("x|{i}"), Default::default());
            }
        }
        app.pipeline_observe_at(&ws, "p", &man("todo", None, None), 1000.0);
        app.pipeline_observe_at(&ws, "p", &man("working", None, None), 1010.0);
        app.pipeline_observe_at(&ws, "p", &man("done", None, None), 1020.0);
        let st = app.store.lock().unwrap();
        assert_eq!(st.pipeline_timing.len(), pd::MAX_FLOOR_PIPELINES);
        assert!(!st.pipeline_timing.contains_key(&pd::floor_key(&ws, "p")));
    }

    /// The app's gates as the file says them (the app itself starts a new stage at "user").
    fn gates_as_file(app: &App, ws: &str, m: &Manifest) {
        let f = m.stages.iter().map(|s| (s.id.clone(), pd::StageFloor { gate: s.gate.clone().unwrap_or_default(), ..Default::default() })).collect();
        app.store.lock().unwrap().pipeline_floors.insert(pd::floor_key(ws, "p"), f);
    }

    fn set_runs(app: &App, ws: &str, stage: &str, r: &[f32]) {
        app.store.lock().unwrap().pipeline_timing.entry(pd::floor_key(ws, "p")).or_default().insert(stage.into(), r.to_vec());
    }

    /// No ETA until every remaining stage has ≥3 runs; then p25..p75 summed over the
    /// remaining stages (not ones in review or done), and the user's reviews flagged.
    #[test]
    fn eta_needs_three_runs_per_remaining_stage() {
        let (_root, app, ws) = new_app();
        let m = man("done", None, None);
        gates_as_file(&app, &ws, &m);
        set_runs(&app, &ws, "b", &[10.0, 20.0, 30.0]);
        set_runs(&app, &ws, "c", &[100.0, 200.0]);
        let e = app.pipeline_eta(&ws, "p", &m);
        let i = &e["items"]["i1"];
        assert_eq!((i["done"].as_u64(), i["total"].as_u64()), (Some(1), Some(3)));
        assert!(i["eta_lo"].is_null() && i["eta_hi"].is_null(), "c has 2 runs: {i}");
        assert_eq!(i["note"], "no history yet");
        assert!(e["stages"]["c"]["median"].is_null());
        set_runs(&app, &ws, "c", &[100.0, 200.0, 300.0]);
        let e = app.pipeline_eta(&ws, "p", &m);
        let i = &e["items"]["i1"];
        assert_eq!(i["eta_lo"].as_f64(), Some(15.0 + 150.0));
        assert_eq!(i["eta_hi"].as_f64(), Some(25.0 + 250.0));
        assert_eq!(i["reviews"], true, "c is gated by the user");
        assert_eq!(e["stages"]["b"]["median"].as_f64(), Some(20.0));
        assert_eq!(e["stages"]["b"]["runs"].as_u64(), Some(3));
    }

    /// Skipped stages don't count towards the total, stages in review add no agent time,
    /// and a finished item has an ETA of zero.
    #[test]
    fn eta_skips_skipped_and_reviewed_stages() {
        let (_root, app, ws) = new_app();
        let m: Manifest = serde_json::from_value(json!({
            "schema": crate::pipeline::SCHEMA, "id": "p",
            "stages": [{"id": "a", "gate": "user"}, {"id": "b", "gate": "auto"}, {"id": "c", "gate": "auto"}],
            "items": [{"id": "i1", "stages": {"a": {"status": "review"}, "b": {"status": "skipped"}, "c": {"status": "todo"}}},
                      {"id": "i2", "stages": {"a": {"status": "done"}, "b": {"status": "done"}, "c": {"status": "skipped"}}}],
        })).unwrap();
        gates_as_file(&app, &ws, &m);
        set_runs(&app, &ws, "c", &[4.0, 4.0, 4.0]);
        decide(&app, &ws, "i2", "a", "approved");
        let e = app.pipeline_eta(&ws, "p", &m);
        let (i1, i2) = (&e["items"]["i1"], &e["items"]["i2"]);
        assert_eq!((i1["done"].as_u64(), i1["total"].as_u64()), (Some(0), Some(2)));
        assert_eq!((i1["eta_lo"].as_f64(), i1["eta_hi"].as_f64()), (Some(4.0), Some(4.0)), "a waits for review: no history needed");
        assert_eq!(i1["reviews"], true);
        assert_eq!((i2["done"].as_u64(), i2["total"].as_u64()), (Some(2), Some(2)));
        assert_eq!((i2["eta_lo"].as_f64(), i2["eta_hi"].as_f64()), (Some(0.0), Some(0.0)));
        assert_eq!(i2["reviews"], false);
    }

    /// Record the user's decision on the (empty) outputs of item/stage, as the window would.
    fn decide(app: &App, ws: &str, item: &str, stage: &str, verdict: &str) {
        let dirs = crate::api::v1_media::served_dirs(app);
        let fingerprint = pd::outputs(std::path::Path::new(ws), None, &[], &dirs, true).fingerprint;
        app.store.lock().unwrap().pipeline_decisions.insert(pd::decision_key(ws, "p", item, stage),
            pd::Decision { verdict: verdict.into(), fingerprint, at: 1.0, source: "window".into(), ..Default::default() });
    }

    /// A user-gated stage the agent calls "done" is done only once the user approved it (as
    /// on the board); until then it waits for review (no agent time), and after a redo the
    /// agent's work is still to come.
    #[test]
    fn eta_counts_a_gated_stage_done_only_when_the_user_approved_it() {
        let (_root, app, ws) = new_app();
        let m: Manifest = serde_json::from_value(json!({
            "schema": crate::pipeline::SCHEMA, "id": "p",
            "stages": [{"id": "a", "gate": "auto"}, {"id": "c", "gate": "user"}],
            "items": [{"id": "i1", "stages": {"a": {"status": "done"}, "c": {"status": "done"}}}],
        })).unwrap();
        gates_as_file(&app, &ws, &m);
        let i1 = |app: &App| app.pipeline_eta(&ws, "p", &m)["items"]["i1"].clone();
        let e = i1(&app);
        assert_eq!((e["done"].as_u64(), e["total"].as_u64(), e["reviews"].as_bool()), (Some(1), Some(2), Some(true)), "{e}");
        assert_eq!((e["eta_lo"].as_f64(), e["eta_hi"].as_f64()), (Some(0.0), Some(0.0)), "awaiting: no agent time");
        decide(&app, &ws, "i1", "c", "redo");
        let e = i1(&app);
        assert_eq!((e["done"].as_u64(), e["reviews"].as_bool()), (Some(1), Some(true)));
        assert!(e["eta_lo"].is_null(), "a redo is agent work still to come: {e}");
        decide(&app, &ws, "i1", "c", "approved");
        let e = i1(&app);
        assert_eq!((e["done"].as_u64(), e["total"].as_u64(), e["reviews"].as_bool()), (Some(2), Some(2), Some(false)));
    }

    /// A clock that jumps back between scans records nothing (not a 0 s run).
    #[test]
    fn observe_drops_a_run_when_the_clock_went_back() {
        let (_root, app, ws) = new_app();
        app.pipeline_observe_at(&ws, "p", &man("todo", None, None), 1000.0);
        app.pipeline_observe_at(&ws, "p", &man("working", None, None), 1010.0);
        app.pipeline_observe_at(&ws, "p", &man("review", None, None), 900.0);
        assert!(runs(&app, &ws, "a").is_empty());
    }

    /// The in-memory record forgets cells no longer in the file, and pipelines not scanned
    /// for a day (deleted, broken or in a closed workspace); the saved timings forget
    /// stages no longer in the file.
    #[test]
    fn observe_prunes_what_is_gone() {
        let (_root, app, ws) = new_app();
        let seen = |app: &App, file: &str| -> Vec<String> {
            let st = app.store.lock().unwrap();
            let mut v: Vec<String> = st.pipeline_seen.get(&pd::floor_key(&ws, file)).map(|p| p.1.keys().cloned().collect()).unwrap_or_default();
            v.sort();
            v
        };
        app.pipeline_observe_at(&ws, "gone", &man("todo", None, None), 1000.0);
        app.pipeline_observe_at(&ws, "p", &man("todo", None, None), 1000.0);
        assert_eq!(seen(&app, "p"), vec!["i1|a", "i1|b", "i1|c"]);
        set_runs(&app, &ws, "old", &[1.0]);
        set_runs(&app, &ws, "b", &[1.0]);
        let mut m = man("todo", None, None);
        m.stages.retain(|s| s.id != "c");
        m.items[0].id = "i0".into();
        app.pipeline_observe_at(&ws, "p", &m, 1030.0);
        assert_eq!(seen(&app, "p"), vec!["i0|a", "i0|b"], "item i1 and stage c are gone");
        let st = app.store.lock().unwrap();
        let kept: Vec<&String> = st.pipeline_timing[&pd::floor_key(&ws, "p")].keys().collect();
        assert_eq!(kept, vec!["b"], "stage old is gone");
        let saved = crate::store::Store::load(app.paths.data_dir.join("state.json"));
        assert!(!saved.pipeline_timing[&pd::floor_key(&ws, "p")].contains_key("old"), "the prune is saved");
        drop(st);
        assert!(!seen(&app, "gone").is_empty(), "scanned a moment ago");
        app.pipeline_observe_at(&ws, "p", &m, 1000.0 + SEEN_FOR + 1.0);
        assert!(seen(&app, "gone").is_empty(), "not scanned for a day");
        assert_eq!(seen(&app, "p"), vec!["i0|a", "i0|b"]);
    }

    /// The card shows the app's decision with its source, never the file's.
    #[test]
    fn eta_lists_the_apps_decisions() {
        let (_root, app, ws) = new_app();
        app.store.lock().unwrap().pipeline_decisions.insert(pd::decision_key(&ws, "p", "i1", "c"), pd::Decision {
            verdict: "approved".into(), at: 42.0, source: "window".into(), ..Default::default() });
        let e = app.pipeline_eta(&ws, "p", &man("done", None, None));
        let d = &e["decisions"]["i1/c"];
        assert_eq!((d["verdict"].as_str(), d["at"].as_f64(), d["source"].as_str()), (Some("approved"), Some(42.0), Some("window")));
        assert!(d.get("fingerprint").is_none() && d.get("hashes").is_none());
    }

    /// A state file from before timings existed still loads, everything else intact.
    #[test]
    fn old_state_without_timings_loads() {
        let root = crate::pipeline::tests::tmp("peta-old");
        let f = root.join("state.json");
        std::fs::write(&f, json!({"workspace": "w", "pipeline_floors": {"w|p": {"a": {"gate": "user", "needs": []}}}}).to_string()).unwrap();
        let st = crate::store::Store::load(f);
        assert_eq!(st.workspace, "w");
        assert_eq!(st.pipeline_floors["w|p"]["a"].gate, "user");
        assert!(st.pipeline_timing.is_empty());
    }
}
