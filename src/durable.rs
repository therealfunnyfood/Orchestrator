//! Crash-safe writes for the app's own files. A crash or power cut between a write and the
//! disk catching up can leave a renamed file empty or full of NULs, so every write goes to
//! a synced temp file first. state.json and the vault also keep two backups and, when they
//! can't be read, load a backup and keep the damaged file aside (never overwrite it).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Write `bytes` to a new temp file beside `path` (unique name, so concurrent writers
/// can't collide) and sync it to disk. The caller renames it into place.
pub fn synced_temp(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.tmp-{:016x}", rand::random::<u64>()));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|_| f.sync_all()));
    if let Err(e) = made {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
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

/// `<file>.bak` (n = 1) or `<file>.bak2`.
fn backup(path: &Path, n: u8) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(if n == 1 { format!("{name}.bak") } else { format!("{name}.bak{n}") })
}

fn valid_json(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde::de::IgnoredAny>(bytes).is_ok()
}

/// Move a damaged file aside as `<stem>.corrupt-<time>.<ext>` (copied if it can't be
/// moved), never deleting it. Returns its new name.
fn quarantine(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let at = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let to = (0..1000).map(|i| path.with_file_name(if i == 0 { format!("{stem}.corrupt-{at}{ext}") } else { format!("{stem}.corrupt-{at}-{i}{ext}") }))
        .find(|p| !p.exists())?;
    if std::fs::rename(path, &to).is_ok() || std::fs::copy(path, &to).is_ok() {
        Some(to)
    } else {
        None
    }
}

fn shown(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Save `bytes` to `path`, keeping the last two good versions as `.bak` and `.bak2`. Only a
/// file that parses as JSON is rotated, so a damaged one never pushes out a good backup; a
/// damaged one is moved aside instead of overwritten.
pub fn save_with_backups(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match std::fs::read(path) {
        Ok(cur) if valid_json(&cur) => {
            let (b1, b2) = (backup(path, 1), backup(path, 2));
            if std::fs::read(&b1).is_ok_and(|b| valid_json(&b)) {
                let _ = crate::config::replace_file(&b1, &b2);
            }
            let _ = write_atomic(&b1, &cur);
        }
        Ok(_) => {
            quarantine(path);
        }
        Err(_) => {}
    }
    write_atomic(path, bytes)
}

/// Load `path`, or when it's missing or damaged, its newest backup that parses. A damaged
/// file is moved aside first, never overwritten. Returns the value (None: start from
/// defaults) and, unless this is a first run (no file, no backup), a warning for the user.
pub fn load_or_recover<T: serde::de::DeserializeOwned>(path: &Path) -> (Option<T>, Option<String>) {
    let parse = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<T>(&b).ok());
    let mut kept = None;
    if path.exists() {
        if let Some(v) = parse(path) {
            return (Some(v), None);
        }
        kept = Some(quarantine(path).map_or_else(|| "it couldn't be moved aside".to_string(), |k| format!("the damaged file was kept as {}", shown(&k))));
    }
    let lost = match &kept {
        Some(k) => format!("{} couldn't be read (probably a crash or power cut while it was being saved); {k}", shown(path)),
        None => format!("{} was missing (probably a crash or power cut while it was being saved)", shown(path)),
    };
    let backups = [backup(path, 1), backup(path, 2)];
    for b in &backups {
        if let Some(v) = parse(b) {
            return (Some(v), Some(format!("{lost}. Restored from {}: changes since its last save are lost.", shown(b))));
        }
    }
    if kept.is_none() && !backups.iter().any(|b| b.exists()) {
        return (None, None);
    }
    (None, Some(format!("{lost}. No usable backup was found, so it started empty.")))
}
