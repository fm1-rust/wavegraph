//! Connect the Mix Ultra's MIDI input and transport LEDs to the decks.

use crate::audio::DeckPosition;
use async_channel::{Receiver, Sender};
use core::time::Duration;
use midir::{MidiOutput, MidiOutputConnection, MidiOutputPort};
use std::{io, thread, time::Instant};
use wavegraph_controller::{
    Control, Deck, Jog,
    host::{MixUltraInput, mix_ultra_port},
    mix_ultra,
};

const CLIENT: &str = "WaveGraph DJ";
const SCAN_INTERVAL: Duration = Duration::from_millis(250);
const FEEDBACK_INTERVAL: Duration = Duration::from_millis(25);

pub(crate) fn listen(
    feedback: impl Fn() -> [DeckPosition; 2] + Send + 'static,
) -> io::Result<Receiver<Control>> {
    let (send, receive) = async_channel::unbounded();
    thread::Builder::new()
        .name("wavegraph-dj MIDI".into())
        .spawn(move || {
            if let Err(error) = run(&send, feedback) {
                tracing::warn!(%error, "MIDI controller input unavailable");
            }
        })?;
    Ok(receive)
}

fn run(
    events: &Sender<Control>,
    feedback: impl Fn() -> [DeckPosition; 2],
) -> Result<(), midir::InitError> {
    let mut input = MixUltraInput::new(CLIENT)?;
    let outputs = MidiOutput::new(CLIENT).ok();
    let mut lights: Option<Lights> = None;
    while !events.is_closed() {
        let mut buttons = Input {
            events: events.clone(),
            cue: [false; 2],
            touch: [false; 2],
        };
        match input.poll(move |_, bytes| buttons.receive(bytes)) {
            Ok(Some(change)) => {
                tracing::info!(%change, "MIDI controller connection changed");
                lights = None;
            }
            Err(error) => tracing::warn!(%error, "could not open Mix Ultra MIDI input"),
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
            if output.update(feedback()).is_err() {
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

struct Input {
    events: Sender<Control>,
    cue: [bool; 2],
    touch: [bool; 2],
}

impl Input {
    fn receive(&mut self, bytes: &[u8]) {
        let Some(control) = mix_ultra::decode(bytes) else {
            return;
        };
        match control {
            Control::Cue(deck, down) => self.cue[deck.index()] = down,
            Control::Jog {
                deck,
                gesture: Jog::Touch(down),
                ..
            } => self.touch[deck.index()] = down,
            _ => {}
        }
        let _ = self.events.try_send(control);
    }
}

// The MIDI connection owns its callback. Unplugging while a control is held
// must deliver its missing release in order after the last packet.
impl Drop for Input {
    fn drop(&mut self) {
        for deck in [Deck::A, Deck::B] {
            if self.cue[deck.index()] {
                let _ = self.events.try_send(Control::Cue(deck, false));
            }
            if self.touch[deck.index()] {
                let _ = self.events.try_send(Control::Jog {
                    deck,
                    shifted: false,
                    gesture: Jog::Touch(false),
                });
            }
        }
    }
}

struct Lights {
    port: MidiOutputPort,
    connection: MidiOutputConnection,
    last: Option<[DeckPosition; 2]>,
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

    fn update(&mut self, states: [DeckPosition; 2]) -> Result<(), midir::SendError> {
        for deck in [Deck::A, Deck::B] {
            let i = deck.index();
            let state = states[i];
            if self
                .last
                .is_none_or(|last| last[i].playing != state.playing)
            {
                self.connection
                    .send(&mix_ultra::play_led(deck, state.playing))?;
            }
            if self
                .last
                .is_none_or(|last| last[i].at_cue() != state.at_cue())
            {
                self.connection
                    .send(&mix_ultra::cue_led(deck, state.at_cue()))?;
            }
            let changed = self
                .last
                .map_or(u8::MAX, |last| last[i].hot_cues ^ state.hot_cues);
            for slot in 0..8 {
                let bit = 1 << slot;
                if changed & bit != 0 {
                    self.connection.send(
                        &mix_ultra::hot_cue_led(deck, slot, state.hot_cues & bit != 0)
                            .expect("valid pad"),
                    )?;
                }
            }
        }
        self.last = Some(states);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Pitch;

    #[test]
    fn mix_ultra_tempo_faders_follow_the_panel_markings() {
        for (deck, status) in [(Deck::A, 0xb1), (Deck::B, 0xb2)] {
            // CC 8 decreases toward + Tempo. The center detent is exactly unity.
            for (cc, basis_points) in [(0, 800), (63, 13), (64, 0), (65, -13), (127, -800)] {
                let tempo = match mix_ultra::decode(&[status, 8, cc]) {
                    Some(Control::Tempo(target, value)) => {
                        Some((target, Pitch::from_midi(value).basis_points()))
                    }
                    _ => None,
                };
                assert_eq!(tempo, Some((deck, basis_points)), "CC 8 value {cc}");
            }
        }
    }

    #[test]
    fn unplug_releases_only_buttons_still_held() {
        let (events, receive) = async_channel::unbounded();
        let mut input = Input {
            events,
            cue: [false; 2],
            touch: [false; 2],
        };
        for packet in [[0x91, 6, 127], [0x92, 8, 127], [0x91, 8, 127], [0x81, 8, 0]] {
            input.receive(&packet);
            assert_eq!(receive.try_recv().ok(), mix_ultra::decode(&packet));
        }
        drop(input);
        assert_eq!(receive.try_recv(), Ok(Control::Cue(Deck::A, false)));
        assert_eq!(
            receive.try_recv(),
            Ok(Control::Jog {
                deck: Deck::B,
                shifted: false,
                gesture: Jog::Touch(false)
            })
        );
        assert!(receive.try_recv().is_err());
    }
}
