//! Folder listings for the file browser: markdown files, and folders that lead to some.

use crate::links::is_markdown;
use crate::paths::from_web;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

/// Time all folders of one listing together may be searched for.
const SEARCH_TIME: Duration = Duration::from_millis(80);
/// Entries looked at per folder, so that one huge folder cannot use up the time of all.
const SEARCH_ENTRIES: usize = 5000;
/// Large, and never where notes are kept.
const SKIP: &[&str] = &["node_modules", "target", "__pycache__", "venv"];

#[derive(Serialize)]
pub struct Listing {
    dirs: Vec<String>,
    files: Vec<String>,
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// Whether there is markdown somewhere below `dir`; `None` when a limit was hit first.
/// Breadth first, as notes tend to be near the top.
fn leads_to_markdown(dir: &Path, deadline: Instant) -> Option<bool> {
    let mut queue = VecDeque::from([dir.to_path_buf()]);
    let mut left = SEARCH_ENTRIES;
    while let Some(d) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            if left == 0 || Instant::now() >= deadline {
                return None;
            }
            left -= 1;
            let name = e.file_name();
            let name = name.to_string_lossy();
            // Links to folders are not followed here: they can form loops.
            let Ok(kind) = e.file_type() else { continue };
            if hidden(&name) {
                continue;
            }
            if kind.is_dir() {
                if !SKIP.contains(&name.as_ref()) {
                    queue.push_back(e.path());
                }
            } else if is_markdown(Path::new(name.as_ref())) {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// The letters of all drives, without waiting for ones that are not reachable.
#[cfg(windows)]
fn drives() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn GetLogicalDrives() -> u32;
    }
    let mask = GetLogicalDrives();
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| format!("{}:", (b'A' + i) as char)).collect()
}

/// Lists a folder given the way the page writes it.
pub fn list_web(web: &str) -> std::io::Result<Listing> {
    #[cfg(windows)]
    if web == "/" {
        return Ok(Listing { dirs: drives(), files: Vec::new() });
    }
    let dir = from_web(web).ok_or_else(|| std::io::Error::other("Network folders cannot be listed."))?;
    list(&dir)
}

fn list(dir: &Path) -> std::io::Result<Listing> {
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if hidden(&name) {
            continue;
        }
        let path = e.path();
        if path.is_dir() {
            dirs.push(name);
        } else if is_markdown(&path) {
            files.push(name);
        }
    }
    // Searching from the home folder or above would make macOS ask for access to Photos,
    // Desktop and so on, and take long; everything is listed there.
    if !std::env::home_dir().is_some_and(|h| h.starts_with(dir)) {
        let deadline = Instant::now() + SEARCH_TIME;
        dirs.retain(|d| !SKIP.contains(&d.as_str()) && leads_to_markdown(&dir.join(d), deadline) != Some(false));
    }
    Ok(Listing { dirs, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_markdown_and_folders_leading_to_it() {
        let t = std::env::temp_dir().join(format!("mdv-browse-{}", std::process::id()));
        for d in ["deep/a/b", "empty/x", "node/node_modules", ".git"] {
            std::fs::create_dir_all(t.join(d)).unwrap();
        }
        for f in ["n.md", "x.txt", "deep/a/b/ü.md", "node/node_modules/r.md", ".git/h.md", ".h.md"] {
            std::fs::write(t.join(f), "").unwrap();
        }
        let l = list(&t).unwrap();
        assert_eq!((l.files, l.dirs), (vec!["n.md".to_string()], vec!["deep".to_string()]));
        // Out of time: unknown, so it would be listed.
        assert_eq!(leads_to_markdown(&t.join("empty"), Instant::now()), None);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
