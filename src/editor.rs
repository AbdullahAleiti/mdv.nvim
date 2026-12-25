//! The Neovim side: newline-delimited JSON over a unix socket or named pipe.

use crate::ipc::Listener;
use crate::open;
use crate::paths::{canonical, is_network};
use crate::state::State;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Msg {
    Hello { theme: Option<String>, macros: Option<serde_json::Value> },
    Open { path: PathBuf, text: String, cwd: Option<PathBuf>, reuse: bool, browser: Option<String> },
    Update { path: PathBuf, text: String, cwd: Option<PathBuf> },
    Close { path: PathBuf },
    Cursor { path: PathBuf, line: usize },
    Stop,
}

fn exe_mtime() -> Option<SystemTime> {
    std::env::current_exe().ok()?.metadata().ok()?.modified().ok()
}

pub async fn run(state: Arc<State>, mut listener: Listener, quit: Arc<Notify>) {
    let started_as = exe_mtime();
    while let Ok(stream) = listener.accept().await {
        let (state, quit) = (state.clone(), quit.clone());
        tokio::spawn(async move {
            let conn = state.next_id();
            state.editor_connected();
            if let Err(e) = serve(&state, stream, conn, started_as, &quit).await {
                crate::log!("mdv: editor connection: {e}");
            }
            state.editor_gone(conn);
        });
    }
}

async fn serve(
    state: &Arc<State>,
    stream: impl AsyncRead + AsyncWrite,
    conn: u64,
    started_as: Option<SystemTime>,
    quit: &Notify,
) -> std::io::Result<()> {
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    while let Some(line) = lines.next_line().await? {
        let reply = match serde_json::from_str::<Msg>(&line) {
            Err(e) => Some(json!({ "t": "error", "message": format!("bad message: {e}") })),
            Ok(Msg::Hello { theme, macros }) => {
                // Rebuilt since this daemon started: step aside for the new binary.
                let stale = exe_mtime() != started_as;
                if !stale {
                    state.set_theme(theme.filter(|t| t == "light" || t == "dark"));
                    state.set_macros(macros);
                }
                let reply = json!({ "t": if stale { "stale" } else { "hello" } });
                write.write_all(format!("{reply}\n").as_bytes()).await?;
                if stale {
                    quit.notify_one();
                }
                None
            }
            Ok(Msg::Open { path, .. }) if is_network(&path) => Some(json!({
                "t": "error",
                "message": "network paths are not supported; map the folder to a drive letter",
            })),
            Ok(Msg::Open { path, text, cwd, reuse, browser }) => {
                let path = canonical(&path);
                state.set_buffer(conn, &path, text, cwd);
                Some(match open::show(state, &path, reuse, browser).await {
                    Ok(how) => json!({ "t": "ok", "how": how }),
                    Err(message) => json!({ "t": "error", "message": message }),
                })
            }
            Ok(Msg::Update { path, text, cwd }) => {
                state.set_buffer(conn, &canonical(&path), text, cwd);
                None
            }
            Ok(Msg::Close { path }) => {
                state.close_buffer(conn, &canonical(&path));
                None
            }
            Ok(Msg::Cursor { path, line }) => {
                state.scroll_to(&canonical(&path), line);
                None
            }
            Ok(Msg::Stop) => {
                quit.notify_one();
                None
            }
        };
        if let Some(reply) = reply {
            write.write_all(format!("{reply}\n").as_bytes()).await?;
        }
    }
    Ok(())
}
