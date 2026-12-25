//! Where Neovim connects: a unix socket, or a named pipe on Windows.

use std::io;
use std::path::Path;

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use tokio::net::{UnixListener, UnixStream};

    pub struct Listener(UnixListener);

    /// Binds the socket, replacing a leftover file. Only called while holding the TCP port,
    /// so no other daemon can be using it.
    pub fn bind(path: &Path) -> io::Result<Listener> {
        if let Some(dir) = path.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        cleanup(path);
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener(listener))
    }

    pub fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<UnixStream> {
            Ok(self.0.accept().await?.0)
        }
    }

    pub async fn terminated() {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut s) => drop(s.recv().await),
            Err(_) => std::future::pending().await,
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::OsString;
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    pub struct Listener {
        name: OsString,
        /// The instance the next client gets. There is always one, or clients would find
        /// no pipe and take the server for dead.
        next: NamedPipeServer,
    }

    /// By default only this user can write to the pipe, and only from this computer.
    pub fn bind(path: &Path) -> io::Result<Listener> {
        let name = path.as_os_str().to_owned();
        let next = ServerOptions::new().first_pipe_instance(true).create(&name)?;
        Ok(Listener { name, next })
    }

    /// Pipes disappear with the process.
    pub fn cleanup(_: &Path) {}

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
            loop {
                let connected = self.next.connect().await;
                let fresh = ServerOptions::new().create(&self.name)?;
                let client = std::mem::replace(&mut self.next, fresh);
                // An error means that the client is gone already; wait for another.
                if connected.is_ok() {
                    return Ok(client);
                }
            }
        }
    }

    pub async fn terminated() {
        std::future::pending().await
    }
}

pub use imp::{Listener, bind, cleanup, terminated};
