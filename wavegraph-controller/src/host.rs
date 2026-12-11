//! System MIDI port discovery for desktop hosts.

use alloc::string::String;
use core::fmt;
use midir::{Ignore, MidiIO, MidiInput, MidiInputConnection, MidiInputPort, PortInfoError};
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
        receive: impl FnMut(u64, &[u8]) + Send + 'static,
    ) -> io::Result<Option<PortChange>> {
        self.poll_with_ports(|_, _| receive, |_, _, _| {})
    }

    /// Poll the input and report every visible endpoint, its name lookup, and
    /// whether it matches the Mix Ultra. Construct the packet handler only when
    /// opening a connection so it can own state specific to that connection.
    ///
    /// # Errors
    /// Returns the MIDI error if opening the discovered input fails.
    pub fn poll_with_ports<F: FnMut(u64, &[u8]) + Send + 'static>(
        &mut self,
        handler: impl FnOnce(&MidiInputPort, &str) -> F,
        inspect: impl FnMut(&MidiInputPort, Result<&str, PortInfoError>, bool),
    ) -> io::Result<Option<PortChange>> {
        // CoreMIDI delivers topology notifications on the run loop of the
        // thread which created its client. CLI and worker threads lack a GUI loop.
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| {
            use objc2_foundation::{NSDate, NSRunLoop};
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.001));
        });
        let found = scan_mix_ultra_ports(&self.discovery, inspect);
        if self.source.as_ref().map(|(current, _, _)| current) == found.as_ref().map(|p| &p.0) {
            return Ok(None);
        }
        if let Some((_, name, _)) = self.source.take() {
            return Ok(Some(PortChange::Disconnected(name)));
        }
        let Some((port, name)) = found else {
            return Ok(None);
        };
        let mut receive = handler(&port, &name);
        let mut client = MidiInput::new(self.client_name).map_err(|err| {
            io::Error::other(alloc::format!(
                "creating input client for {name} ({}): {err}",
                port.id()
            ))
        })?;
        client.ignore(Ignore::None);
        let connection = client
            .connect(
                &port,
                "Mix Ultra input",
                move |time, bytes, ()| receive(time, bytes),
                (),
            )
            .map_err(|err| {
                io::Error::other(alloc::format!(
                    "connecting input {name} ({}): {err}",
                    port.id()
                ))
            })?;
        self.source = Some((port, name.clone(), connection));
        Ok(Some(PortChange::Connected(name)))
    }
}

/// Find a single matching input or output. Multiple matching endpoints are
/// ambiguous when the controller is available on both USB and Bluetooth.
pub fn mix_ultra_port<T: MidiIO>(client: &T) -> Option<T::Port> {
    scan_mix_ultra_ports(client, |_, _, _| {}).map(|(port, _)| port)
}

/// Inspect all system MIDI endpoints and select the sole matching port, if any.
/// The observer sees unreadable names and every candidate in an ambiguous scan.
pub fn scan_mix_ultra_ports<T: MidiIO>(
    client: &T,
    mut inspect: impl FnMut(&T::Port, Result<&str, PortInfoError>, bool),
) -> Option<(T::Port, String)> {
    let mut matches = client.ports().into_iter().filter_map(|port| {
        let name = client.port_name(&port);
        let matched = name.as_deref().is_ok_and(matches_mix_ultra);
        inspect(&port, name.as_deref().map_err(|err| *err), matched);
        name.ok().filter(|_| matched).map(|name| (port, name))
    });
    let first = matches.next()?;
    (matches.count() == 0).then_some(first)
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
    use super::*;
    use alloc::vec::Vec;

    struct MidiPorts<'a>(&'a [Result<&'a str, PortInfoError>]);

    impl MidiIO for MidiPorts<'_> {
        type Port = usize;
        fn ports(&self) -> Vec<usize> {
            (0..self.0.len()).collect()
        }
        fn port_count(&self) -> usize {
            self.0.len()
        }
        fn port_name(&self, port: &usize) -> Result<String, PortInfoError> {
            self.0[*port].map(String::from)
        }
    }

    #[test]
    fn reports_unreadable_and_ambiguous_endpoints_without_picking_a_transport() {
        let entries = [
            Err(PortInfoError::InvalidPort),
            Ok("Through"),
            Ok("DJControl Mix Ultra"),
            Ok("Hercules DJControl Mix Ultra"),
            Ok("Unrelated"),
        ];
        let mut observed = Vec::new();
        let selected = scan_mix_ultra_ports(&MidiPorts(&entries), |id, name, matched| {
            observed.push((*id, name.map(String::from), matched));
        });
        assert!(selected.is_none());
        assert_eq!(observed.len(), entries.len());
        assert_eq!(observed[0].1, Err(PortInfoError::InvalidPort));
        assert_eq!(observed.iter().filter(|p| p.2).count(), 2);
        assert_eq!(mix_ultra_port(&MidiPorts(&entries[..3])), Some(2));
        assert_eq!(mix_ultra_port(&MidiPorts(&entries[..2])), None);
    }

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
