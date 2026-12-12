//! Use the public library API from an ordinary thread, like a UI or an FFI caller.
#![cfg(unix)]

use core::time::Duration;
use std::{
    io::{self, Read as _},
    os::unix::net::UnixStream,
    thread,
    time::Instant,
};
use wavegraph::{Host, MidiCommand, OutputMode};
use wavegraph_remote::{Client, UnixTransport};

#[test]
fn host_owns_socketpair_endpoint_until_shutdown() -> io::Result<()> {
    let host = Host::start(
        "node kick tr808 instance=tr808.1 ch=3\noutput left tr808.1.out\noutput right kick.out",
        122,
        OutputMode::Headless,
    )?;
    let rpc = host.control().rpc()?;
    let (server, mut peer) = UnixStream::pair()?;
    let timeout = Duration::from_secs(5);
    peer.set_read_timeout(Some(timeout))?;
    peer.set_write_timeout(Some(timeout))?;
    let _connection = host
        .runtime()
        .spawn(async move { rpc.serve_unix_fd(server.into()).await });
    let mut client = Client::new(UnixTransport::from(peer.try_clone()?));
    client.send(MidiCommand::Stop)?;

    // The first audio block can be accepted before or after the first query.
    let start = Instant::now();
    let graph = loop {
        match client.graph(timeout.saturating_sub(start.elapsed())) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(1));
            }
            result => break result?,
        }
    };
    assert_eq!(graph, *host.control().graph());
    assert!(graph.node("kick").is_some());
    assert!(graph.node("tr808.1").is_none());

    host.shutdown()?;
    assert_eq!(peer.read(&mut [0])?, 0);
    Ok(())
}
