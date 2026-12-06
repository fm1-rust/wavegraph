//! Embed the DSP worker in an application with or without an existing event loop.
use crate::{CompiledPatch, Graph, MidiCommand, Rpc, engine};
use alloc::sync::Arc;
use core::{future::Future, time::Duration};
use std::{io, sync::mpsc as std_mpsc, thread, time::Instant};
use tokio::{
    runtime::{Builder, Handle},
    sync::{Notify, mpsc, watch},
    time,
};
use wavegraph_audio::{Block, FRAMES};

/// Output that paces the sample clock.
///
/// The DSP worker renders blocks of 128 stereo Q23 frames at
/// [`SAMPLE_RATE`](crate::SAMPLE_RATE). Its PCM queue holds two blocks. When
/// the output stalls, the host keeps the pending block and the worker waits
/// once the queue fills. Sequencer events have sample offsets within a block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputMode {
    /// Follow the default playback device on macOS, 64-bit Linux or Windows.
    /// [`wavegraph-audio`](https://docs.rs/wavegraph-audio/) converts PCM
    /// to the device's sample rate and format.
    Device,
    /// Discard PCM blocks at playback speed using a Tokio timer. To validate
    /// a graph without running the sample clock, use [`crate::check`].
    Headless,
}

/// Cloneable control endpoint for one bound DSP graph.
///
/// Obtain a handle from [`Host::control`] or [`Session::control`]. Use
/// [`Self::graph`] to discover node aliases and their MIDI channels, then
/// [`Self::send`] to play a note, change a parameter, or control transport.
/// [`MidiCommand::Stop`] stops the sequencer. [`Self::request_shutdown`]
/// ends the session and releases its output.
#[derive(Clone, Debug)]
pub struct Control {
    pub(crate) graph: Arc<Graph>,
    pub(crate) commands: mpsc::Sender<MidiCommand>,
    pub(crate) accepted: watch::Receiver<Option<u64>>,
    pub(crate) shutdown: Arc<Notify>,
}

impl Control {
    /// Request graceful termination of this session, including audio and the DSP worker.
    pub fn request_shutdown(&self) {
        // There is one run_until waiter. Keep a permit for requests sent at startup.
        self.shutdown.notify_one();
    }

    /// The graph bound by the DSP worker, available before output starts.
    #[must_use]
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// Try to queue a performance command without waiting for the audio thread.
    ///
    /// The DSP applies queued commands at a render-block boundary. Channel
    /// messages reach every node assigned to that channel. [`MidiCommand::Play`]
    /// restarts the sequences at step one.
    ///
    /// # Errors
    /// Returns [`InvalidInput`](io::ErrorKind::InvalidInput) for invalid MIDI
    /// data, [`WouldBlock`](io::ErrorKind::WouldBlock) when the queue is full,
    /// or [`BrokenPipe`](io::ErrorKind::BrokenPipe) after the session ends.
    pub fn send(&self, command: MidiCommand) -> io::Result<()> {
        let valid = match command {
            MidiCommand::NoteOn { note, velocity, .. } => {
                note < 128 && (1..128).contains(&velocity)
            }
            MidiCommand::NoteOff { note, .. } => note < 128,
            MidiCommand::ControlChange {
                controller, value, ..
            } => controller < 128 && value < 128,
            _ => true,
        };
        if !valid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid MIDI data",
            ));
        }
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => io::ErrorKind::WouldBlock.into(),
                mpsc::error::TrySendError::Closed(_) => io::ErrorKind::BrokenPipe.into(),
            })
    }

    /// Create a protocol endpoint for streams supplied by the application.
    ///
    /// [`Self::graph`] is available immediately. Remote graph queries return
    /// `NotReady` until the output accepts the first rendered block.
    ///
    /// # Errors
    /// Returns an error if this graph exceeds the wire protocol's limits.
    pub fn rpc(&self) -> io::Result<Rpc> {
        Rpc::new(self.clone())
    }
}

/// A bound graph ready to run on the caller's Tokio runtime.
///
/// Creating a session starts its DSP thread. [`Self::run_until`] services
/// audio output. Dropping the session closes the PCM queue and joins the DSP.
/// Use [`Host`] when the application needs WaveGraph to own the runtime.
///
/// # Example
///
/// Run the factory rack headlessly for 50 ms on the calling runtime. A GUI
/// can supply its window-close future in place of the timer.
///
/// ```
/// use std::{io, time::Duration};
/// use wavegraph::{OutputMode, RACK_3389, Session, compile};
///
/// #[tokio::main(flavor = "current_thread")]
/// async fn main() -> io::Result<()> {
///     let session = Session::new(compile(RACK_3389)?, 122, OutputMode::Headless)?;
///     session.run_until(async {
///         tokio::time::sleep(Duration::from_millis(50)).await;
///         Ok(())
///     }).await
/// }
/// ```
#[derive(Debug)]
pub struct Session {
    mode: OutputMode,
    control: Control,
    blocks: mpsc::Receiver<Block>,
    accepted: watch::Sender<Option<u64>>,
    dsp: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Session {
    /// Bind a [compiled patch](crate::compile) to native processors at 30–300 BPM.
    ///
    /// # Errors
    /// Returns an error for invalid patch options, tempo or thread creation.
    pub fn new(patch: CompiledPatch, bpm: u16, mode: OutputMode) -> io::Result<Self> {
        let (commands, mut events) = mpsc::channel(engine::MAX_COMMANDS);
        let (pcm, blocks) = mpsc::channel(2);
        let (ready, startup) = std_mpsc::sync_channel(1);
        let dsp = thread::Builder::new()
            .name("wavegraph-dsp".into())
            .spawn(move || {
                engine::with_renderer(patch, bpm, |renderer, graph| {
                    if ready.send(graph).is_err() {
                        return Ok(());
                    }
                    let mut batch = heapless::Vec::<_, { engine::MAX_COMMANDS }>::new();
                    while !pcm.is_closed() {
                        batch.clear();
                        while !batch.is_full() {
                            let Ok(command) = events.try_recv() else {
                                break;
                            };
                            let _ = batch.push(command);
                        }
                        let mut block = [[0; 2]; FRAMES];
                        renderer.render(&batch, &mut block)?;
                        if pcm.blocking_send(block).is_err() {
                            break;
                        }
                    }
                    Ok(())
                })
            })?;
        let graph = match startup.recv() {
            Ok(graph) => Arc::new(graph),
            Err(_) => {
                join(dsp)?;
                return Err(io::Error::other("DSP exited before binding the graph"));
            }
        };
        let (accepted, first) = watch::channel(None);
        let control = Control {
            graph,
            commands,
            accepted: first,
            shutdown: Arc::default(),
        };
        Ok(Self {
            mode,
            control,
            blocks,
            accepted,
            dsp: Some(dsp),
        })
    }

    /// In-process commands and optional RPC for this session.
    #[must_use]
    pub fn control(&self) -> &Control {
        &self.control
    }

    /// Service audio on the current Tokio runtime until shutdown completes.
    /// Enable the runtime's time and I/O drivers before calling. Cancelling
    /// this future also closes the output queue and joins the DSP worker.
    ///
    /// # Errors
    /// Reports DSP, audio and application-supplied shutdown errors.
    pub async fn run_until(
        mut self,
        shutdown: impl Future<Output = io::Result<()>>,
    ) -> io::Result<()> {
        let result = tokio::select! {
            result = output(self.mode, &mut self.blocks, self.accepted.clone()) => result,
            result = shutdown => result,
            () = self.control.shutdown.notified() => Ok(()),
        };
        self.close()?;
        result
    }

    fn close(&mut self) -> io::Result<()> {
        // Wake a producer blocked in blocking_send, including when no audio
        // device is online or the caller never polled run_until.
        self.blocks.close();
        if let Some(worker) = self.dsp.take() {
            join(worker)?;
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// An embedded session with its own Tokio runtime on a dedicated thread.
///
/// Keep the host in a GUI or other synchronous application for as long as
/// playback should continue. [`Self::control`] gives other threads access to
/// the graph and its MIDI queue. Dropping the host requests shutdown. Use
/// [`Self::shutdown`] to join it and retrieve any playback error. To drive
/// audio on a runtime the application already owns, use [`Session`].
///
/// # Example
///
/// Change the first bass line's cutoff on channel 1. Choose
/// [`OutputMode::Device`] to hear the patch on the default output.
///
/// ```
/// use wavegraph::{Channel, Host, MidiCommand, OutputMode, RACK_3389};
///
/// # fn main() -> std::io::Result<()> {
/// let host = Host::start(RACK_3389, 122, OutputMode::Headless)?;
/// host.control().send(MidiCommand::ControlChange {
///     channel: Channel::new(1)?,
///     controller: 74,
///     value: 95,
/// })?;
/// host.shutdown()
/// # }
/// ```
#[derive(Debug)]
pub struct Host {
    runtime: Handle,
    control: Control,
    task: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Host {
    /// Compile and start a source patch at 30–300 BPM. On return the graph is bound and
    /// accepts commands. Device output can come online later and follows hotplug.
    ///
    /// # Errors
    /// Reports compile, binding and runtime startup errors.
    pub fn start(source: &str, bpm: u16, mode: OutputMode) -> io::Result<Self> {
        Self::start_with(crate::compile(source)?, bpm, mode, |_| Ok(()))
    }

    #[cfg(all(feature = "ffi", unix))]
    pub(crate) fn start_unix(
        patch: CompiledPatch,
        bpm: u16,
        mode: OutputMode,
        fd: std::os::fd::OwnedFd,
    ) -> io::Result<Self> {
        use std::{fs::File, os::unix::fs::FileTypeExt as _};

        let invalid_socket = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a connected AF_UNIX stream socket",
            )
        };
        let file = File::from(fd);
        if !file.metadata()?.file_type().is_socket() {
            return Err(invalid_socket());
        }
        let socket = socket2::SockRef::from(&file);
        if socket.r#type()? != socket2::Type::STREAM
            || !socket.peer_addr().is_ok_and(|peer| peer.is_unix())
        {
            return Err(invalid_socket());
        }
        Self::start_with(patch, bpm, mode, move |control| {
            let rpc = control.rpc()?.with_shutdown();
            let stream = Rpc::unix_stream(file.into())?;
            tokio::spawn(async move {
                if let Err(error) = rpc.serve(stream).await {
                    tracing::warn!(%error, "embedded control connection failed");
                }
            });
            Ok(())
        })
    }

    fn start_with(
        patch: CompiledPatch,
        bpm: u16,
        mode: OutputMode,
        attach: impl FnOnce(&Control) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let session = Session::new(patch, bpm, mode)?;
        let control = session.control().clone();
        let (ready, startup) = std_mpsc::sync_channel(1);
        let task = thread::Builder::new()
            .name("wavegraph-host".into())
            .spawn(move || {
                let runtime = Builder::new_current_thread().enable_all().build()?;
                let result = runtime.block_on(async {
                    attach(session.control())?;
                    if ready.send(Handle::current()).is_err() {
                        return Ok(());
                    }
                    session.run_until(core::future::pending()).await
                });
                // An application's spawn_blocking task may itself be joining
                // this thread. Audio and DSP have already stopped.
                runtime.shutdown_background();
                result
            })?;
        let runtime = match startup.recv() {
            Ok(handle) => handle,
            Err(_) => {
                join(task)?;
                return Err(io::Error::other("host exited during startup"));
            }
        };
        Ok(Self {
            runtime,
            control,
            task: Some(task),
        })
    }

    /// In-process commands and optional RPC for this session.
    #[must_use]
    pub fn control(&self) -> &Control {
        &self.control
    }

    /// Spawn async I/O on the same runtime that services the audio device.
    /// Tasks on this current-thread executor must yield and avoid blocking.
    /// Application-owned blocking tasks can outlive the runtime. Join them
    /// before releasing application resources they use.
    #[must_use]
    pub fn runtime(&self) -> &Handle {
        &self.runtime
    }

    /// Whether the host has exited. Retrieve its result with [`Self::shutdown`].
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.task
            .as_ref()
            .is_none_or(thread::JoinHandle::is_finished)
    }

    /// Stop playback and join the runtime and DSP workers.
    /// Application tasks submitted with `spawn_blocking` may finish later.
    ///
    /// # Errors
    /// Reports any terminal playback or worker error. A call from the host's
    /// own runtime thread requests shutdown and returns WouldBlock.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.close()
    }

    /// Request shutdown and wait up to `timeout` for DSP and runtime work to
    /// finish. Then join the host OS thread, including its thread-local destructors.
    /// Returns `Ok(false)` if the runtime is still working at the deadline.
    /// The request remains active. A zero duration polls once.
    ///
    /// # Errors
    /// Reports terminal playback or worker errors. Calling from the host's own
    /// runtime thread requests shutdown and returns WouldBlock.
    pub fn shutdown_timeout(&mut self, timeout: Duration) -> io::Result<bool> {
        self.control.request_shutdown();
        let Some(task) = self.task.as_ref() else {
            return Ok(true);
        };
        if task.thread().id() == thread::current().id() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let start = Instant::now();
        while !task.is_finished() {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Ok(false);
            }
            thread::sleep(remaining.min(Duration::from_millis(1)));
        }
        self.close()?;
        Ok(true)
    }

    fn close(&mut self) -> io::Result<()> {
        self.control.request_shutdown();
        if let Some(task) = self.task.take() {
            if task.thread().id() == thread::current().id() {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "cannot join the host from its own thread",
                ));
            }
            join(task)?;
        }
        Ok(())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn join(thread: thread::JoinHandle<io::Result<()>>) -> io::Result<()> {
    thread
        .join()
        .map_err(|_| io::Error::other("WaveGraph worker panicked"))?
}

async fn output(
    mode: OutputMode,
    blocks: &mut mpsc::Receiver<Block>,
    accepted: watch::Sender<Option<u64>>,
) -> io::Result<()> {
    if mode == OutputMode::Headless {
        let period = Duration::from_secs(FRAMES as u64).div_f64(f64::from(engine::RATE));
        let mut clock = time::interval(period);
        clock.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let mut first = Some(accepted);
        while blocks.recv().await.is_some() {
            clock.tick().await;
            if let Some(accepted) = first.take() {
                accepted.send_replace(Some(0));
            }
        }
        return Ok(());
    }
    #[cfg(any(
        target_os = "macos",
        all(target_os = "linux", target_pointer_width = "64"),
        windows
    ))]
    return crate::audio::play(
        engine::RATE.try_into().expect("nonzero sample rate"),
        blocks,
        accepted,
    )
    .await;
    #[cfg(not(any(
        target_os = "macos",
        all(target_os = "linux", target_pointer_width = "64"),
        windows
    )))]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "device playback requires macOS, 64-bit Linux or Windows; use --headless on this host",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "node acid tb303 ch=1\noutput left acid.out\noutput right acid.out";

    #[test]
    fn a_blocking_client_can_join_its_host() -> io::Result<()> {
        let host = Host::start(PATCH, 122, OutputMode::Headless)?;
        let (done, result) = std_mpsc::channel();
        let runtime = host.runtime().clone();
        runtime.spawn_blocking(move || done.send(host.shutdown()));
        result
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?
    }

    #[test]
    fn timed_shutdown_keeps_the_worker_for_a_later_join() -> io::Result<()> {
        let mut host = Host::start(PATCH, 122, OutputMode::Headless)?;
        let (entered, started) = std_mpsc::channel();
        let (release, wait) = std_mpsc::channel::<()>();
        host.runtime().spawn(async move {
            // Simulate an output backend that is slow to return to the executor.
            let _ = entered.send(());
            let _ = wait.recv_timeout(Duration::from_secs(5));
        });
        started
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?;
        assert!(!host.shutdown_timeout(Duration::ZERO)?);
        assert!(!host.is_finished());
        drop(release);
        assert!(host.shutdown_timeout(Duration::from_secs(5))?);
        assert!(host.is_finished());
        Ok(())
    }

    #[cfg(all(feature = "ffi", unix))]
    #[test]
    fn embedded_start_requires_a_connected_stream() -> io::Result<()> {
        use std::{fs::File, os::unix::net::UnixDatagram};

        let (datagram, _peer) = UnixDatagram::pair()?;
        for fd in [datagram.into(), File::open("/dev/null")?.into()] {
            let error = Host::start_unix(crate::compile(PATCH)?, 122, OutputMode::Headless, fd)
                .expect_err("descriptor is not a connected stream");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
        Ok(())
    }

    #[cfg(all(feature = "ffi", unix))]
    #[test]
    fn remote_request_terminates_workers_before_the_owner_joins() -> io::Result<()> {
        use std::os::unix::net::UnixStream;
        use wavegraph_remote::{Client, UnixTransport};

        let (server, peer) = UnixStream::pair()?;
        let host = Host::start_unix(
            crate::compile(PATCH)?,
            122,
            OutputMode::Headless,
            server.into(),
        )?;
        Client::new(UnixTransport::from(peer)).request_shutdown()?;
        let start = Instant::now();
        while !host.is_finished() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "remote shutdown did not stop the host"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            host.control()
                .send(MidiCommand::Play)
                .expect_err("DSP has exited")
                .kind(),
            io::ErrorKind::BrokenPipe
        );
        host.shutdown()
    }

    #[test]
    fn malformed_output_bus_is_rejected_during_binding() -> io::Result<()> {
        let mut patch = crate::compile(PATCH)?;
        patch.outputs[0] = 255;
        assert_eq!(
            crate::check(patch.clone(), 122)
                .expect_err("invalid output")
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            Session::new(patch, 122, OutputMode::Headless)
                .expect_err("invalid output")
                .kind(),
            io::ErrorKind::InvalidData
        );
        Ok(())
    }

    #[test]
    fn failed_bind_returns_the_renderer_error_to_the_owner() {
        let error = Host::start(PATCH, 0, OutputMode::Headless).expect_err("invalid tempo");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("tempo"));
    }

    #[test]
    fn dropping_an_unpolled_session_releases_only_its_worker() -> io::Result<()> {
        let start = || Session::new(crate::compile(PATCH)?, 122, OutputMode::Headless);
        let first = start()?;
        let second = start()?;
        let control = first.control().clone();
        assert_ne!(control.graph().session, second.control().graph().session);
        drop(first);
        assert_eq!(
            control
                .send(MidiCommand::Stop)
                .expect_err("worker exited")
                .kind(),
            io::ErrorKind::BrokenPipe
        );
        second.control().send(MidiCommand::Play)?;
        Ok(())
    }
}
