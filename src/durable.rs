//! Crash-safe writes for the app's own files. A crash or power cut between a write and the
//! disk catching up can leave a renamed file empty or full of NULs, so every write goes to
//! a synced temp file first. state.json and the vault also keep two backups and, when they
//! can't be read, load a backup and keep the damaged file aside (never overwrite it).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    /// Files synced to disk by this thread (tests count them: a save is one synced write).
    pub static SYNCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Make moving a damaged file aside fail, as when it's locked or the disk is full:
    /// 1 = the rename fails (it's copied aside instead), 2 = the copy fails too.
    pub static FAIL_QUARANTINE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Write `bytes` to a new temp file beside `path` (unique name, so concurrent writers
/// can't collide) and sync it to disk. The caller renames it into place.
pub fn synced_temp(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.tmp-{:016x}", rand::random::<u64>()));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|_| sync_all(&f)));
    if let Err(e) = made {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
}

/// `File::sync_all`, counted in tests.
fn sync_all(f: &std::fs::File) -> io::Result<()> {
    f.sync_all()?;
    #[cfg(test)]
    SYNCS.with(|n| n.set(n.get() + 1));
    Ok(())
}

/// Replace `path` with `bytes` so a crash leaves the old file or the new one, both whole:
/// a synced temp file, renamed over it (on Windows written through), then the folder
/// synced where the platform allows it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = synced_temp(path, bytes)?;
    if let Err(e) = crate::config::replace_file(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    sync_dir(path);
    Ok(())
}

/// Make the rename itself durable. Windows: MOVEFILE_WRITE_THROUGH already did.
#[cfg(unix)]
pub fn sync_dir(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    }
}

#[cfg(not(unix))]
pub fn sync_dir(_path: &Path) {}

/// Backups are rotated at most this often: state.json is MBs and saved under the store lock,
/// so a save is one synced write and the rotation is a rename and a hard link.
pub const ROTATE_EVERY: std::time::Duration = std::time::Duration::from_secs(300);

/// What a save may do with the file on disk, kept in memory so a save never re-reads it.
#[derive(Clone, Copy, Default)]
pub struct Saver {
    /// The file on disk is known good: load parsed it, or this process wrote it synced.
    good: bool,
    /// `.bak` is known good: this process made it, or load restored from it.
    bak_good: bool,
    /// The file on disk is damaged and isn't kept aside yet: never overwrite it.
    damaged: bool,
    /// When the backups were last rotated (None: due).
    rotated: Option<std::time::Instant>,
    /// A failed save was logged; the next one is logged only after a save works again.
    pub logged: bool,
}

impl Saver {
    /// For a small file saved rarely (settings, the vault): look at what's on disk now.
    pub fn check<T: serde::de::DeserializeOwned>(path: &Path) -> Saver {
        let parses = |p: &Path| std::fs::read(p).ok().is_some_and(|b| serde_json::from_slice::<T>(&b).is_ok());
        let good = parses(path);
        Saver { good, bak_good: parses(&backup(path, 1)), damaged: !good && path.exists(), ..Default::default() }
    }

    /// Make the next save rotate the backups (tests).
    #[cfg(test)]
    pub fn rotate_now(&mut self) {
        self.rotated = None;
    }
}

/// `<file>.bak` (n = 1) or `<file>.bak2`.
pub(crate) fn backup(path: &Path, n: u8) -> PathBuf {
    let name = shown(path);
    path.with_file_name(if n == 1 { format!("{name}.bak") } else { format!("{name}.bak{n}") })
}

/// Move a damaged file aside as `<stem>.corrupt-<time>.<ext>` (copied if it can't be
/// moved), never deleting it. Returns its new name; None: it couldn't be kept.
fn quarantine(path: &Path) -> Option<PathBuf> {
    #[cfg(test)]
    let fail = FAIL_QUARANTINE.with(|f| f.get());
    #[cfg(not(test))]
    let fail = 0;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let at = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let to = (0..1000).map(|i| path.with_file_name(if i == 0 { format!("{stem}.corrupt-{at}{ext}") } else { format!("{stem}.corrupt-{at}-{i}{ext}") }))
        .find(|p| !p.exists())?;
    if fail < 2 && ((fail == 0 && std::fs::rename(path, &to).is_ok()) || std::fs::copy(path, &to).is_ok()) {
        Some(to)
    } else {
        None
    }
}

/// The names of the damaged copies of `path` kept by `quarantine` (a crash happened here).
pub fn corrupt_copies(path: &Path) -> Vec<String> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let Some(Ok(dir)) = path.parent().map(std::fs::read_dir) else { return vec![] };
    let mut v: Vec<String> = dir.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with(&format!("{stem}.corrupt-")) && n.ends_with(&ext)).collect();
    v.sort();
    v
}

/// Remove temp files a crash mid-save left beside `path` (its own and its backups', over a
/// minute old, so a write in progress is never touched).
fn clean_temps(path: &Path) {
    let prefix = format!("{}.", shown(path));
    let Some(Ok(dir)) = path.parent().map(std::fs::read_dir) else { return };
    for e in dir.flatten() {
        let stale = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > std::time::Duration::from_secs(60));
        if stale && e.file_name().to_str().is_some_and(|n| n.starts_with(&prefix) && n.contains(".tmp-")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn shown(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Save `bytes` to `path`: one synced write, keeping the last good versions as `.bak` and
/// `.bak2`. A damaged file is moved aside first, and never overwritten if it can't be.
pub fn save(path: &Path, bytes: &[u8], s: &mut Saver) -> io::Result<()> {
    if s.damaged {
        quarantine(path).ok_or_else(|| io::Error::other(format!("{} is damaged and couldn't be moved aside", shown(path))))?;
        s.damaged = false;
    }
    if s.good && s.rotated.is_none_or(|t| t.elapsed() >= ROTATE_EVERY) {
        rotate(path, s);
    }
    write_atomic(path, bytes)?;
    s.good = true;
    Ok(())
}

/// `.bak` → `.bak2` (only a known-good one), then the current file (known good) → `.bak`
/// by a hard link, so the file is never missing and nothing is rewritten; a synced copy
/// where links aren't supported. Every step is a rename, so a crash leaves good files.
fn rotate(path: &Path, s: &mut Saver) {
    s.rotated = Some(std::time::Instant::now());
    let (b1, b2) = (backup(path, 1), backup(path, 2));
    if s.bak_good && crate::config::replace_file(&b1, &b2).is_err_and(|e| e.kind() != io::ErrorKind::NotFound) {
        return;
    }
    s.bak_good = false;
    let link = b1.with_file_name(format!("{}.tmp-{:016x}", shown(&b1), rand::random::<u64>()));
    let tmp = match std::fs::hard_link(path, &link) {
        Ok(()) => link,
        Err(_) => match std::fs::read(path).and_then(|b| synced_temp(&b1, &b)) {
            Ok(t) => t,
            Err(_) => return,
        },
    };
    if crate::config::replace_file(&tmp, &b1).is_ok() {
        s.bak_good = true;
        sync_dir(path);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Rewrite the backups that exist with `bytes` (synced), so nothing removed lingers in them.
/// Both are tried; Err: the first that failed.
pub fn overwrite_backups(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut first = Ok(());
    for b in [backup(path, 1), backup(path, 2)] {
        if b.exists() {
            if let Err(e) = write_atomic(&b, bytes) {
                first = first.and(Err(io::Error::new(e.kind(), format!("can't rewrite {}: {e}", shown(&b)))));
            }
        }
    }
    first
}

/// What `load_or_recover` found.
pub struct Loaded<T> {
    /// None: start from defaults.
    pub value: Option<T>,
    /// For the user, unless all went well or this is a first run.
    pub warning: Option<String>,
    /// No file, no backup and no damaged copy: the first run here.
    pub fresh: bool,
    pub saver: Saver,
}

/// Load `path`, or when it's missing or damaged, its newest backup that parses. A damaged
/// file is moved aside first, never overwritten. It's a first run (no warning) only with no
/// file, no backup and no damaged copy from an earlier crash.
pub fn load_or_recover<T: serde::de::DeserializeOwned>(path: &Path) -> Loaded<T> {
    clean_temps(path);
    let parse = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<T>(&b).ok());
    let mut saver = Saver::default();
    let mut kept = None;
    if path.exists() {
        if let Some(v) = parse(path) {
            saver.good = true;
            return Loaded { value: Some(v), warning: None, fresh: false, saver };
        }
        kept = Some(match quarantine(path) {
            Some(k) => format!("the damaged file was kept as {}", shown(&k)),
            None => {
                saver.damaged = true;
                "it couldn't be moved aside, so it isn't saved over (changes won't be saved until it can be)".to_string()
            }
        });
    }
    let lost = match &kept {
        Some(k) => format!("{} couldn't be read (probably a crash or power cut while it was being saved); {k}", shown(path)),
        None => format!("{} was missing (probably a crash or power cut while it was being saved)", shown(path)),
    };
    let backups = [backup(path, 1), backup(path, 2)];
    for (i, b) in backups.iter().enumerate() {
        if let Some(v) = parse(b) {
            saver.bak_good = i == 0;
            let warning = format!("{lost}. Restored from {}: changes since its last save are lost.", shown(b));
            return Loaded { value: Some(v), warning: Some(warning), fresh: false, saver };
        }
    }
    if kept.is_none() && !backups.iter().any(|b| b.exists()) && corrupt_copies(path).is_empty() {
        return Loaded { value: None, warning: None, fresh: true, saver };
    }
    Loaded { value: None, warning: Some(format!("{lost}. No usable backup was found, so it started empty.")), fresh: false, saver }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rereview-durable LOW: a .bak that can't be rewritten doesn't stop .bak2 being
    /// rewritten, and the failure is reported.
    #[test]
    fn overwrite_backups_tries_both_and_reports_a_failure() {
        let d = std::env::temp_dir().join(format!("orch-durable-overwrite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = d.join("vault.json");
        // A folder where .bak should be: it can't be replaced by a file.
        std::fs::create_dir_all(backup(&p, 1).join("x")).unwrap();
        std::fs::write(backup(&p, 2), b"{\"old\": 1}").unwrap();
        assert!(overwrite_backups(&p, b"{\"new\": 1}").is_err(), "the failure is reported");
        assert_eq!(std::fs::read(backup(&p, 2)).unwrap(), b"{\"new\": 1}", ".bak2 was rewritten anyway");
        let _ = std::fs::remove_dir_all(&d);
    }
}
