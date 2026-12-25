//! Runs the real binary and talks to it the way Neovim and a browser tab do.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

#[cfg(unix)]
use tokio::net::UnixStream as Conn;
#[cfg(windows)]
use tokio::net::windows::named_pipe::NamedPipeClient as Conn;

/// Address of the editor side. Short, as unix socket names are limited to about 100 bytes.
fn address(port: u16) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\mdv-test-{port}"))
    } else {
        std::env::temp_dir().join(format!("mdv-test-{port}.sock"))
    }
}

async fn connect(port: u16) -> std::io::Result<Conn> {
    #[cfg(unix)]
    return Conn::connect(address(port)).await;
    // Between two clients the pipe is busy for a moment. Clients are meant to try again then,
    // as Neovim does.
    #[cfg(windows)]
    for attempt in 0.. {
        const ERROR_PIPE_BUSY: i32 = 231;
        match tokio::net::windows::named_pipe::ClientOptions::new().open(address(port)) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt < 200 => {
                tokio::time::sleep(Duration::from_millis(10)).await
            }
            result => return result,
        }
    }
    #[cfg(windows)]
    unreachable!()
}

/// A path the way it looks in URLs.
fn web(p: &Path) -> String {
    let p = p.to_str().unwrap();
    if cfg!(windows) { format!("/{}", p.replace('\\', "/")) } else { p.to_string() }
}

struct Daemon {
    child: std::process::Child,
    dir: PathBuf,
    port: u16,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Daemon {
    async fn start(name: &str) -> Daemon {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let dir = match dir.to_str().unwrap().strip_prefix(r"\\?\") {
            Some(plain) => PathBuf::from(plain),
            None => dir,
        };
        let child = std::process::Command::new(env!("CARGO_BIN_EXE_mdv"))
            .args(["serve", "--port", &port.to_string(), "--socket"])
            .arg(address(port))
            // Programs that take the URL and do nothing; cmd ends when it finds no input.
            .env("MDV_OPEN_CMD", if cfg!(windows) { "cmd" } else { "true" })
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..500 {
            if connect(port).await.is_ok() {
                return Daemon { child, dir, port };
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("daemon did not start");
    }

    async fn editor(&self) -> BufReader<Conn> {
        BufReader::new(connect(self.port).await.unwrap())
    }

    async fn get(&self, path: &str, host: Option<&str>) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        let own = format!("127.0.0.1:{}", self.port);
        let host = host.unwrap_or(&own);
        let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }
}

async fn send(e: &mut BufReader<Conn>, m: Value) {
    e.get_mut().write_all(format!("{m}\n").as_bytes()).await.unwrap();
}

async fn reply(e: &mut BufReader<Conn>) -> Value {
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(5), e.read_line(&mut line)).await.unwrap().unwrap();
    serde_json::from_str(&line).unwrap()
}

#[tokio::test]
async fn edits_reach_the_tab_as_patches() {
    let d = Daemon::start("patches").await;
    let file = d.dir.join("a.md");
    std::fs::write(&file, "# Disk\n\nsame\n").unwrap();
    let other = d.dir.join("b.md");
    std::fs::write(&other, "# Other\n").unwrap();
    let url = format!("/view{}", web(&file));

    let mut nvim = d.editor().await;
    let macros = json!({"\\R": "\\mathbb{R}", "bad": 1});
    send(&mut nvim, json!({"t": "hello", "theme": "dark", "macros": macros})).await;
    assert_eq!(reply(&mut nvim).await, json!({"t": "hello"}));
    let open = |p: &Path, text: &str| json!({"t": "open", "path": p, "text": text, "cwd": d.dir, "reuse": true});
    send(&mut nvim, open(&file, "# Buffer\n\nsame\n")).await;
    assert_eq!(reply(&mut nvim).await, json!({"t": "ok", "how": "opened"}));
    let page = d.get(&url, None).await;
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Buffer") && !page.contains("Disk"));
    assert!(page.contains(r#"data-default-theme="dark" data-macros="{&quot;\\R&quot;:&quot;\\mathbb{R}&quot;}""#), "settings reach the page");

    let mut req = format!("ws://127.0.0.1:{}/_/ws?path={}", d.port, web(&file)).into_client_request().unwrap();
    req.headers_mut().insert("origin", format!("http://127.0.0.1:{}", d.port).parse().unwrap());
    let (mut tab, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let mut next = async |out: Option<Value>| -> Value {
        if let Some(m) = out {
            tab.send(Message::text(m.to_string())).await.unwrap();
        }
        let m = tokio::time::timeout(Duration::from_secs(5), tab.next()).await.unwrap().unwrap().unwrap();
        serde_json::from_str(m.to_text().unwrap()).unwrap()
    };
    let first = next(Some(json!({"t": "hello", "blocks": []}))).await;
    assert_eq!(first["html"].as_object().unwrap().len(), 2);

    send(&mut nvim, json!({"t": "update", "path": file, "text": "# Buffer\n\nnew\n\nsame\n"})).await;
    let patch = next(None).await;
    assert_eq!(patch["order"].as_array().unwrap().len(), 3);
    assert_eq!(patch["html"].as_object().unwrap().len(), 1, "only the new block is sent");
    assert_eq!(patch["order"][2][0], first["order"][1][0]);

    // The connected tab is reused for another file.
    send(&mut nvim, open(&other, "# Other\n")).await;
    assert_eq!(reply(&mut nvim).await["how"], "reused");
    assert_eq!(next(None).await, json!({"t": "navigate", "url": format!("/view{}", web(&other))}));

    // Neovim gone: back to what is on disk.
    drop(nvim);
    assert!(next(None).await["html"].to_string().contains("Disk"));
}

#[tokio::test]
async fn only_local_pages_may_connect() {
    let d = Daemon::start("guard").await;
    let file = d.dir.join("a.md");
    std::fs::write(&file, "<script>1</script>\n").unwrap();
    let url = format!("/view{}", web(&file));
    assert!(d.get(&url, Some("evil.example")).await.starts_with("HTTP/1.1 403"));
    let page = d.get(&url, None).await;
    let csp = page.lines().find(|l| l.starts_with("content-security-policy")).unwrap();
    let scripts = csp.split("script-src").nth(1).unwrap().split(';').next().unwrap();
    assert!(scripts.split_whitespace().all(|s| s.ends_with("/_/assets/")), "{scripts}");

    let mut req = format!("ws://127.0.0.1:{}/_/ws?path=/x", d.port).into_client_request().unwrap();
    req.headers_mut().insert("origin", "http://evil.example".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());
}

#[tokio::test]
async fn serves_other_files_and_reports_missing_ones() {
    let d = Daemon::start("files").await;
    std::fs::write(d.dir.join("x.lua"), "return 1\n").unwrap();
    std::fs::write(d.dir.join("p.html"), "<p>hi").unwrap();
    let at = |n: &str| format!("/view{}/{n}", web(&d.dir));
    assert!(d.get(&at("x.lua"), None).await.contains("text/plain"));
    assert!(d.get(&at("p.html"), None).await.contains("content-security-policy: sandbox"));
    let missing = d.get(&at("no.md"), None).await;
    assert!(missing.starts_with("HTTP/1.1 404") && missing.contains("File not found"));

    let ls = |p: String| format!("/_/ls?path={p}");
    std::fs::write(d.dir.join("n.md"), "").unwrap();
    assert!(d.get(&ls(web(&d.dir)), None).await.contains(r#""files":["n.md"]"#));
    if cfg!(windows) {
        assert!(d.get(&ls("/".into()), None).await.contains(r#""C:""#), "drives are listed");
        assert!(d.get(&ls("//host.invalid/s".into()), None).await.starts_with("HTTP/1.1 404"));
        assert!(d.get("/view//host.invalid/s/x.md", None).await.starts_with("HTTP/1.1 404"));
    }
}

#[test]
fn refuses_a_port_in_use_on_all_addresses() {
    let other = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mdv"))
        .args(["serve", "--port", &port.to_string(), "--socket"])
        .arg(address(port))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already in use"));
}
