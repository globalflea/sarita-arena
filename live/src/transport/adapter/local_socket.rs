// Copyright (c) 2026 the Sarita project authors

//! A local adapter's Unix domain socket (Unix only): a private folder (mode 0700) for it, a bounded wait for the
//! socket file, and a gRPC channel over it.

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;
use tokio::time::Instant;
use tonic::transport::{Channel, Uri};

use super::connect::{RETRY, describe, ended, endpoint, refused};
use crate::interrupts::InterruptHandle;
use crate::process::UutProcess;

/// A folder only the user can enter, removed when dropped (and if Arena is interrupted).
#[derive(Debug)]
pub(crate) struct PrivateDir(pub(super) PathBuf, Option<InterruptHandle>);

impl PrivateDir {
    pub(super) fn create(interrupts: Option<InterruptHandle>) -> std::io::Result<PrivateDir> {
        use std::hash::{BuildHasher, Hasher};
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let name = format!("arena-{}-{:08x}", std::process::id(), random & 0xffff_ffff);
        // A socket path is limited to about 100 bytes: fall back to /tmp when the temporary folder is deep.
        let mut base = std::env::temp_dir();
        if base.as_os_str().len() > 60 {
            base = PathBuf::from("/tmp");
        }
        let path = base.join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        if let Some(interrupts) = &interrupts {
            interrupts.register_folder(path.clone());
        }
        Ok(PrivateDir(path, interrupts))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        if let Some(interrupts) = &self.1 {
            interrupts.unregister_folder(self.0.clone());
        }
    }
}

pub(super) async fn wait_for_socket(
    process: &UutProcess,
    socket: &Path,
    deadline: Instant,
) -> Result<(), String> {
    loop {
        if socket.exists() {
            return Ok(());
        }
        if let Some(ended) = ended(process, "creating its socket") {
            return Err(ended);
        }
        if Instant::now() >= deadline {
            return Err("its socket did not appear in time (startTimeout)".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A gRPC channel over the socket at `socket`. The socket's file appears when the adapter binds it, a moment before
/// it listens: a refused connection is tried again every 20 ms until the start limit (on a busy machine that moment
/// can be long enough to be met).
pub(super) async fn unix_channel(socket: PathBuf, deadline: Instant) -> Result<Channel, String> {
    loop {
        let path = socket.clone();
        let connector = tower::service_fn(move |_: Uri| {
            let path = path.clone();
            async move { UnixStream::connect(path).await.map(TokioIo::new) }
        });
        // The authority is not used: the connector always opens the socket.
        let endpoint = endpoint("http://adapter.local")?;
        let connect = endpoint.connect_with_connector(connector);
        match tokio::time::timeout_at(deadline, connect).await {
            Ok(Ok(channel)) => return Ok(channel),
            Ok(Err(e)) if refused(&e) && Instant::now() + RETRY < deadline => {
                tokio::time::sleep(RETRY).await;
            }
            Ok(Err(e)) => return Err(format!("cannot connect to its socket: {}", describe(&e))),
            Err(_) => return Err("cannot connect to its socket in time (startTimeout)".into()),
        }
    }
}

#[cfg(test)]
#[path = "connect_tests.rs"]
mod tests;
