//! The four instrument callbacks and the parallel-audio declaration from vibe.h.
//! The SDK owns the Wasm entry points, framebuffer, event translation, and I/O buffers.

use crate::instrument::{DEFAULT_CONTROLS, HeldNotes, Instrument};
use crate::panel;
use crate::scope::{Capture, FLAT, Published, Trace};
use core::slice;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const NOTE: u8 = 9;
const ENCODER: u8 = 4;
const BUTTON: u8 = 3;
const MIDI: u8 = 5;
const TRANSPORT: u8 = 8;
const F1: u8 = 0;
const RETURN: u8 = 16;
const HOME: u8 = 17;
const STOP: u8 = 22;
const MIDI_SOURCE: u8 = 2;
const TRANSPORT_PLAY: u8 = 0;
const SDK_NOTES: i32 = 1;
const SDK_NOTES_PADS: i32 = 4;

// repr(C) matches the wasm32 SDK: six one-byte fields, two padding bytes, one float.
#[repr(C)]
struct Event {
    kind: u8,
    id: u8,
    down: u8,
    midi: [u8; 3],
    value: f32,
}
const _: () = assert!(size_of::<Event>() == 12);
const _: () = assert!(core::mem::offset_of!(Event, value) == 8);

unsafe extern "C" {
    fn vibe_notes(flags: i32);
    fn vibe_cv_out(volts: f32);
    fn vibe_gate_out(on: i32);
    fn vibe_led_ring(encoder: i32, value: f32, bipolar: i32);
}

// Each word is a complete snapshot: the control flow publishes and the audio
// flow reads. Relaxed ordering suffices because neither word guards other data.
static KNOBS: AtomicU32 = AtomicU32::new(u32::from_le_bytes(DEFAULT_CONTROLS));
static NOTE_STATE: AtomicU32 = AtomicU32::new(0);
static SCOPE: Published = Published::new();

// A note uses pitch + 1 in the low byte. Zero releases normally, HARD_STOP
// immediately resets the voice. The upper half counts attacks so a release
// followed by the same pitch between two audio blocks still retriggers.
const HARD_STOP: u8 = u8::MAX;

// SDK 29: init runs alone. After init, only event/draw access CONTROL, and only
// the audio callback accesses AUDIO. The SDK serializes calls within each flow.
static mut CONTROL: Option<Controls> = None;
static mut AUDIO: Option<Audio> = None;

struct Controls {
    notes: HeldNotes,
    knobs: [f32; 4],
    attacks: u16,
    cv_enabled: bool,
    help: bool,
    trace: Trace,
}

impl Controls {
    fn new() -> Self {
        Self {
            notes: HeldNotes::new(),
            knobs: DEFAULT_CONTROLS.map(f32::from),
            attacks: 0,
            cv_enabled: false,
            help: false,
            trace: FLAT,
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Each knob is clamped to the seven-bit range before rounding"
    )]
    fn values(&self) -> [u8; 4] {
        self.knobs.map(|v| (v + 0.5) as u8)
    }

    fn update_cv(&self) {
        // Keep the last pitch when lowering the gate. Out-of-range notes still
        // play internally but must not key external gear at a different pitch.
        if let Some((note @ 36..=96, _)) = self.notes.active().filter(|_| self.cv_enabled) {
            // SAFETY: SDK scalar setters, called only from the control flow.
            unsafe {
                vibe_cv_out((f32::from(note) - 36.0) / 12.0);
                vibe_gate_out(1);
            }
        } else {
            // SAFETY: the control flow owns gate output.
            unsafe { vibe_gate_out(0) };
        }
    }

    fn publish_note(&self, hard_stop: bool) {
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Held MIDI notes are in 0–127 and are encoded as 1–128 for audio"
        )]
        let (pitch, velocity) = match self.notes.active() {
            Some((note, velocity)) => (note + 1, velocity),
            None if hard_stop => (HARD_STOP, 0),
            None => (0, 0),
        };
        let [lo, hi] = self.attacks.to_le_bytes();
        NOTE_STATE.store(u32::from_le_bytes([pitch, velocity, lo, hi]), Relaxed);
        self.update_cv();
    }

    fn stop(&mut self) {
        self.notes.clear();
        self.publish_note(true);
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Positive finite velocities are clamped to 1 before conversion"
    )]
    fn note(&mut self, event: &Event) {
        let [channel, source, _] = event.midi;
        if event.down == 0 || event.value == 0.0 {
            if self.notes.release(source, channel, event.id) {
                self.publish_note(false);
            }
        } else if event.value.is_finite() && event.value > 0.0 {
            let velocity = ((event.value.min(1.0) * 127.0 + 0.5) as u8).max(1);
            let previous = self.notes.active();
            if self.notes.press(source, channel, event.id, velocity) {
                if previous.is_none_or(|(note, _)| note == event.id) {
                    self.attacks = self.attacks.wrapping_add(1);
                }
                self.publish_note(false);
            }
        }
    }

    fn event(&mut self, event: &Event) {
        match event.kind {
            NOTE => self.note(event),
            ENCODER if event.value.is_finite() => {
                if let Some(knob) = self.knobs.get_mut(usize::from(event.id)) {
                    // Encoders can send fractional detents. Retain that fraction
                    // so repeated short drags eventually move the displayed value.
                    *knob = (*knob + event.value).clamp(0.0, 127.0);
                    KNOBS.store(u32::from_le_bytes(self.values()), Relaxed);
                }
            }
            BUTTON if event.down != 0 => match event.id {
                F1 => {
                    self.cv_enabled = !self.cv_enabled;
                    self.update_cv();
                }
                HOME => self.help = !self.help,
                RETURN => self.help = false,
                STOP => self.stop(),
                _ => {}
            },
            TRANSPORT if event.id == TRANSPORT_PLAY && event.down == 0 => self.stop(),
            MIDI if event.midi[0] & 0xf0 == 0xb0 && matches!(event.midi[1], 120 | 123) => {
                let channel = event.midi[0] & 0x0f;
                if self.notes.release_channel(MIDI_SOURCE, channel) {
                    self.publish_note(event.midi[1] == 120);
                }
            }
            _ => {}
        }
    }
}

struct Audio {
    synth: Instrument,
    scope: Capture,
    knobs: [u8; 4],
    note_state: u32,
}

impl Audio {
    fn render(&mut self, output: &mut [f32]) {
        let values = KNOBS.load(Relaxed).to_le_bytes();
        for (index, value) in values.into_iter().enumerate() {
            if self.knobs[index] != value {
                self.synth.set_control(index, value);
            }
        }
        self.knobs = values;

        let next = NOTE_STATE.load(Relaxed);
        if next != self.note_state {
            let [pitch, velocity, lo, hi] = next.to_le_bytes();
            let [prev, _, prev_lo, prev_hi] = self.note_state.to_le_bytes();
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Only encoded pitches in 1–128 are decremented"
            )]
            match pitch {
                HARD_STOP => {
                    self.synth.reset();
                    self.scope.reset();
                    SCOPE.publish(&FLAT);
                }
                0 if (1..=128).contains(&prev) => self.synth.release(prev - 1),
                1..=128 => {
                    let slide = (1..=128).contains(&prev) && [lo, hi] == [prev_lo, prev_hi];
                    self.synth.play(pitch - 1, velocity, slide);
                }
                _ => {}
            }
            self.note_state = next;
        }
        self.synth.render(output);
        self.scope.push(output, &SCOPE);
    }
}

#[unsafe(no_mangle)]
extern "C" fn vibe_on_flows() -> i32 {
    2 // VIBE_PARALLEL_AUDIO
}

#[unsafe(no_mangle)]
extern "C" fn vibe_on_init(rate: f32) {
    // SAFETY: the host runs init before either flow starts.
    unsafe {
        CONTROL = Some(Controls::new());
        AUDIO = Some(Audio {
            synth: Instrument::new(rate),
            scope: Capture::new(rate),
            knobs: DEFAULT_CONTROLS,
            note_state: 0,
        });
        vibe_notes(SDK_NOTES | SDK_NOTES_PADS);
        vibe_gate_out(0);
        vibe_cv_out(0.0);
    }
    SCOPE.publish(&FLAT);
    KNOBS.store(u32::from_le_bytes(DEFAULT_CONTROLS), Relaxed);
    NOTE_STATE.store(0, Relaxed);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn vibe_on_event(event: *const Event) {
    // SAFETY: the SDK passes a live event and serializes event/draw. We only
    // call scalar SDK setters here; none dispatch a nested event or draw.
    unsafe {
        let controls = &raw mut CONTROL;
        if let (Some(controls), Some(event)) = ((*controls).as_mut(), event.as_ref()) {
            controls.event(event);
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn vibe_on_draw(buffer: *mut u16) {
    // SAFETY: sdk/src/vibe_sdk.c owns a 480 x 320 u16 framebuffer and calls
    // this on the control flow, serially with event, with exclusive access.
    unsafe {
        let controls = &raw mut CONTROL;
        if let (Some(controls), Some(pixels)) = (
            (*controls).as_mut(),
            buffer.cast::<[u16; panel::PIXELS]>().as_mut(),
        ) {
            let values = controls.values();
            for (index, value) in (0i32..4).zip(values) {
                vibe_led_ring(index, f32::from(value) / 127.0, 0);
            }
            // Transport stop can also suspend audio callbacks in the host.
            if NOTE_STATE.load(Relaxed).to_le_bytes()[0] == HARD_STOP {
                controls.trace = FLAT;
            } else {
                SCOPE.read_into(&mut controls.trace);
            }
            panel::draw(
                pixels,
                values,
                controls.notes.active().map(|(note, _)| note),
                controls.cv_enabled,
                controls.help,
                &controls.trace,
            );
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn vibe_on_audio(
    _input: *const f32,
    left: *mut f32,
    right: *mut f32,
    frames: i32,
) {
    let frames = usize::try_from(frames).unwrap_or(0);
    if !(1..=256).contains(&frames) || left.is_null() || right.is_null() {
        return;
    }
    // SAFETY: SDK io.l/io.r are distinct, aligned 256-sample arrays, borrowed
    // exclusively for this call. Only this serialized callback accesses AUDIO.
    unsafe {
        let left = slice::from_raw_parts_mut(left, frames);
        let right = slice::from_raw_parts_mut(right, frames);
        let audio = &raw mut AUDIO;
        if let Some(audio) = (*audio).as_mut() {
            audio.render(left);
        } else {
            left.fill(0.0);
        }
        right.copy_from_slice(left);
    }
}
