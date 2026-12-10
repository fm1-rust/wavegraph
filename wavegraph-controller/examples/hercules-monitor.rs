//! Monitor the Hercules DJControl Mix Ultra over a system MIDI input.

use core::{error::Error, fmt, time::Duration};
use std::{
    sync::mpsc::{self, RecvTimeoutError},
    time::Instant,
};
use wavegraph_controller::{
    host::MixUltraInput,
    mix_ultra::{self, Jog},
};

const SCAN_INTERVAL: Duration = Duration::from_millis(250);

fn main() -> Result<(), Box<dyn Error>> {
    let mut input = MixUltraInput::new("WaveGraph MIDI monitor")?;
    let (tx, rx) = mpsc::channel();
    let mut last_ports = None;
    println!("Waiting for DJControl Mix Ultra. Plug it in and switch it on. Ctrl-C to exit.");
    loop {
        let tx = tx.clone();
        match input.poll(move |timestamp, bytes| {
            // Keep terminal I/O off the system MIDI callback.
            let _ = tx.send((timestamp, bytes.to_vec()));
        }) {
            Ok(Some(change)) => println!("{change}"),
            Err(error) => eprintln!("Could not open MIDI input: {error}"),
            Ok(None) => {}
        }
        if input.is_connected() {
            last_ports = None;
        } else {
            let mut names: Vec<_> = input.port_names().collect();
            names.sort_unstable();
            if last_ports.as_ref() != Some(&names) {
                if names.is_empty() {
                    println!("No MIDI inputs visible.");
                } else {
                    println!("Available MIDI inputs: {}", names.join(", "));
                }
                last_ports = Some(names);
            }
        }
        let scanned = Instant::now();
        while scanned.elapsed() < SCAN_INTERVAL {
            match rx.recv_timeout(SCAN_INTERVAL.saturating_sub(scanned.elapsed())) {
                Ok((time, bytes)) => println!("{time:>12} µs  {}", Message(&bytes)),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }
}

struct Message<'a>(&'a [u8]);

impl fmt::Display for Message<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Print every byte, including releases, unmapped controls and SysEx.
        write!(f, "{:02X?}", self.0)?;
        if let Some((deck, shifted, jog)) = mix_ultra::decode_jog(self.0) {
            write!(
                f,
                "  Deck {deck:?} {}jog ",
                if shifted { "Shift+" } else { "" }
            )?;
            return match jog {
                Jog::Touch(true) => f.write_str("touch"),
                Jog::Touch(false) => f.write_str("release"),
                Jog::Ring(ticks) => write!(f, "ring {ticks:+}"),
                Jog::Top(ticks) => write!(f, "top {ticks:+}"),
            };
        }
        if let Some(action) = mix_ultra::decode(self.0) {
            return write!(f, "  {action:?}");
        }
        if let [status, key @ 0..=127, value @ 0..=127] = *self.0 {
            let channel = (status & 15).saturating_add(1);
            match (status >> 4, value) {
                (8, _) | (9, 0) => return write!(f, "  Ch {channel} Note Off {key}"),
                (9, _) => return write!(f, "  Ch {channel} Note On {key} velocity {value}"),
                (11, _) => return write!(f, "  Ch {channel} CC {key} = {value}"),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_raw_traffic_and_jog_gestures() {
        for (bytes, line) in [
            (&[0xb1, 9, 1][..], "[B1, 09, 01]  Deck A jog ring +1"),
            (&[0xb5, 10, 127], "[B5, 0A, 7F]  Deck B Shift+jog top -1"),
            (&[0x92, 8, 127], "[92, 08, 7F]  Deck B jog touch"),
            (&[0x92, 8, 0], "[92, 08, 00]  Deck B jog release"),
            (&[0x91, 7, 127], "[91, 07, 7F]  PlayPause(A)"),
            (&[0x81, 7, 64], "[81, 07, 40]  Ch 2 Note Off 7"),
            (&[0xb0, 99, 17], "[B0, 63, 11]  Ch 1 CC 99 = 17"),
            (&[0xf0, 0x7d, 0x01, 0xf7], "[F0, 7D, 01, F7]"),
            (&[0xf8], "[F8]"),
        ] {
            assert_eq!(Message(bytes).to_string(), line);
        }
    }
}
