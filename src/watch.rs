//! Refreshes files that are on screen but not open in Neovim when they change on disk.

use crate::state::State;
use notify::{RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub async fn run(state: Arc<State>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let watcher = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
        if ev.is_ok_and(|e| !e.kind.is_access()) {
            let _ = tx.send(());
        }
    });
    let mut watcher = match watcher {
        Ok(w) => w,
        Err(e) => return crate::log!("mdv: file watching is off: {e}"),
    };
    // Folders rather than files: editors save by renaming a new file into place.
    let mut watched: HashSet<PathBuf> = HashSet::new();
    loop {
        tokio::select! {
            _ = state.shown_changed.notified() => {
                // Navigation closes one tab socket and opens another; let that settle.
                tokio::time::sleep(Duration::from_millis(100)).await;
                let want: HashSet<PathBuf> = state.shown().1.iter()
                    .filter_map(|p| p.parent().map(PathBuf::from)).collect();
                for gone in watched.difference(&want) {
                    let _ = watcher.unwatch(gone);
                }
                for new in want.difference(&watched) {
                    if let Err(e) = watcher.watch(new, RecursiveMode::NonRecursive) {
                        crate::log!("mdv: cannot watch {}: {e}", new.display());
                    }
                }
                watched = want;
            }
            Some(()) = rx.recv() => {
                tokio::time::sleep(Duration::from_millis(20)).await;
                while rx.try_recv().is_ok() {}
                for path in state.shown().0 {
                    state.refresh(&path);
                }
            }
        }
    }
}
