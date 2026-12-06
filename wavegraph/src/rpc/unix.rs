//! Unix-domain RPC transports.

use super::Rpc;
use std::{
    fs, io,
    os::{
        fd::OwnedFd,
        unix::{
            fs::{MetadataExt as _, PermissionsExt as _},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
};
use tokio::net::{UnixListener, UnixStream as TokioUnixStream};

impl Rpc {
    /// Take ownership of a connected Unix stream socket, such as one end of a socketpair.
    ///
    /// The socket is switched to nonblocking mode and registered with the Tokio runtime
    /// polling this future. This mode also applies to any duplicates of the descriptor.
    /// Dropping the future closes the owned descriptor.
    ///
    /// # Example
    ///
    /// Attach one end of a socketpair to a [`Host`](crate::Host) and use the
    /// peer to stop the sequencer. Closing the peer lets the connection task
    /// finish while the host continues to run.
    ///
    /// ```
    /// use std::{io::Write, os::unix::net::UnixStream};
    /// use wavegraph::{Host, OutputMode, RACK_3389};
    ///
    /// # fn main() -> std::io::Result<()> {
    /// let host = Host::start(RACK_3389, 122, OutputMode::Headless)?;
    /// let (socket, mut peer) = UnixStream::pair()?;
    /// let rpc = host.control().rpc()?;
    /// let connection = host.runtime().spawn(async move { rpc.serve_unix_fd(socket.into()).await });
    ///
    /// peer.write_all(&[1, 0xfc])?; // length followed by MIDI Stop
    /// drop(peer);
    /// host.runtime().block_on(connection)??;
    /// host.shutdown()
    /// # }
    /// ```
    ///
    /// # Errors
    /// Reports socket setup and [`Rpc::serve`] errors.
    ///
    /// # Panics
    /// Polling requires a Tokio runtime with I/O enabled.
    pub async fn serve_unix_fd(&self, fd: OwnedFd) -> io::Result<()> {
        self.serve(Self::unix_stream(fd)?).await
    }

    pub(crate) fn unix_stream(fd: OwnedFd) -> io::Result<TokioUnixStream> {
        let stream = UnixStream::from(fd);
        stream.set_nonblocking(true)?;
        TokioUnixStream::from_std(stream)
    }
}

/// A per-user Unix-domain listener for the `wr` client.
#[derive(Debug)]
pub struct UnixServer {
    listener: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    rpc: Rpc,
}

impl UnixServer {
    /// Bind a mode-0600 socket at `path`, leaving any existing entry untouched.
    ///
    /// # Errors
    /// Reports socket binding, metadata, or permission errors.
    ///
    /// # Panics
    /// Binding requires a Tokio runtime with I/O enabled.
    pub fn bind(path: &Path, rpc: Rpc) -> io::Result<Self> {
        let listener = UnixListener::bind(path)
            .map_err(|e| io::Error::new(e.kind(), format!("bind {}: {e}", path.display())))?;
        let metadata = fs::symlink_metadata(path)?;
        let server = Self {
            listener,
            path: path.into(),
            identity: (metadata.dev(), metadata.ino()),
            rpc,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(server)
    }

    /// Serve up to 32 clients concurrently. Dropping the server removes its socket path.
    ///
    /// # Errors
    /// Reports accept errors and client task panics.
    pub async fn run(self) -> io::Result<()> {
        self.rpc.listen(|| self.listener.accept()).await
    }
}

impl Drop for UnixServer {
    fn drop(&mut self) {
        // Preserve a replacement listener if the path was renamed or unlinked.
        if fs::symlink_metadata(&self.path).is_ok_and(|m| self.identity == (m.dev(), m.ino())) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
