//! Looks again at one folder after the change journal said something happened in it: what is in it now is compared with
//! what the index holds for it, nothing else is walked. A folder that appeared (made, or renamed or moved in with its
//! contents) is read whole; one that is gone leaves the index with everything below it.

use crate::crawler::{see, Root};
use crate::rules::Custom;
use crate::store::Store;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn every_file(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => every_file(&path, out),
            Ok(kind) if kind.is_file() => out.push(path),
            _ => {}
        }
    }
}

/// Brings the index in line with one folder.
pub fn refresh_folder(store: &mut Store, dir: &Path, roots: &[Root], custom: &Custom) -> Result<()> {
    if !dir.is_dir() {
        store.forget(dir)?;
        return Ok(());
    }
    let prefix = format!("{}{}", dir.to_string_lossy().trim_end_matches('\\'), std::path::MAIN_SEPARATOR);
    let stored = store.paths_under(&prefix)?;
    let mut on_disk_files: HashSet<String> = HashSet::new();
    let mut on_disk_dirs: HashSet<String> = HashSet::new();
    let mut fresh: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_file() => {
                    on_disk_files.insert(lower(&path));
                    match see(&path, roots, custom) {
                        Some(seen) => {
                            store.touch(&seen)?;
                        }
                        None => {
                            store.forget_file(&path)?;
                        }
                    }
                }
                Ok(kind) if kind.is_dir() => {
                    let name = lower(&path);
                    let below = format!("{name}{}", std::path::MAIN_SEPARATOR);
                    on_disk_dirs.insert(name);
                    // A folder the index knows nothing about came in whole.
                    if !stored.iter().any(|known| lower(Path::new(known)).starts_with(&below)) {
                        every_file(&path, &mut fresh);
                    }
                }
                _ => {}
            }
        }
    }
    for path in fresh {
        if let Some(seen) = see(&path, roots, custom) {
            store.touch(&seen)?;
        }
    }
    let mut gone_folders: HashSet<String> = HashSet::new();
    for known in &stored {
        let lowered = lower(Path::new(known));
        let rest = &lowered[prefix.len().min(lowered.len())..];
        match rest.split_once(std::path::MAIN_SEPARATOR) {
            None => {
                if !on_disk_files.contains(&lowered) {
                    store.forget_file(Path::new(known))?;
                }
            }
            Some((sub, _)) => {
                let folder = format!("{}{sub}", lower(Path::new(&prefix)));
                if !on_disk_dirs.contains(&folder) && gone_folders.insert(folder) {
                    let original = &known[..prefix.len() + sub.len()];
                    store.forget(Path::new(original))?;
                }
            }
        }
    }
    Ok(())
}
