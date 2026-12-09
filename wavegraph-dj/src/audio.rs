//! Two stereo sample players feeding a WaveGraph patch and its default system output.

extern crate alloc;

use self::alloc::sync::Arc;
use core::{
    num::NonZeroU32,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use std::{
    io,
    sync::{
        Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
    },
    thread,
    time::Instant,
};
use wavegraph::{SAMPLE_RATE, SystemOutput};
use wavegraph_audio::{Block, FRAMES, Playback, Submission, cpal::Status};
use wavegraph_compiler::{CompiledPatch, NodeSpec};
use wavegraph_core::{Port, Process, ProcessContext};
use wavegraph_dsp::{bytecode::Program, dsp::Software};
use wavegraph_sample::I24;
use wavegraph_sampler::{Message, StereoSampler};

/// On the decoding thread, normalize the file rate and pack stereo PCM16LE for
/// the WaveGraph sampler. All UI and transport frame offsets use this clock.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "The phase fits the sum of two u32 rates; interpolating PCM16 by a fraction below one stays within PCM16."
)]
pub(crate) fn prepare_pcm(frames: Vec<[i16; 2]>, source_rate: u32) -> Vec<u8> {
    if source_rate == 0 || frames.is_empty() {
        return Vec::new();
    }
    if source_rate == SAMPLE_RATE {
        return frames
            .into_iter()
            .flatten()
            .flat_map(i16::to_le_bytes)
            .collect();
    }
    let rate = i64::from(SAMPLE_RATE);
    let mut phase = 0_i64;
    let mut pcm = Vec::with_capacity(size_of_val(frames.as_slice()));
    // Hold the last input frame during the final fractional source interval.
    for (a, b) in frames
        .iter()
        .zip(frames.iter().skip(1).chain(frames.last()))
    {
        while phase < rate {
            for (&first, &next) in a.iter().zip(b) {
                let delta = i64::from(next) - i64::from(first);
                let value = i64::from(first) + delta * phase / rate;
                let sample = i16::try_from(value).expect("sample between two PCM16 endpoints");
                pcm.extend_from_slice(&sample.to_le_bytes());
            }
            phase += i64::from(source_rate);
        }
        phase -= rate;
    }
    pcm
}

#[derive(Clone, Default)]
struct Deck {
    // Keep the decoder's original allocation when two decks share a track.
    pcm: Arc<Vec<u8>>,
    frame: usize,
    playing: bool,
}

impl Deck {
    fn len(&self) -> usize {
        self.pcm.len() / 4
    }

    fn apply(&mut self, action: Transport) {
        match action {
            Transport::Load(pcm) => {
                *self = Self {
                    pcm,
                    frame: 0,
                    playing: false,
                }
            }
            Transport::Play => {
                if self.frame == self.len() {
                    self.frame = 0;
                }
                self.playing = !self.pcm.is_empty();
            }
            Transport::Pause => self.playing = false,
            Transport::Stop => {
                self.playing = false;
                self.frame = 0;
            }
            Transport::Seek(frame) => {
                self.frame = frame.min(self.len());
                self.playing &= self.frame < self.len();
            }
        }
    }

    fn voice<'a>(&'a mut self, level: u8, snapshot: &'a AtomicU64) -> Voice<'a> {
        let end = self.len();
        let remaining = self.pcm.as_chunks::<4>().0[self.frame..].as_flattened();
        let mut sampler = StereoSampler::from_pcm16le(remaining)
            .expect("decoder produces complete PCM16LE stereo frames");
        if self.playing {
            sampler.trigger();
        }
        Voice {
            sampler,
            level: i32::from(level),
            frame: &mut self.frame,
            playing: &mut self.playing,
            end,
            snapshot,
        }
    }
}

struct Voice<'a> {
    sampler: StereoSampler<'a>,
    level: i32,
    frame: &'a mut usize,
    playing: &'a mut bool,
    end: usize,
    snapshot: &'a AtomicU64,
}

impl Process<Message, I24> for Voice<'_> {
    fn inlets(&self) -> &[Port] {
        &[]
    }

    fn outlets(&self) -> &[Port] {
        &[Port::Signal, Port::Signal]
    }

    fn process(&mut self, cx: &mut ProcessContext<'_, '_, Message, I24>) {
        self.sampler.process(cx);
        if !*self.playing {
            return;
        }
        if self.level != 128 {
            for channel in &mut *cx.outputs {
                for sample in &mut **channel {
                    // Levels are 0..=128, so the scaled value stays in Q23.
                    *sample = I24::new_unchecked(sample.inner().saturating_mul(self.level) >> 7);
                }
            }
        }
        *self.frame = self.frame.saturating_add(cx.frames).min(self.end);
        *self.playing = self.sampler.is_active();
        publish(self.snapshot, *self.frame, *self.playing);
    }
}

fn publish(snapshot: &AtomicU64, frame: usize, playing: bool) {
    snapshot.store((frame as u64) << 1 | u64::from(playing), Ordering::Relaxed);
}

#[derive(Default)]
struct Shared {
    positions: [AtomicU64; 2],
    error: Mutex<Option<String>>,
}

enum Transport {
    Load(Arc<Vec<u8>>),
    Play,
    Pause,
    Stop,
    Seek(usize),
}

enum Command {
    Deck(usize, Transport),
    InstantDouble(usize),
    Fade(u8),
}

struct Graph {
    decks: [Deck; 2],
    fade: u8,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            decks: Default::default(),
            fade: 64,
        }
    }
}

impl Graph {
    fn apply(&mut self, command: Command, shared: &Shared) {
        let changed = match command {
            Command::Deck(id, action) => {
                self.decks[id].apply(action);
                id
            }
            Command::InstantDouble(source) => {
                if self.decks[source].pcm.is_empty() {
                    return;
                }
                let target = source ^ 1;
                self.decks[target] = self.decks[source].clone();
                target
            }
            Command::Fade(level) => {
                self.fade = level;
                return;
            }
        };
        let deck = &self.decks[changed];
        publish(&shared.positions[changed], deck.frame, deck.playing);
    }

    // Keep the samplers and their patch bound until a control changes. PCM
    // ownership changes between these calls, away from the device callback.
    fn with_renderer<R>(
        &mut self,
        shared: &Shared,
        program: &Program<'_, 4, 2>,
        outputs: [u8; 2],
        run: impl FnOnce(&mut dyn FnMut(&mut Block)) -> R,
    ) -> R {
        let [a, b] = &mut self.decks;
        let mut a = a.voice(128_u8.saturating_sub(self.fade), &shared.positions[0]);
        let mut b = b.voice(self.fade, &shared.positions[1]);
        let mut nodes = [&mut a, &mut b];
        let mut patch = program
            .bind_nodes(&mut nodes)
            .expect("bundled two-deck wiring");
        let mut buses = [[I24::default(); FRAMES]; 6];
        let [left, right] = outputs.map(usize::from);
        run(&mut |out| {
            patch
                .render(&mut Software, &mut buses, &[], |_, e| Err(e))
                .expect("fixed stereo graph has six buses");
            for (i, frame) in out.iter_mut().enumerate() {
                *frame = [buses[left][i].inner(), buses[right][i].inner()];
            }
        })
    }
}

fn compile_decks() -> io::Result<CompiledPatch> {
    wavegraph_compiler::compile(include_str!("decks.wg"), |kind| {
        (kind == "deck").then_some(NodeSpec {
            inputs: &[],
            outputs: &["left", "right"],
        })
    })
    .map_err(io::Error::other)
}

/// UI end of the playback worker. The system audio queue paces both decks.
pub(crate) struct Audio {
    commands: Option<mpsc::Sender<Command>>,
    worker: Option<thread::JoinHandle<()>>,
    shared: Arc<Shared>,
}

impl Audio {
    pub(crate) fn open() -> io::Result<Self> {
        let compiled = compile_decks()?;
        let shared = Arc::<Shared>::default();
        let state = shared.clone();
        let (send, receive) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("wavegraph-dj audio".into())
            .spawn(move || {
                if let Err(error) = play(receive, &state, &compiled) {
                    *state.error.lock().expect("audio status") = Some(error.to_string());
                }
            })?;
        Ok(Self {
            commands: Some(send),
            worker: Some(worker),
            shared,
        })
    }

    fn send(&self, command: Command) {
        if let Some(tx) = &self.commands {
            let _ = tx.send(command);
        }
    }

    pub(crate) fn load(&self, deck: usize, pcm: Vec<u8>) {
        self.send(Command::Deck(deck, Transport::Load(Arc::new(pcm))));
    }

    /// Copy the source track and transport to the other deck at the next block
    /// boundary. Both players then own independent cursors over the same PCM.
    pub(crate) fn instant_double(&self, source: usize) {
        self.send(Command::InstantDouble(source));
    }

    pub(crate) fn play(&self, deck: usize) {
        self.send(Command::Deck(deck, Transport::Play));
    }

    pub(crate) fn pause(&self, deck: usize) {
        self.send(Command::Deck(deck, Transport::Pause));
    }

    pub(crate) fn stop(&self, deck: usize) {
        self.send(Command::Deck(deck, Transport::Stop));
    }

    pub(crate) fn seek(&self, deck: usize, frame: usize) {
        self.send(Command::Deck(deck, Transport::Seek(frame)));
    }

    pub(crate) fn set_crossfader(&self, position: f32) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "The clamped, rounded fader position maps to an integer in 0..=128."
        )]
        let level = (position.clamp(0.0, 1.0) * 128.0).round() as u8;
        self.send(Command::Fade(level));
    }

    pub(crate) fn position(&self, deck: usize) -> (usize, bool) {
        let state = self.shared.positions[deck].load(Ordering::Relaxed);
        (
            usize::try_from(state >> 1).expect("published frame index fits usize"),
            state & 1 != 0,
        )
    }

    pub(crate) fn error(&self) -> Option<String> {
        self.shared.error.lock().expect("audio status").clone()
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        drop(self.commands.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn play(commands: Receiver<Command>, shared: &Shared, compiled: &CompiledPatch) -> io::Result<()> {
    let rate = NonZeroU32::new(SAMPLE_RATE).expect("positive engine clock");
    let mut output = SystemOutput::new(rate)?;
    let program = Program::decode(&compiled.bytecode)
        .map_err(|e| io::Error::other(format!("deck patch: {e:?}")))?;
    let mut graph = Graph::default();
    let mut last_scan = None;
    loop {
        // Drain pending transport changes in order before borrowing either clip.
        for command in commands.try_iter().take(64) {
            graph.apply(command, shared);
        }
        let next = graph.with_renderer(shared, &program, compiled.outputs, |render| {
            loop {
                match commands.try_recv() {
                    Ok(command) => break Some(command),
                    Err(TryRecvError::Disconnected) => break None,
                    Err(TryRecvError::Empty) => (),
                }
                if (!cfg!(windows) || !output.is_online())
                    && last_scan.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(1))
                {
                    let status = output.refresh();
                    *shared.error.lock().expect("audio status") = match status {
                        Ok(Status::Opened | Status::Running) => None,
                        Ok(Status::Offline) => Some("Waiting for a default audio output".into()),
                        Err(e) => Some(e.to_string()),
                    };
                    last_scan = Some(Instant::now());
                }
                if output.is_online() {
                    match output.render(|out, ()| render(out)) {
                        Ok(Submission::Written) => continue,
                        Ok(Submission::WouldBlock | Submission::Late) => (),
                        Err(e) => *shared.error.lock().expect("audio status") = Some(e.to_string()),
                    }
                }
                let delay = if output.is_online() { 1 } else { 20 };
                match commands.recv_timeout(Duration::from_millis(delay)) {
                    Ok(command) => break Some(command),
                    Err(RecvTimeoutError::Disconnected) => break None,
                    Err(RecvTimeoutError::Timeout) => (),
                }
            }
        });
        let Some(command) = next else { return Ok(()) };
        graph.apply(command, shared);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_block(graph: &mut Graph, state: &Shared) -> Block {
        let patch = compile_decks().expect("compile decks");
        let program = Program::decode(&patch.bytecode).expect("valid bytecode");
        let mut block = [[0; 2]; FRAMES];
        graph.with_renderer(state, &program, patch.outputs, |render| render(&mut block));
        block
    }

    #[test]
    fn rates_preserve_stereo_and_duration() {
        for rate in [8_000, 22_050, 32_000, 44_100, 48_000] {
            let len = usize::try_from(rate / 50).expect("fixture size fits usize");
            let packed = prepare_pcm(vec![[12_345, -9_876]; len], rate);
            assert_eq!(packed.len(), 882 * 4);
            let frame = [0x39, 0x30, 0x6c, 0xd9];
            assert!(
                packed
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|sample| *sample == frame)
            );
        }
        let packed = prepare_pcm(vec![[0, 0], [100, -100]], 22_050);
        assert_eq!(i16::from_le_bytes([packed[4], packed[5]]), 50);
        assert_eq!(i16::from_le_bytes([packed[6], packed[7]]), -50);
    }

    #[test]
    fn independent_decks_seek_rebind_and_mix_on_the_real_patch() {
        let state = Shared::default();
        let render = |g: &mut Graph| render_block(g, &state);
        let mut graph = Graph::default();
        let samples_a = (0..256).map(|i| [i, -i]).collect();
        let samples_b = vec![[1000, 2000]; 400];
        for (id, pcm) in [samples_a, samples_b].into_iter().enumerate() {
            graph.apply(
                Command::Deck(id, Transport::Load(Arc::new(prepare_pcm(pcm, SAMPLE_RATE)))),
                &state,
            );
            graph.apply(Command::Deck(id, Transport::Play), &state);
        }
        let first = render(&mut graph);
        assert_eq!(first[0], [500 << 8, 1000 << 8]);
        assert_eq!(first[2], [501 << 8, 999 << 8]);
        assert_eq!(graph.decks[0].frame, FRAMES);
        graph.apply(Command::Deck(1, Transport::Pause), &state);
        graph.apply(Command::Deck(0, Transport::Seek(255)), &state);
        graph.apply(Command::Fade(0), &state);
        let end = render(&mut graph);
        assert_eq!(end[0], [255 << 8, -255 << 8]);
        assert!(end[1..].iter().all(|v| *v == [0, 0]));
        assert!(!graph.decks[0].playing);
        assert_eq!(graph.decks[0].frame, 256);
        assert_eq!(graph.decks[1].frame, FRAMES);
        graph.apply(Command::Deck(0, Transport::Play), &state); // restart at EOF
        graph.apply(Command::Deck(1, Transport::Play), &state); // resume at 128
        graph.apply(Command::Fade(128), &state);
        assert_eq!(render(&mut graph)[0], [1000 << 8, 2000 << 8]);
        assert_eq!(graph.decks[0].frame, FRAMES);
        assert_eq!(graph.decks[1].frame, 2 * FRAMES);
        graph.apply(Command::Deck(1, Transport::Stop), &state);
        assert_eq!(graph.decks[1].frame, 0);
        graph.apply(Command::Deck(0, Transport::Load(Arc::default())), &state);
        assert!(!graph.decks[0].playing);
        assert_eq!(render(&mut graph)[0], [0, 0]);
    }

    #[test]
    fn playing_double_shares_pcm_and_renders_the_same_next_sample() {
        let mut graph = Graph::default();
        let state = Shared::default();
        let ramp = (0..1024).map(|n| [n, -n]).collect();
        let source = Arc::new(prepare_pcm(ramp, SAMPLE_RATE));
        let previous = Arc::new(prepare_pcm(vec![[5000, 3000]; 1024], SAMPLE_RATE));
        for command in [
            Command::Deck(0, Transport::Load(source.clone())),
            Command::Deck(1, Transport::Load(previous)),
            Command::Deck(0, Transport::Play),
            Command::Deck(1, Transport::Play),
        ] {
            graph.apply(command, &state);
        }
        render_block(&mut graph, &state);

        // The seek is queued ahead of the double without a render in between.
        graph.apply(Command::Deck(0, Transport::Seek(501)), &state);
        graph.apply(Command::InstantDouble(0), &state);
        assert!(graph.decks.iter().all(|d| Arc::ptr_eq(&d.pcm, &source)));
        for position in &state.positions {
            assert_eq!(position.load(Ordering::Relaxed), 501 << 1 | 1);
        }
        let block = render_block(&mut graph, &state);
        for (sample, stereo) in (501_i32..).zip(block) {
            assert_eq!(stereo, [sample << 8, -sample << 8]);
        }
        assert!(
            graph
                .decks
                .iter()
                .all(|d| d.playing && d.frame == 501 + FRAMES)
        );

        graph.apply(Command::Deck(1, Transport::Seek(32)), &state);
        assert_eq!(graph.decks[0].frame, 501 + FRAMES);
        assert_eq!(graph.decks[1].frame, 32);
        graph.apply(Command::Deck(1, Transport::Stop), &state);
        graph.apply(Command::Fade(0), &state);
        let next = i32::try_from(501 + FRAMES).expect("fixture index fits i32");
        assert_eq!(render_block(&mut graph, &state)[0], [next << 8, -next << 8]);
        assert!(graph.decks[0].playing);
        assert!(!graph.decks[1].playing);
        assert_eq!(graph.decks[1].frame, 0);
    }

    #[test]
    fn paused_double_in_either_direction_preserves_pause_and_zero() {
        let mut graph = Graph::default();
        let state = Shared::default();
        let source = Arc::new(prepare_pcm(vec![[1, 2]; 800], SAMPLE_RATE));
        for command in [
            Command::Deck(1, Transport::Load(source.clone())),
            Command::Deck(1, Transport::Play),
            Command::Deck(1, Transport::Seek(313)),
            Command::InstantDouble(0), // Empty source leaves the target playing.
        ] {
            graph.apply(command, &state);
        }
        assert!(graph.decks[1].playing);
        assert_eq!(graph.decks[1].frame, 313);
        graph.apply(Command::Deck(1, Transport::Pause), &state);
        graph.apply(Command::InstantDouble(1), &state);
        assert_eq!(render_block(&mut graph, &state), [[0; 2]; FRAMES]);
        assert!(graph.decks.iter().all(|d| !d.playing && d.frame == 313));
        assert_eq!(state.positions[0].load(Ordering::Relaxed), 313 << 1);

        graph.apply(Command::Deck(0, Transport::Stop), &state);
        graph.apply(Command::InstantDouble(0), &state);
        assert!(graph.decks.iter().all(|d| !d.playing && d.frame == 0));
        assert_eq!(state.positions[1].load(Ordering::Relaxed), 0);
        graph.apply(Command::Deck(0, Transport::Load(Arc::default())), &state);
        assert!(Arc::ptr_eq(&graph.decks[1].pcm, &source));
        graph.apply(Command::Deck(1, Transport::Play), &state);
        graph.apply(Command::Fade(128), &state);
        assert_eq!(render_block(&mut graph, &state)[0], [1 << 8, 2 << 8]);
    }
}
