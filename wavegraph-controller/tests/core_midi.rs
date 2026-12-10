//! Exercise native discovery and callbacks without a physical controller.
#![cfg(all(target_os = "macos", feature = "midir"))]

use core::{error::Error, time::Duration};
use midir::{MidiOutput, os::unix::VirtualOutput};
use std::{io, sync::mpsc, thread, time::Instant};
use wavegraph_controller::host::{MixUltraInput, PortChange};

#[test]
#[ignore = "creates system MIDI ports; run with the physical Mix Ultra disconnected"]
fn connect_unplug_and_reconnect() -> Result<(), Box<dyn Error>> {
    const TIMEOUT: Duration = Duration::from_secs(4);
    let model = format!("DJControl Mix Ultra Port {}", std::process::id());
    let mut input = MixUltraInput::new("WaveGraph hotplug test")?;
    let (send, receive) = mpsc::channel();
    let mut next_change = || -> io::Result<PortChange> {
        let start = Instant::now();
        while start.elapsed() < TIMEOUT {
            let send = send.clone();
            if let Some(change) = input.poll(move |_, bytes| {
                let _ = send.send(bytes.to_vec());
            })? {
                return Ok(change);
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(io::Error::other(
            "timed out waiting for a CoreMIDI port change",
        ))
    };

    for _ in 0..2 {
        let mut port = MidiOutput::new("WaveGraph virtual Hercules")?.create_virtual(&model)?;
        assert_eq!(next_change()?, PortChange::Connected(model.clone()));
        for message in [[0x91, 7, 127], [0x91, 7, 0], [0xb2, 9, 127], [0xb0, 99, 17]] {
            port.send(&message)?;
            assert_eq!(receive.recv_timeout(TIMEOUT)?, message);
        }
        drop(port);
        assert_eq!(next_change()?, PortChange::Disconnected(model.clone()));
    }
    Ok(())
}
