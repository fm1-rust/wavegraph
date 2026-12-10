//! Connect the Mix Ultra's MIDI input and Play LEDs to the decks.

use async_channel::{Receiver, Sender};
use core::time::Duration;
use midir::{MidiOutput, MidiOutputConnection, MidiOutputPort};
use std::{io, thread, time::Instant};
use wavegraph_controller::{
    Control, Deck,
    host::{MixUltraInput, mix_ultra_port},
    mix_ultra,
};

const CLIENT: &str = "WaveGraph DJ";
const SCAN_INTERVAL: Duration = Duration::from_millis(250);
const FEEDBACK_INTERVAL: Duration = Duration::from_millis(25);

pub(crate) fn listen(
    playing: impl Fn() -> [bool; 2] + Send + 'static,
) -> io::Result<Receiver<Control>> {
    let (send, receive) = async_channel::unbounded();
    thread::Builder::new()
        .name("wavegraph-dj MIDI".into())
        .spawn(move || {
            if let Err(error) = run(&send, playing) {
                eprintln!("MIDI controller input unavailable: {error}");
            }
        })?;
    Ok(receive)
}

fn run(events: &Sender<Control>, playing: impl Fn() -> [bool; 2]) -> Result<(), midir::InitError> {
    let mut input = MixUltraInput::new(CLIENT)?;
    let outputs = MidiOutput::new(CLIENT).ok();
    let mut lights: Option<Lights> = None;
    while !events.is_closed() {
        let send = events.clone();
        match input.poll(move |_, bytes| {
            if let Some(control) = mix_ultra::decode(bytes) {
                let _ = send.try_send(control);
            }
        }) {
            Ok(Some(change)) => {
                eprintln!("{change}");
                lights = None;
            }
            Err(error) => eprintln!("Could not open Mix Ultra MIDI input: {error}"),
            Ok(None) => {}
        }
        if input.is_connected() {
            let port = outputs.as_ref().and_then(mix_ultra_port);
            if lights.as_ref().map(|l| &l.port) != port.as_ref() {
                lights = port.and_then(Lights::open);
            }
        }
        let started = Instant::now();
        while let Some(output) = &mut lights {
            if events.is_closed() {
                return Ok(());
            }
            if output.update(playing()).is_err() {
                lights = None;
                break;
            }
            thread::sleep(FEEDBACK_INTERVAL);
            if started.elapsed() >= SCAN_INTERVAL {
                break;
            }
        }
        thread::sleep(SCAN_INTERVAL.saturating_sub(started.elapsed()));
    }
    Ok(())
}

struct Lights {
    port: MidiOutputPort,
    connection: MidiOutputConnection,
    last: Option<[bool; 2]>,
}

impl Lights {
    fn open(port: MidiOutputPort) -> Option<Self> {
        let connection = MidiOutput::new(CLIENT)
            .ok()?
            .connect(&port, "Deck lights")
            .ok()?;
        Some(Self {
            port,
            connection,
            last: None,
        })
    }

    fn update(&mut self, playing: [bool; 2]) -> Result<(), midir::SendError> {
        for deck in [Deck::A, Deck::B] {
            let i = deck.index();
            if self.last.is_none_or(|last| last[i] != playing[i]) {
                self.connection
                    .send(&mix_ultra::play_led(deck, playing[i]))?;
            }
        }
        self.last = Some(playing);
        Ok(())
    }
}
