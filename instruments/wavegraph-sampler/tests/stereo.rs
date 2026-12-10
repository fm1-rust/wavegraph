//! Stereo PCM uses source frames for transport and separate signal outlets for left and right.
#![cfg(feature = "stereo")]

use wavegraph_core::{Event, Port, Process, ProcessContext, midi::Note};
use wavegraph_envelopes::adsr::Shape;
use wavegraph_sampler::{
    Clip, Message, PitchedMessage as Msg, PitchedSampler, Playback, PlaybackMode, Slice,
    StereoClip, StereoPitchedSampler, StereoSampler, Timbre,
};

fn pcm16(frames: &[[i16; 2]]) -> Vec<u8> {
    frames
        .iter()
        .flatten()
        .flat_map(|s| s.to_le_bytes())
        .collect()
}

fn event<M>(frame: usize, message: M) -> Event<M> {
    Event {
        frame,
        port: 0,
        message,
    }
}

fn strike(key: u8) -> Msg {
    Msg::NoteOn(Note {
        number: key,
        velocity: 127,
    })
}

fn render<const N: usize, const C: usize, M>(
    player: &mut impl Process<M, i16>,
    events: &[Event<M>],
) -> [[i16; N]; C] {
    assert_eq!(player.outlets(), &[Port::Signal; C]);
    let mut output = [[99; N]; C];
    player.process(&mut ProcessContext {
        frames: N,
        inputs: &[],
        outputs: &mut output.each_mut().map(|channel| channel.as_mut_slice()),
        events,
        emit: &mut Err,
    });
    output
}

#[test]
fn one_shot_triggers_stops_and_reaches_eof_on_whole_stereo_frames() {
    let pcm = pcm16(&[[100, -400], [200, i16::MIN], [i16::MAX, -600]]);
    for tail in 1..4 {
        assert!(StereoSampler::from_pcm16le(&pcm[..tail]).is_none());
        assert!(StereoClip::from_pcm16le(&pcm[..tail], 8000, 60).is_none());
    }
    let mut voice = StereoSampler::from_pcm16le(&pcm).expect("three complete frames");
    assert_eq!(
        render::<2, 2, _>(&mut voice, &[event(1, Message::Trigger)]),
        [[0, 100], [0, -400]]
    );
    assert_eq!(
        render::<3, 2, _>(&mut voice, &[]),
        [[200, i16::MAX, 0], [i16::MIN, -600, 0]]
    );
    assert!(!voice.is_active());
    render::<0, 2, _>(&mut voice, &[event(0, Message::Trigger)]);
    assert_eq!(voice.next_frame(), [100, -400]);
    assert_eq!(
        render::<2, 2, _>(&mut voice, &[event(1, Message::Stop)]),
        [[200, 0], [i16::MIN, 0]]
    );
    let mut empty = StereoSampler::from_pcm16le(&[]).expect("empty stereo clip");
    assert_eq!(
        render::<2, 2, _>(&mut empty, &[event(0, Message::Trigger)]),
        [[0; 2]; 2]
    );
}

#[test]
fn loop_and_slice_offsets_count_stereo_frames() {
    let pcm = pcm16(&[
        [0, 40],
        [100, -100],
        [200, -400],
        [300, 800],
        [400, 200],
        [500, -80],
    ]);
    let pads = [Slice {
        note: 65,
        start: 3,
        end: 5,
    }; 8];
    let bank = [StereoClip::from_pcm16le(&pcm, 8000, 60)
        .expect("PCM")
        .with_slices(&pads)];
    let mut voice = StereoPitchedSampler::new(&bank, 8000).expect("clock");
    let looped = Playback {
        mode: PlaybackMode::Loop,
        start: 34,
        end: 66,
        ..Playback::INITIAL
    };
    // The loop is source frames 2 and 3. One octave down interpolates at half-speed.
    assert_eq!(
        render::<3, 2, _>(
            &mut voice,
            &[event(0, Msg::Playback(looped)), event(1, strike(48))]
        ),
        [[0, 200, 250], [0, -400, 200]]
    );
    assert_eq!(
        render::<3, 2, _>(&mut voice, &[]),
        [[300, 250, 200], [800, 200, -400]]
    );
    let sliced = Playback {
        mode: PlaybackMode::Slice,
        ..Playback::INITIAL
    };
    assert_eq!(
        render::<3, 2, _>(
            &mut voice,
            &[event(0, Msg::Playback(sliced)), event(0, strike(65))]
        ),
        [[300, 400, 0], [800, 200, 0]]
    );
}

#[test]
fn filtered_chords_match_two_mono_renders_across_blocks() {
    let frames = [[16_000, 0], [0, -24_000], [0, 0], [8_000, 0], [0, 6_000]];
    let pcm = pcm16(&frames);
    let source = [StereoClip::from_pcm16le(&pcm, 8000, 60).expect("stereo PCM")];
    let mut stereo = StereoPitchedSampler::new(&source, 8000).expect("clock");
    let channels = [0, 1].map(|i| frames.map(|frame| frame[i].to_le_bytes()));
    let banks = channels
        .each_ref()
        .map(|bytes| [Clip::from_pcm16le(bytes.as_flattened(), 8000, 60).expect("mono PCM")]);
    let mut mono = banks
        .each_ref()
        .map(|bank| PitchedSampler::new(bank, 8000).expect("clock"));
    let timbre = Timbre {
        cutoff_hz: 600,
        resonance: 32,
        env_semitones: 12,
        amp: Shape::new(1000, 0, 100, 2000),
        ..Timbre::DRY
    };
    let looped = Playback {
        mode: PlaybackMode::Loop,
        ..Playback::INITIAL
    };
    let chord = [
        event(0, Msg::Playback(looped)),
        event(0, Msg::Timbre(timbre)),
        event(1, strike(60)),
        event(7, strike(67)),
    ];
    let release = [event(3, Msg::NoteOff(60)), event(15, Msg::Stop)];
    for events in [chord.as_slice(), &[], release.as_slice()] {
        let [left, right] = mono.each_mut().map(|p| render::<16, 1, _>(p, events)[0]);
        assert_ne!(left, right);
        assert_eq!(render::<16, 2, _>(&mut stereo, events), [left, right]);
    }
}

#[test]
fn chords_saturate_each_output_independently() {
    let pcm = pcm16(&[[24_000, -4_000]; 8]);
    let bank = [StereoClip::from_pcm16le(&pcm, 8000, 60).expect("stereo PCM")];
    let mut player = StereoPitchedSampler::new(&bank, 8000).expect("clock");
    let events = [
        event(0, strike(60)),
        event(1, strike(48)),
        event(3, Msg::Stop),
    ];
    assert_eq!(
        render::<4, 2, _>(&mut player, &events),
        [[24_000, i16::MAX, i16::MAX, 0], [-4_000, -8_000, -8_000, 0]]
    );
}
