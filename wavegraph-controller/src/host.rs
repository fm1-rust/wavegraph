//! System MIDI port discovery for desktop hosts.

use alloc::string::{String, ToString};
use core::fmt;
use midir::{Ignore, MidiIO, MidiInput, MidiInputConnection, MidiInputPort};
use std::io;

/// A change in the system MIDI input used by the controller.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PortChange {
    /// Opened the named input.
    Connected(String),
    /// Closed the named input after the matching port disappeared or changed.
    Disconnected(String),
}

impl fmt::Display for PortChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connected(name) => write!(f, "Connected {name}"),
            Self::Disconnected(name) => write!(f, "Disconnected {name}"),
        }
    }
}

/// A native MIDI input that follows a single Hercules DJControl Mix Ultra.
pub struct MixUltraInput {
    client_name: &'static str,
    discovery: MidiInput,
    source: Option<(MidiInputPort, String, MidiInputConnection<()>)>,
}

impl fmt::Debug for MixUltraInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MixUltraInput")
            .field("client_name", &self.client_name)
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

impl MixUltraInput {
    /// Open the system MIDI client. Call `poll` periodically on the same thread.
    ///
    /// # Errors
    /// Returns the platform error if MIDI initialization fails.
    pub fn new(client_name: &'static str) -> Result<Self, midir::InitError> {
        Ok(Self {
            client_name,
            discovery: MidiInput::new(client_name)?,
            source: None,
        })
    }

    /// Whether the input has an open connection.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.source.is_some()
    }

    /// Names of the inputs currently visible to the system MIDI client.
    pub fn port_names(&self) -> impl Iterator<Item = String> + '_ {
        self.discovery
            .ports()
            .into_iter()
            .filter_map(|port| self.discovery.port_name(&port).ok())
    }

    /// Open or close the input when its endpoint changes. While connected, the
    /// handler receives every complete message and its backend timestamp in µs.
    /// Endpoint replacement reports a disconnect before the next poll connects.
    ///
    /// # Errors
    /// Returns the MIDI error if opening the discovered port fails. Later polls retry.
    pub fn poll(
        &mut self,
        mut receive: impl FnMut(u64, &[u8]) + Send + 'static,
    ) -> io::Result<Option<PortChange>> {
        // CoreMIDI delivers topology notifications on the run loop of the
        // thread which created its client. CLI and worker threads lack a GUI loop.
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| {
            use objc2_foundation::{NSDate, NSRunLoop};
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.001));
        });
        let port = mix_ultra_port(&self.discovery);
        if self.source.as_ref().map(|(current, _, _)| current) == port.as_ref() {
            return Ok(None);
        }
        if let Some((_, name, _)) = self.source.take() {
            return Ok(Some(PortChange::Disconnected(name)));
        }
        let Some(port) = port else { return Ok(None) };
        let name = self.discovery.port_name(&port).map_err(io::Error::other)?;
        let mut client = MidiInput::new(self.client_name).map_err(io::Error::other)?;
        client.ignore(Ignore::None);
        let connection = client
            .connect(
                &port,
                "Mix Ultra input",
                move |time, bytes, ()| receive(time, bytes),
                (),
            )
            .map_err(|err| io::Error::other(err.to_string()))?;
        self.source = Some((port, name.clone(), connection));
        Ok(Some(PortChange::Connected(name)))
    }
}

/// Find a single matching input or output. Multiple matching endpoints are
/// ambiguous when the controller is available on both USB and Bluetooth.
pub fn mix_ultra_port<T: MidiIO>(client: &T) -> Option<T::Port> {
    let mut ports = client.ports().into_iter().filter(|port| {
        client
            .port_name(port)
            .is_ok_and(|name| matches_mix_ultra(&name))
    });
    let first = ports.next()?;
    ports.next().is_none().then_some(first)
}

fn matches_mix_ultra(name: &str) -> bool {
    // CoreMIDI reports a display name. ALSA includes client:port and the
    // sequencer address. Windows may put the device name in parentheses.
    name.to_ascii_lowercase()
        .split([':', '(', ')'])
        .any(|part| {
            let part = part.trim();
            let part = part.strip_prefix("hercules ").unwrap_or(part);
            [
                "djcontrol mix ultra",
                "dj control mix ultra",
                "djcontrolmixultra",
            ]
            .iter()
            .any(|model| {
                part.strip_prefix(model).is_some_and(|suffix| {
                    suffix.is_empty()
                        || suffix.strip_prefix(' ').is_some_and(|suffix| {
                            suffix.split_ascii_whitespace().all(|word| {
                                matches!(word, "midi" | "in" | "out" | "port" | "group")
                                    || word.bytes().all(|b| b.is_ascii_digit())
                            })
                        })
                })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::matches_mix_ultra;

    #[test]
    fn match_only_the_ultra_across_os_port_names() {
        for name in [
            "DJControl Mix Ultra",
            "Hercules DJControl Mix Ultra",
            "DJControl Mix Ultra MIDI 1",
            "DJControl Mix Ultra:DJControl Mix Ultra MIDI 1 32:0",
            "MIDIIN2 (DJCONTROL MIX ULTRA)",
            "DJControl Mix Ultra (2) group 1",
            "DJControl Mix Ultra Out",
        ] {
            assert!(matches_mix_ultra(name), "{name}");
        }
        for name in [
            "Hercules DJControl Mix",
            "DJControl Inpulse 300",
            "DJControl Mix Ultrasonic",
            "DJControl Mix Ultra MK2",
            "Through 32:0",
        ] {
            assert!(!matches_mix_ultra(name), "{name}");
        }
    }
}
