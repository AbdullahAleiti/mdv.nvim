//! Shared state: what Neovim is editing, what tabs are showing, and how they stay in sync.

use crate::highlight::Highlighter;
use crate::render::{Rendered, render};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{Notify, mpsc};

/// Text of a buffer, which takes precedence over the file on disk.
struct Buffer {
    conn: u64,
    text: Arc<String>,
}

pub struct Tab {
    pub path: PathBuf,
    /// URL path the tab is on.
    pub url: String,
    pub user_agent: String,
    pub active: Instant,
    tx: mpsc::UnboundedSender<String>,
    /// Blocks the tab currently shows; `None` until it has told us.
    known: Option<Vec<(String, usize)>>,
}

#[derive(Default)]
struct Inner {
    buffers: HashMap<PathBuf, Buffer>,
    cwds: HashMap<PathBuf, PathBuf>,
    last_cwd: Option<PathBuf>,
    theme: Option<String>,
    /// KaTeX macros from the editor's settings, as a JSON object of strings.
    macros: String,
    tabs: HashMap<u64, Tab>,
    editors: usize,
    idle_since: Option<Instant>,
}

pub struct State {
    pub port: u16,
    pub asset_version: String,
    inner: Mutex<Inner>,
    /// Serialises "render, then send", so an older render never overtakes a newer one.
    sync: Mutex<()>,
    hl: Highlighter,
    ids: AtomicU64,
    /// Signalled when the set of shown files changes.
    pub shown_changed: Notify,
}

/// One spelling per file, so symlinks and Unicode forms map to the same document.
pub fn canonical(p: &Path) -> PathBuf {
    if let Ok(c) = p.canonicalize() {
        return c;
    }
    // Not on disk yet (a new buffer): resolve its folder at least.
    match (p.parent().and_then(|d| d.canonicalize().ok()), p.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => p.to_path_buf(),
    }
}

impl State {
    pub fn new(port: u16, asset_version: String) -> Arc<Self> {
        Arc::new(State {
            port,
            asset_version,
            inner: Mutex::new(Inner { idle_since: Some(Instant::now()), ..Default::default() }),
            sync: Mutex::new(()),
            hl: Highlighter::default(),
            ids: AtomicU64::new(1),
            shown_changed: Notify::new(),
        })
    }

    pub fn next_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }

    pub fn theme(&self) -> Option<String> {
        self.inner.lock().unwrap().theme.clone()
    }

    pub fn set_theme(&self, theme: Option<String>) {
        self.inner.lock().unwrap().theme = theme;
    }

    pub fn macros(&self) -> String {
        self.inner.lock().unwrap().macros.clone()
    }

    /// Keeps only `"\name": "expansion"` pairs; anything else is dropped.
    pub fn set_macros(&self, macros: Option<serde_json::Value>) {
        let clean: serde_json::Map<String, serde_json::Value> = match macros {
            Some(serde_json::Value::Object(m)) => m.into_iter().filter(|(_, v)| v.is_string()).collect(),
            _ => Default::default(),
        };
        self.inner.lock().unwrap().macros = serde_json::Value::Object(clean).to_string();
    }

    /// Renders `path` from the Neovim buffer if there is one, else from disk.
    /// `shown_as` is the path in the URL; relative links resolve against its folder.
    pub fn render(&self, path: &Path, shown_as: &Path) -> Option<Rendered> {
        let (text, cwd) = {
            let g = self.inner.lock().unwrap();
            (
                g.buffers.get(path).map(|b| b.text.clone()),
                g.cwds.get(path).or(g.last_cwd.as_ref()).cloned(),
            )
        };
        let text = match text {
            Some(t) => t,
            None => Arc::new(String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned()),
        };
        let dir = shown_as.parent().unwrap_or(Path::new("/"));
        Some(render(&text, dir, cwd.as_deref(), &self.hl))
    }

    /// Re-renders `path` and sends every tab showing it just the blocks it lacks.
    pub fn refresh(&self, path: &Path) {
        let _order = self.sync.lock().unwrap();
        if !self.inner.lock().unwrap().tabs.values().any(|t| t.path == path) {
            return;
        }
        let Some(doc) = self.render(path, path) else { return };
        let now: Vec<(String, usize)> =
            doc.blocks.iter().map(|b| (b.id.clone(), b.line)).collect();
        let mut g = self.inner.lock().unwrap();
        for tab in g.tabs.values_mut().filter(|t| t.path == path) {
            let Some(known) = &tab.known else { continue };
            if *known == now {
                continue;
            }
            let have: HashSet<&str> = known.iter().map(|(id, _)| id.as_str()).collect();
            let new: HashMap<&str, &str> = doc
                .blocks
                .iter()
                .filter(|b| !have.contains(b.id.as_str()))
                .map(|b| (b.id.as_str(), b.html.as_str()))
                .collect();
            let msg = json!({ "t": "patch", "order": now, "html": new, "title": doc.title });
            let _ = tab.tx.send(msg.to_string());
            tab.known = Some(now.clone());
        }
    }

    // ---- Neovim ----

    pub fn editor_connected(&self) {
        let mut g = self.inner.lock().unwrap();
        g.editors += 1;
        g.idle_since = None;
    }

    /// Drops the buffers of a Neovim that went away; its files are shown from disk again.
    pub fn editor_gone(&self, conn: u64) {
        let mut dropped = Vec::new();
        {
            let mut g = self.inner.lock().unwrap();
            g.editors -= 1;
            g.buffers.retain(|p, b| {
                let keep = b.conn != conn;
                if !keep {
                    dropped.push(p.clone());
                }
                keep
            });
            g.touch_idle();
        }
        for p in dropped {
            self.refresh(&p);
        }
    }

    pub fn set_buffer(&self, conn: u64, path: &Path, text: String, cwd: Option<PathBuf>) {
        {
            let mut g = self.inner.lock().unwrap();
            g.buffers.insert(path.to_path_buf(), Buffer { conn, text: Arc::new(text) });
            if let Some(cwd) = cwd {
                g.cwds.insert(path.to_path_buf(), cwd.clone());
                g.last_cwd = Some(cwd);
            }
        }
        self.refresh(path);
    }

    pub fn close_buffer(&self, conn: u64, path: &Path) {
        {
            let mut g = self.inner.lock().unwrap();
            if g.buffers.get(path).is_none_or(|b| b.conn != conn) {
                return;
            }
            g.buffers.remove(path);
        }
        self.refresh(path);
    }

    // ---- tabs ----

    pub fn add_tab(
        &self,
        path: PathBuf,
        url: String,
        user_agent: String,
    ) -> (u64, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = self.next_id();
        let mut g = self.inner.lock().unwrap();
        g.tabs.insert(id, Tab { path, url, user_agent, active: Instant::now(), tx, known: None });
        g.idle_since = None;
        drop(g);
        self.shown_changed.notify_one();
        (id, rx)
    }

    pub fn remove_tab(&self, id: u64) {
        let mut g = self.inner.lock().unwrap();
        g.tabs.remove(&id);
        g.touch_idle();
        drop(g);
        self.shown_changed.notify_one();
    }

    pub fn tab_active(&self, id: u64) {
        if let Some(t) = self.inner.lock().unwrap().tabs.get_mut(&id) {
            t.active = Instant::now();
        }
    }

    /// The tab reported what it shows; bring it up to date if that is stale.
    pub fn tab_hello(&self, id: u64, known: Vec<(String, usize)>) {
        let path = {
            let mut g = self.inner.lock().unwrap();
            let Some(t) = g.tabs.get_mut(&id) else { return };
            t.known = Some(known);
            t.path.clone()
        };
        self.refresh(&path);
    }

    /// Picks the tab to reuse (one already on `path`, else the last used one) and sends it
    /// there. Returns the tab's previous URL path and user agent.
    pub fn reuse_tab(&self, path: &Path, url: &str) -> Option<(String, String)> {
        let g = self.inner.lock().unwrap();
        let tab = g.tabs.values().max_by_key(|t| (t.path == path, t.active))?;
        if tab.path != path {
            tab.tx.send(json!({ "t": "navigate", "url": url }).to_string()).ok()?;
        }
        Some((tab.url.clone(), tab.user_agent.clone()))
    }

    pub fn scroll_to(&self, path: &Path, line: usize) {
        let g = self.inner.lock().unwrap();
        for t in g.tabs.values().filter(|t| t.path == path) {
            let _ = t.tx.send(json!({ "t": "scroll", "line": line }).to_string());
        }
    }

    /// Files on screen, split into (read from disk, all).
    pub fn shown(&self) -> (HashSet<PathBuf>, HashSet<PathBuf>) {
        let g = self.inner.lock().unwrap();
        let all: HashSet<PathBuf> = g.tabs.values().map(|t| t.path.clone()).collect();
        let disk = all.iter().filter(|p| !g.buffers.contains_key(*p)).cloned().collect();
        (disk, all)
    }

    pub fn idle_for(&self) -> Option<std::time::Duration> {
        self.inner.lock().unwrap().idle_since.map(|t| t.elapsed())
    }
}

impl Inner {
    fn touch_idle(&mut self) {
        if self.editors == 0 && self.tabs.is_empty() {
            self.idle_since = Some(Instant::now());
        }
    }
}
