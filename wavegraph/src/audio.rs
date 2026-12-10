//! Service the default desktop output and follow device changes on the control thread.

use crate::host::{Publisher, Rendered};
use core::{num::NonZeroU32, time::Duration};
use std::io;
use tokio::{
    sync::mpsc,
    time::{self, MissedTickBehavior},
};
use wavegraph_audio::{
    Block, DeviceHost as _, Playback, Submission,
    cpal::{Host, Output, OutputMonitor, Route, Status},
};

/// The default desktop output for an application-owned WaveGraph patch.
///
/// Call [`Self::refresh`] from the thread servicing this output when starting
/// playback and periodically afterwards. [`Playback::render`] runs the graph
/// only when the device queue has room for another stereo block. The backend
/// handles device sample formats and conversion from the graph's sample rate.
#[derive(Debug)]
pub struct SystemOutput {
    host: Host,
    output: Output,
    online: bool,
}

impl SystemOutput {
    /// Initialize the desktop backend at the patch's sample rate.
    ///
    /// # Errors
    /// Returns an error if the native audio host cannot be initialized.
    pub fn new(rate: NonZeroU32) -> io::Result<Self> {
        Ok(Self {
            host: Host::new()?,
            output: Output::new(rate),
            online: false,
        })
    }

    /// Reconcile the playback stream with the current system default.
    ///
    /// # Errors
    /// Reports a device scan or stream-open failure. A failed scan preserves
    /// the previous stream. A subsequent refresh can reopen an offline output.
    pub fn refresh(&mut self) -> io::Result<Status> {
        let devices = self.host.devices()?;
        let result = self.output.sync(&self.host, &devices, Route::Default);
        self.online = matches!(result, Ok(Status::Opened | Status::Running));
        if let Ok(Status::Opened) = result
            && let Some(monitor) = self.monitor()
        {
            let device = devices.default_output.as_deref().unwrap_or("default");
            tracing::info!(
                device,
                device_id = %monitor.device_id,
                backend = ?self.host,
                device_rate_hz = monitor.sample_rate,
                channels = monitor.channels,
                period_frames = ?monitor.period_frames,
                queue_frames = monitor.queue_frames,
                "opened audio output"
            );
        }
        result
    }

    /// Whether a stream is currently open for playback.
    #[must_use]
    pub fn is_online(&self) -> bool {
        self.online
    }

    /// Observe device underruns for the current stream. Obtain a new reader on `Status::Opened`.
    #[must_use]
    pub fn monitor(&self) -> Option<OutputMonitor> {
        self.output.monitor()
    }
}

impl Playback for SystemOutput {
    type Error = io::Error;
    type Timing = ();

    fn render(&mut self, render: impl FnOnce(&mut Block, ())) -> io::Result<Submission> {
        self.output
            .render(render)
            .inspect_err(|_| self.online = false)
    }
}

pub(crate) async fn play(
    rate: NonZeroU32,
    blocks: &mut mpsc::Receiver<Rendered>,
    publisher: &mut Publisher,
) -> io::Result<()> {
    let mut output = SystemOutput::new(rate)?;
    let mut scan = time::interval(Duration::from_millis(250));
    scan.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut pending: Option<Rendered> = None;
    let mut last_warning = None;

    loop {
        if output.is_online()
            && let Some(pcm) = &pending
        {
            match output.render(|out, ()| *out = pcm.samples) {
                Ok(Submission::Written) => {
                    publisher.submit(pcm);
                    pending = None;
                }
                Ok(Submission::WouldBlock | Submission::Late) => (),
                Err(e) => {
                    // The backend closed the stream. Retain this block until it reopens.
                    warn(&mut last_warning, e);
                }
            }
        }

        tokio::select! {
            biased;
            // WASAPI invalidates the stream when its default endpoint changes.
            _ = scan.tick(), if !cfg!(windows) || !output.is_online() => {
                match output.refresh() {
                    Ok(Status::Opened) => last_warning = None,
                    Ok(Status::Running) => (),
                    Ok(Status::Offline) => warn(&mut last_warning, "waiting for a default output"),
                    Err(e) => warn(&mut last_warning, e),
                }
                if !output.is_online() && blocks.is_closed() {
                    return Ok(());
                }
            }
            next = blocks.recv(), if pending.is_none() => match next {
                Some(block) => pending = Some(block),
                None => return Ok(()),
            },
            // Retry when the device callback has had time to consume queued PCM.
            _ = time::sleep(Duration::from_millis(1)), if output.is_online() && pending.is_some() => (),
        }
    }
}

fn warn(last: &mut Option<time::Instant>, detail: impl core::fmt::Display) {
    if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
        tracing::warn!(%detail, "retrying audio output");
        *last = Some(time::Instant::now());
    }
}
