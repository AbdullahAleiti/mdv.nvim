//! HTTP and WebSocket side, for the browser.

use crate::highlight::escape;
use crate::links::{decode, is_markdown, view_url};
use crate::paths::{canonical, from_web, to_web};
use crate::state::State;
use axum::Router;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, Request, State as Ax};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{any, get};
use rust_embed::RustEmbed;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;
use tower_http::services::ServeFile;

#[derive(RustEmbed)]
#[folder = "web/"]
struct Assets;

/// Changes whenever any asset does, so assets can be cached forever.
pub fn asset_version() -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    let mut names: Vec<_> = Assets::iter().collect();
    names.sort();
    for name in names {
        name.hash(&mut h);
        Assets::get(&name).map(|f| f.metadata.sha256_hash()).hash(&mut h);
    }
    format!("{:x}", h.finish())
}

pub fn router(state: Arc<State>) -> Router {
    Router::new()
        .route("/view/{*path}", get(view))
        .route("/_/assets/{version}/{*file}", get(asset))
        .route("/_/ws", any(ws))
        .route("/_/ls", get(ls))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Only answers requests addressed to this server by its local name. Without this, a web
/// page could point its own domain at 127.0.0.1 and read local files through us.
async fn guard(Ax(state): Ax<Arc<State>>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let (a, b) = (format!("127.0.0.1:{}", state.port), format!("localhost:{}", state.port));
    if host != a && host != b {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    res
}

async fn asset(axum::extract::Path((_, file)): axum::extract::Path<(String, String)>) -> Response {
    let Some(f) = Assets::get(&file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = mime_guess::from_path(&file).first_or_octet_stream();
    (
        [
            (header::CONTENT_TYPE, mime.as_ref().to_string()),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable".into()),
        ],
        f.data,
    )
        .into_response()
}

/// Scripts may only come from our own assets: raw HTML in a document can style and
/// embed, but not run code that could read other local files.
fn csp(state: &State) -> HeaderValue {
    let p = state.port;
    let s = format!(
        "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'; \
         script-src http://127.0.0.1:{p}/_/assets/ http://localhost:{p}/_/assets/; \
         connect-src ws://127.0.0.1:{p} ws://localhost:{p} \
         http://127.0.0.1:{p}/_/ls http://localhost:{p}/_/ls; \
         style-src 'self' 'unsafe-inline'; font-src 'self'; \
         img-src * data: blob:; media-src * data: blob:; frame-src *"
    );
    HeaderValue::from_str(&s).expect("ascii")
}

/// The folders of `path` as buttons that open the file browser there.
fn crumbs(path: &Path) -> String {
    let home = std::env::home_dir();
    let mut parts = Vec::new();
    for dir in path.ancestors().skip(1) {
        let is_home = home.as_deref() == Some(dir);
        let web = to_web(dir);
        let name = if is_home { "~" } else { web.rsplit('/').next().unwrap_or("") };
        parts.push(format!(
            "<button class=\"crumb\" data-dir=\"{}\">{}/</button>",
            escape(&web),
            escape(name)
        ));
        if is_home {
            break;
        }
    }
    parts.reverse();
    parts.concat()
}

fn page(state: &State, status: StatusCode, path: &Path, title: &str, body: &str) -> Response {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let template = Assets::get("page.html").expect("embedded");
    let template = String::from_utf8_lossy(&template.data);
    // Substituted in one pass, so document text containing "{{…}}" is never expanded.
    let mut out = String::with_capacity(template.len() + body.len() + 256);
    let mut rest: &str = &template;
    while let Some((before, after)) = rest.split_once("{{") {
        let (key, tail) = after.split_once("}}").unwrap_or((after, ""));
        out.push_str(before);
        match key {
            "assets" => out.push_str(&format!("/_/assets/{}", state.asset_version)),
            "theme" => out.push_str(state.theme().as_deref().unwrap_or("")),
            "macros" => out.push_str(&escape(&state.macros())),
            "path" => out.push_str(&escape(&to_web(path))),
            "native" => out.push_str(&escape(&path.to_string_lossy())),
            "title" => out.push_str(&escape(title)),
            "name" => out.push_str(&escape(&name)),
            "crumbs" => out.push_str(&crumbs(path)),
            "body" => out.push_str(body),
            _ => {}
        }
        rest = tail;
    }
    out.push_str(rest);
    let mut res = (status, Html(out)).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, csp(state));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

async fn view(Ax(state): Ax<Arc<State>>, req: Request) -> Response {
    let raw = req.uri().path().strip_prefix("/view").unwrap_or("/");
    let web = decode(raw);
    let Some(shown) = from_web(&web) else {
        return missing(&state, Path::new(&web), "File not found");
    };
    let path = canonical(&shown);
    if is_markdown(&path) && !path.is_dir() {
        if let Some(doc) = state.render(&path, &shown) {
            let mut body = String::new();
            for b in &doc.blocks {
                body.push_str(&format!(
                    "<div class=\"b\" data-id=\"{}\" data-line=\"{}\">{}</div>\n",
                    b.id, b.line, b.html
                ));
            }
            let name = shown.file_name().map(|n| n.to_string_lossy().into_owned());
            let title = doc.title.or(name).unwrap_or_default();
            return page(&state, StatusCode::OK, &shown, &title, &body);
        }
    } else if path.is_file() {
        return raw_file(&path, req).await;
    }
    let what = if path.is_dir() { "This link points to a folder" } else { "File not found" };
    missing(&state, &shown, what)
}

fn missing(state: &State, shown: &Path, what: &str) -> Response {
    let body = format!(
        "<div class=\"missing\"><h1>{what}</h1><p><code>{}</code></p>\
         <p><button class=\"btn\" data-back>← Go back</button></p></div>",
        escape(&shown.to_string_lossy())
    );
    page(state, StatusCode::NOT_FOUND, shown, what, &body)
}

async fn raw_file(path: &Path, req: Request) -> Response {
    let mut res = match ServeFile::new(path).oneshot(req).await {
        Ok(r) => r.map(Body::new),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let essence = mime.essence_str();
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    let active = ["text/html", "application/xhtml+xml", "image/svg+xml", "text/xml", "application/xml"];
    if active.contains(&essence) {
        // Opened as a page it gets an origin of its own, cut off from other local files.
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox allow-scripts allow-popups"),
        );
        return res;
    }
    let native = matches!(mime.type_().as_str(), "image" | "audio" | "video" | "font")
        || ["application/pdf", "text/css", "text/javascript", "application/json"].contains(&essence);
    if !native && looks_like_text(path).await {
        // Show source files instead of downloading them.
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    }
    res
}

async fn looks_like_text(path: &Path) -> bool {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let Ok(f) = tokio::fs::File::open(path).await else { return false };
    if f.take(8192).read_to_end(&mut buf).await.is_err() || buf.contains(&0) {
        return false;
    }
    match std::str::from_utf8(&buf) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(), // cut in the middle of a character
    }
}

async fn ls(Query(q): Query<PathQuery>) -> Response {
    match tokio::task::spawn_blocking(move || crate::browse::list_web(&q.path)).await {
        Ok(Ok(listing)) => {
            ([(header::CACHE_CONTROL, "no-store")], axum::Json(listing)).into_response()
        }
        Ok(Err(e)) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct PathQuery {
    path: String,
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum TabMsg {
    Hello { blocks: Vec<(String, usize)> },
    Active,
}

async fn ws(
    Ax(state): Ax<Arc<State>>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
    up: WebSocketUpgrade,
) -> Response {
    let get = |n| headers.get(n).and_then(|v: &HeaderValue| v.to_str().ok()).unwrap_or("");
    // Browsers let any site open a WebSocket to us; only our own pages may.
    if get(header::ORIGIN) != format!("http://{}", get(header::HOST)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(path) = from_web(&q.path) else { return StatusCode::NOT_FOUND.into_response() };
    let ua = get(header::USER_AGENT).to_string();
    up.max_message_size(64 << 20).on_upgrade(move |socket| tab(state, socket, path, ua))
}

async fn tab(state: Arc<State>, mut socket: WebSocket, shown: PathBuf, user_agent: String) {
    let (id, mut rx) = state.add_tab(canonical(&shown), view_url(&shown), user_agent);
    loop {
        tokio::select! {
            Some(msg) = rx.recv() => {
                if socket.send(Message::Text(msg.into())).await.is_err() {
                    break;
                }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(t))) => match serde_json::from_str(&t) {
                    Ok(TabMsg::Hello { blocks }) => state.tab_hello(id, blocks),
                    Ok(TabMsg::Active) => state.tab_active(id),
                    Err(e) => crate::log!("mdv: bad tab message: {e}"),
                },
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
    state.remove_tab(id);
}
