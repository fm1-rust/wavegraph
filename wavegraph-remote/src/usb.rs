use crate::{Transport, protocol};
use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use fm1_usb::{Device, MidiConnection, MidiPorts};
use std::{
    io,
    sync::mpsc::{self, Receiver, RecvTimeoutError, TrySendError},
};

const REPLY_CAPACITY: usize = 64;

/// Bidirectional FM-1 MIDI connection using the system MIDI driver.
///
/// Only WaveGraph remote replies enter the bounded receive queue. Other musical
/// MIDI and USB log traffic remain independent. Callback overflow fails a query
/// explicitly instead of silently accepting an incomplete snapshot.
pub struct UsbTransport {
    connection: MidiConnection,
    replies: Receiver<Vec<u8>>,
    overflow: Arc<AtomicBool>,
}

impl core::fmt::Debug for UsbTransport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UsbTransport").finish_non_exhaustive()
    }
}

impl UsbTransport {
    /// Check for an FM-1 without opening MIDI ports or sending discovery messages.
    ///
    /// A configured name must select both MIDI directions. Automatic detection
    /// requires the USB development ID and checks for the FM-1 name on the
    /// USB product or its MIDI ports. Some hosts report a generic USB name.
    #[must_use]
    pub fn is_present(port: Option<&str>) -> bool {
        if let Some(name) = port {
            return MidiPorts::by_name(name).is_ok();
        }
        Device::find().is_ok_and(|device| {
            device
                .info()
                .product_string()
                .is_some_and(|name| name.to_ascii_lowercase().contains("fm-1"))
                || MidiPorts::by_name("FM-1").is_ok()
        })
    }

    /// Open a named MIDI pair, or use `fm1-usb` automatic device/log discovery.
    ///
    /// A name bypasses the log probe and can select firmware without logging.
    /// Discovery is performed on the control thread, never the audio callback.
    /// `timeout` bounds each log-discovery request, not the entire connection
    /// attempt: automatic discovery can probe multiple ports and make multiple
    /// requests per port. A named port skips those requests.
    ///
    /// # Errors
    /// Returns an error for a missing/ambiguous device or unavailable MIDI ports.
    pub fn connect(port: Option<&str>, timeout: Duration) -> io::Result<Self> {
        let ports = if let Some(name) = port {
            MidiPorts::by_name(name)?
        } else {
            Device::find()?.log_ports(None, timeout)?.0
        };
        Self::open(&ports)
    }

    /// Open a previously selected pair of FM-1 MIDI ports.
    ///
    /// # Errors
    /// Returns an error if either MIDI port cannot be opened.
    pub fn open(ports: &MidiPorts) -> io::Result<Self> {
        let (sender, replies) = mpsc::sync_channel(REPLY_CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        let callback_overflow = Arc::clone(&overflow);
        let connection = ports.connect(move |_, message| {
            if !protocol::is_remote(message) {
                return;
            }
            if message.len() > protocol::MAX_FRAME {
                callback_overflow.store(true, Ordering::Release);
                return;
            }
            if let Err(TrySendError::Full(_)) = sender.try_send(message.to_vec()) {
                callback_overflow.store(true, Ordering::Release);
            }
        })?;
        Ok(Self {
            connection,
            replies,
            overflow,
        })
    }

    fn check_overflow(&self) -> io::Result<()> {
        if self.overflow.swap(false, Ordering::AcqRel) {
            for _ in 0..REPLY_CAPACITY {
                if self.replies.try_recv().is_err() {
                    break;
                }
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "WaveGraph reply queue overflowed or a reply was oversized; retry discovery",
            ));
        }
        Ok(())
    }
}

impl Transport for UsbTransport {
    fn send(&mut self, message: &[u8]) -> io::Result<()> {
        self.connection.send(message)
    }

    fn receive(&mut self, timeout: Duration) -> io::Result<Vec<u8>> {
        self.check_overflow()?;
        let received = self.replies.recv_timeout(timeout);
        // A dropped oversized reply does not wake recv_timeout. Attribute the
        // error to this query even if it happened while the receiver waited.
        self.check_overflow()?;
        received.map_err(|error| match error {
            RecvTimeoutError::Timeout => {
                io::Error::new(io::ErrorKind::TimedOut, "MIDI receive timed out")
            }
            RecvTimeoutError::Disconnected => {
                io::Error::new(io::ErrorKind::BrokenPipe, "MIDI connection closed")
            }
        })
    }
}
