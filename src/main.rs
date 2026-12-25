/// Like `eprintln!`, but survives stderr going away with the Neovim that started us.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

mod browse;
mod editor;
mod highlight;
mod ipc;
mod links;
mod open;
mod paths;
mod render;
mod server;
mod state;
mod watch;

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

const USAGE: &str = "usage: mdv serve --socket PATH [--port 8799] [--idle-timeout MINUTES]
       mdv --version";

struct Args {
    port: u16,
    socket: PathBuf,
    idle: Duration,
}

fn parse() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    match it.next().as_deref() {
        Some("serve") => {}
        Some("--version") => {
            println!("mdv {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        }
        _ => return Err(USAGE.into()),
    }
    let (mut port, mut socket, mut idle) = (8799, None, 30.0_f64);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or(format!("{flag} needs a value"))?;
        let bad = |_| format!("bad value for {flag}: {value}");
        match flag.as_str() {
            "--port" => port = value.parse().map_err(|e: std::num::ParseIntError| bad(e.to_string()))?,
            "--socket" => socket = Some(PathBuf::from(&value)),
            "--idle-timeout" => {
                idle = value.parse().map_err(|e: std::num::ParseFloatError| bad(e.to_string()))?
            }
            _ => return Err(format!("unknown option {flag}\n{USAGE}")),
        }
    }
    let idle = Duration::try_from_secs_f64(idle * 60.0).map_err(|e| e.to_string())?;
    Ok(Args { port, socket: socket.ok_or(USAGE)?, idle })
}

fn main() {
    let result = parse().and_then(|args| {
        tokio::runtime::Runtime::new().map_err(|e| e.to_string())?.block_on(serve(args))
    });
    if let Err(e) = result {
        eprintln!("mdv: {e}");
        std::process::exit(1);
    }
    // Skips waiting for open connections.
    std::process::exit(0);
}

async fn serve(args: Args) -> Result<(), String> {
    // macOS and Windows let us bind 127.0.0.1 over a server listening on all addresses, which would
    // hide that server, so ask first whether anything answers.
    // Windows retries a closed port for two seconds; a server that is there answers at once.
    let probe = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, args.port));
    if matches!(tokio::time::timeout(Duration::from_millis(100), probe).await, Ok(Ok(_))) {
        return Err(format!("port {} is already in use; set another `port`", args.port));
    }
    // Holding the port is also what makes this the only daemon.
    let tcp = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, args.port))
        .await
        .map_err(|e| format!("cannot listen on 127.0.0.1:{}: {e}", args.port))?;
    let editors = ipc::bind(&args.socket)
        .map_err(|e| format!("cannot create {}: {e}", args.socket.display()))?;
    std::thread::spawn(highlight::warm_up);

    let state = state::State::new(args.port, server::asset_version());
    let quit = Arc::new(Notify::new());
    tokio::spawn(editor::run(state.clone(), editors, quit.clone()));
    tokio::spawn(watch::run(state.clone()));

    let idle_state = state.clone();
    let idle = async move {
        loop {
            tokio::time::sleep(args.idle.min(Duration::from_secs(30))).await;
            if idle_state.idle_for().is_some_and(|d| d >= args.idle) {
                break;
            }
        }
    };
    let http = async { axum::serve(tcp, server::router(state)).await };
    tokio::pin!(http);
    tokio::select! {
        r = &mut http => r.map_err(|e| e.to_string())?,
        _ = idle => {}
        _ = quit.notified() => {}
        _ = ipc::terminated() => {}
        Ok(()) = tokio::signal::ctrl_c() => {}
    }
    // `http` still holds the port here, so this cannot be a successor's socket.
    ipc::cleanup(&args.socket);
    Ok(())
}
