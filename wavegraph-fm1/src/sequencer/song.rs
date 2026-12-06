//! Four rack scenes and one bar-quantized performance take.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Bit offsets are bounded by four channels and 32 bars; replay uses a nonempty take."
)]
use super::{Sequencer, Transport, pattern::Slot};
use crate::panel::{Assignment, CHANNELS, Channel};

const SCENES: usize = 4;
pub(crate) const MAX_BARS: u8 = 32;

/// Four three-bit clip indices and the four sequencer lane enables.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Scene(u16);

impl Scene {
    pub(crate) fn new(slots: [Slot; CHANNELS], enabled: [bool; CHANNELS]) -> Self {
        let mut bits = 0;
        for c in Channel::ALL {
            let i = c.index();
            bits |= u16::from(slots[i].number().saturating_sub(1)) << (i * 3);
            bits |= u16::from(enabled[i]) << (12 + i);
        }
        Self(bits)
    }

    pub(crate) fn slots(self) -> [Slot; CHANNELS] {
        Channel::ALL.map(|c| Slot::KEYS[usize::from((self.0 >> (3 * c.index())) & 7)].1)
    }

    pub(crate) fn enabled(self) -> [bool; CHANNELS] {
        Channel::ALL.map(|c| self.0 & (1 << (12 + c.index())) != 0)
    }
}

/// Each nibble is a launch (0..=3) or a held bar (15). The opening snapshot
/// also allows recording to start from an arbitrary combination of clips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Take {
    pub(crate) initial: Scene,
    pub(crate) bars: u8,
    launches: [u8; 16],
}

impl Take {
    const EMPTY: Self = Self {
        initial: Scene(0xf000),
        bars: 0,
        launches: [0xff; 16],
    };

    pub(crate) fn launch(&self, bar: u8) -> Option<u8> {
        if bar >= self.bars {
            return None;
        }
        let scene = (self.launches[usize::from(bar / 2)] >> ((bar & 1) * 4)) & 15;
        (scene < 4).then_some(scene)
    }

    pub(crate) fn set_launch(&mut self, bar: u8, scene: Option<u8>) {
        if bar >= self.bars || scene.is_some_and(|id| id >= 4) {
            return;
        }
        let shift = (bar & 1) * 4;
        let pair = &mut self.launches[usize::from(bar / 2)];
        *pair = (*pair & !(15 << shift)) | (scene.unwrap_or(15) << shift);
    }

    pub(crate) fn resize(&mut self, bars: u8) {
        if self.bars == 0 {
            return;
        }
        let next = bars.clamp(1, MAX_BARS);
        for bar in next..self.bars {
            self.set_launch(bar, None);
        }
        self.bars = next;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Song {
    pub(crate) scenes: [Scene; SCENES],
    pub(crate) take: Take,
}

impl Song {
    // Each key initially selects one factory variation on all four strips.
    pub(crate) const INITIAL: Self = Self {
        scenes: [Scene(0xf000), Scene(0xf249), Scene(0xf492), Scene(0xf6db)],
        take: Take::EMPTY,
    };

    pub(crate) fn encode(&self, out: &mut [u8]) -> Option<usize> {
        let bars = self.take.bars;
        if bars > MAX_BARS {
            return None;
        }
        let size = 11 + usize::from(bars.div_ceil(2));
        let out = out.get_mut(..size)?;
        for (bytes, scene) in out[..8].as_chunks_mut::<2>().0.iter_mut().zip(self.scenes) {
            *bytes = scene.0.to_le_bytes();
        }
        out[8..10].copy_from_slice(&self.take.initial.0.to_le_bytes());
        out[10] = bars;
        out[11..].copy_from_slice(&self.take.launches[..size - 11]);
        Some(size)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let bars = *bytes.get(10)?;
        if bars > MAX_BARS || bytes.len() != 11 + usize::from(bars.div_ceil(2)) {
            return None;
        }
        let mut song = Self::INITIAL;
        for (scene, &pair) in song.scenes.iter_mut().zip(bytes[..8].as_chunks::<2>().0) {
            *scene = Scene(u16::from_le_bytes(pair));
        }
        song.take.initial = Scene(u16::from_le_bytes([bytes[8], bytes[9]]));
        song.take.bars = bars;
        let events = &bytes[11..];
        song.take.launches[..events.len()].copy_from_slice(events);
        for (i, byte) in events.iter().enumerate() {
            for (half, id) in [byte & 15, byte >> 4].into_iter().enumerate() {
                if id != 15 && (id >= 4 || i * 2 + half >= usize::from(bars)) {
                    return None;
                }
            }
        }
        Some(song)
    }
}

/// Input published with the ordinary panel settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Jam {
    pub(crate) song: Song,
    pub(crate) locked: bool,
    pub(crate) recording: bool,
    request: u16,
    scene: u8,
    request_run: u32,
    request_locked: bool,
    record_id: u16,
    record_run: u32,
    awaiting_take: bool,
    applied: u16,
    saved_take: u16,
}

impl Jam {
    pub(crate) const INITIAL: Self = Self {
        song: Song::INITIAL,
        locked: false,
        recording: false,
        request: 0,
        scene: 0,
        request_run: 0,
        request_locked: false,
        record_id: 0,
        record_run: 0,
        awaiting_take: false,
        applied: 0,
        saved_take: 0,
    };

    pub(crate) fn pending(&self, progress: Progress) -> Option<u8> {
        (self.request != progress.request).then_some(self.scene)
    }
}

/// Cumulative feedback travels with accepted PCM. A missed block cannot lose a
/// launch, a completed take, or the rack state to resume upon leaving JAM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Progress {
    pub(crate) active: Option<u8>,
    pub(crate) take_bar: u8,
    pub(crate) playing_take: bool,
    pub(crate) recording: bool,
    pub(crate) full: bool,
    request: u16,
    revision: u16,
    scene: Scene,
    record_id: u16,
    finished: bool,
    take_revision: u16,
    take: Option<Take>,
}

impl Sequencer {
    fn scene(&self, assignments: [Assignment; CHANNELS]) -> Scene {
        Scene::new(
            Channel::ALL.map(|c| self.slot(c, assignments[c.index()].part)),
            self.enabled,
        )
    }

    fn apply_scene(&mut self, scene: Scene, assignments: [Assignment; CHANNELS]) {
        let slots = scene.slots();
        for channel in Channel::ALL {
            self.selected[assignments[channel.index()].part as usize]
                .set(channel, slots[channel.index()]);
        }
        self.enabled = scene.enabled();
    }

    pub(crate) fn launch_scene(&mut self, id: u8, assignments: [Assignment; CHANNELS]) {
        let Some(&scene) = self.jam.song.scenes.get(usize::from(id)) else {
            return;
        };
        self.jam.scene = id;
        self.jam.request = self.jam.request.wrapping_add(1);
        self.jam.request_run = self.transport.generation;
        self.jam.request_locked = self.jam.locked;
        if !self.transport.playing() {
            self.apply_scene(scene, assignments);
        }
    }

    pub(crate) fn store_scene(&mut self, id: u8, assignments: [Assignment; CHANNELS]) {
        let scene = self.scene(assignments);
        if let Some(old) = self.jam.song.scenes.get_mut(usize::from(id))
            && *old != scene
        {
            *old = scene;
            self.save.changed();
        }
    }

    pub(crate) fn record_take(&mut self) {
        if self.jam.locked {
            return;
        }
        self.jam.recording = !self.jam.recording;
        if self.jam.recording && !self.transport.playing() {
            self.transport.toggle();
        }
        self.jam.record_id = self.jam.record_id.wrapping_add(1);
        self.jam.record_run = self.transport.generation;
        self.jam.awaiting_take = true;
    }

    pub(crate) fn lock_take(&mut self, locked: bool) {
        self.jam.locked = locked && self.jam.song.take.bars != 0 && !self.jam.awaiting_take;
    }

    pub(crate) fn follow_song(&mut self, p: Progress, assignments: [Assignment; CHANNELS]) {
        if self.jam.applied != p.revision {
            self.jam.applied = p.revision;
            self.apply_scene(p.scene, assignments);
        }
        if self.jam.saved_take != p.take_revision {
            self.jam.saved_take = p.take_revision;
            if let Some(take) = p.take
                && take != self.jam.song.take
            {
                self.take_bar = self.take_bar.min(take.bars.saturating_sub(1));
                self.jam.song.take = take;
                self.save.changed();
            }
        }
        if p.finished && p.record_id == self.jam.record_id {
            self.jam.recording = false;
            self.jam.awaiting_take = false;
        }
    }

    pub(crate) fn can_save(&self, p: Progress) -> bool {
        !self.jam.awaiting_take
            || (p.finished
                && p.record_id == self.jam.record_id
                && self.jam.saved_take == p.take_revision)
    }
}

/// The player applies selections and records their audible downbeat on CPU1.
#[derive(Clone, Copy, Default)]
pub(super) struct Player {
    pub(super) progress: Progress,
    armed: bool,
}

impl Player {
    pub(super) fn setup(&mut self, jam: &Jam, transport: Transport, restart: bool) {
        let p = &mut self.progress;
        if restart || !jam.locked {
            p.playing_take = false;
        }
        if restart && (p.recording || self.armed) {
            p.recording = false;
            self.armed = false;
            p.finished = true;
        }
        if p.record_id != jam.record_id {
            p.record_id = jam.record_id;
            self.armed =
                jam.recording && transport.playing() && jam.record_run == transport.generation;
            p.recording = false;
            p.finished = !self.armed;
            p.full = false;
        }
        // A pending launch from a stopped transport may be followed by PLAY in
        // the same panel scan. A launch queued in an earlier run is cancelled.
        if p.request != jam.request
            && jam.request_run != transport.generation
            && !(jam.request_run & 1 == 0
                && jam.request_run.wrapping_add(1) == transport.generation)
        {
            p.request = jam.request;
        }
        if jam.request_locked != jam.locked {
            p.request = jam.request;
        }
        if !transport.playing() && p.request != jam.request {
            self.launch(jam, jam.scene);
            self.progress.request = jam.request;
        }
    }

    pub(super) fn override_scene(&self, jam: &Jam) -> Option<Scene> {
        (self.progress.revision != jam.applied || self.progress.playing_take)
            .then_some(self.progress.scene)
    }

    pub(super) fn verify_active(
        &mut self,
        jam: &Jam,
        slots: [Slot; CHANNELS],
        enabled: [bool; CHANNELS],
    ) {
        if let Some(id) = self.progress.active
            && jam.song.scenes[usize::from(id)] != Scene::new(slots, enabled)
        {
            self.progress.active = None;
        }
    }

    fn apply(&mut self, scene: Scene, active: Option<u8>) {
        self.progress.scene = scene;
        self.progress.active = active;
        self.progress.revision = self.progress.revision.wrapping_add(1);
    }

    fn launch(&mut self, jam: &Jam, id: u8) {
        self.apply(jam.song.scenes[usize::from(id)], Some(id));
    }

    pub(super) fn downbeat(&mut self, jam: &Jam, panel: impl FnOnce() -> Scene) -> Option<Scene> {
        let manual = (self.progress.request != jam.request).then_some(jam.scene);
        self.progress.request = jam.request;
        let mut launch = manual;
        let mut opening = None;
        if jam.locked && jam.song.take.bars != 0 {
            let take = &jam.song.take;
            let bar = if self.progress.playing_take {
                self.progress.take_bar.saturating_add(1) % take.bars
            } else {
                0
            };
            self.progress.take_bar = bar;
            self.progress.playing_take = true;
            launch = manual.or_else(|| take.launch(bar));
            if bar == 0 && launch.is_none() {
                let active = jam
                    .song
                    .scenes
                    .iter()
                    .position(|s| s == &take.initial)
                    .and_then(|i| u8::try_from(i).ok());
                opening = Some((take.initial, active));
            }
        }
        let change = launch
            .map(|id| (jam.song.scenes[usize::from(id)], Some(id)))
            .or(opening);
        if let Some((scene, active)) = change {
            self.apply(scene, active);
        }
        if self.armed {
            self.armed = false;
            self.progress.recording = true;
            self.progress.take = Some(Take {
                initial: self.override_scene(jam).unwrap_or_else(panel),
                ..Take::EMPTY
            });
        }
        let p = &mut self.progress;
        if p.recording
            && let Some(take) = &mut p.take
        {
            if take.bars == MAX_BARS {
                p.full = true;
                p.finished = true;
                p.recording = false;
                return change.map(|(scene, _)| scene);
            }
            p.take_bar = take.bars;
            take.bars = take.bars.saturating_add(1);
            take.set_launch(p.take_bar, manual);
            p.take_revision = p.take_revision.wrapping_add(1);
        }
        change.map(|(scene, _)| scene)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{instrument::Track, panel::Navigation, sequencer::PatternPlayer};
    use wavegraph_dsp::midi::MidiMessage;

    #[test]
    fn replace_queue_at_downbeat_preserves_other_phrases_and_live_keys() {
        let assignments = Navigation::INITIAL.assignments;
        let tracks = Track::rack(assignments);
        let mut seq = Sequencer::INITIAL;
        seq.transport.bpm = 120;
        // Two lanes switch. Lane two is muted. Lane four keeps its phrase.
        let desired = Scene::new(
            [Slot::KEYS[5].1, Slot::FIRST, Slot::KEYS[7].1, Slot::FIRST],
            [true, false, true, true],
        );
        seq.jam.song.scenes[2] = desired;
        seq.transport.toggle();
        let mut player = PatternPlayer::new((1000, 1));
        let available = [true, true, false, true]; // live keys own lane three
        let render = |p: &mut PatternPlayer, s: &Sequencer, frames, muted: &mut Option<usize>| {
            p.jam = s.jam;
            p.render(
                frames,
                s.transport,
                &tracks,
                available,
                |_, _| Ok(()),
                |ch, e| {
                    if ch == Channel::Two && e.message == MidiMessage::Control(123, 0) {
                        *muted = Some(e.frame);
                    }
                },
            )
            .expect("unbounded test sink");
        };
        let mut muted = None;
        render(&mut player, &seq, 1, &mut muted);
        seq.launch_scene(1, assignments);
        render(&mut player, &seq, 1000, &mut muted);
        seq.launch_scene(2, assignments);
        render(&mut player, &seq, 998, &mut muted);
        assert_eq!(seq.jam.pending(player.song_progress()), Some(2));
        assert!(muted.is_none());
        render(&mut player, &seq, 2, &mut muted);
        assert_eq!(muted, Some(1));
        assert_eq!(player.banks().map(|p| p.slot), desired.slots());
        assert_eq!(player.banks().map(|p| p.bar), [0, 1, 0, 1]);
        assert_eq!(player.enabled, [true, false, false, true]);
        seq.follow_song(player.song_progress(), assignments);
        assert_eq!(seq.scene(assignments), desired);
        assert_eq!(seq.jam.pending(player.song_progress()), None);
    }

    #[test]
    fn record_actual_launches_and_replay_the_opening_rack_on_each_wrap() {
        let assignments = Navigation::INITIAL.assignments;
        let mut seq = Sequencer::INITIAL;
        seq.enabled[0] = false;
        seq.store_scene(3, assignments);
        seq.enabled[1] = false;
        let opening = seq.scene(assignments);
        let mut player = Player::default();
        seq.record_take();
        assert!(!seq.can_save(player.progress));
        player.setup(&seq.jam, seq.transport, true);
        player.downbeat(&seq.jam, || opening);
        player.downbeat(&seq.jam, || opening); // no press for a whole bar
        seq.launch_scene(1, assignments);
        seq.launch_scene(3, assignments); // replaced before the boundary
        player.setup(&seq.jam, seq.transport, false);
        player.downbeat(&seq.jam, || opening);
        seq.record_take();
        player.setup(&seq.jam, seq.transport, false);
        seq.follow_song(player.progress, assignments);
        assert!(seq.can_save(player.progress));
        let take = seq.jam.song.take;
        assert_eq!(take.initial, opening);
        assert_eq!(take.bars, 3);
        assert_eq!(
            (take.launch(0), take.launch(1), take.launch(2)),
            (None, None, Some(3))
        );
        seq.lock_take(true);
        seq.transport.toggle();
        player.setup(&seq.jam, seq.transport, true);
        seq.transport.toggle();
        player.setup(&seq.jam, seq.transport, true);
        for scene in [opening, opening, seq.jam.song.scenes[3], opening] {
            player.downbeat(&seq.jam, || opening);
            assert_eq!(player.progress.scene, scene);
            assert!(player.progress.playing_take);
        }
        assert_eq!(player.progress.take_bar, 0);
    }

    #[test]
    fn replacing_a_take_during_playback_keeps_the_edit_cursor_in_range() {
        let mut seq = Sequencer::INITIAL;
        seq.jam.song.take.bars = 16;
        seq.take_bar = 12;
        seq.transport.toggle();
        let take = Take {
            bars: 3,
            ..Take::EMPTY
        };
        let progress = Progress {
            take_revision: 1,
            take: Some(take),
            ..Progress::default()
        };
        seq.follow_song(progress, Navigation::INITIAL.assignments);
        assert!(seq.transport.playing());
        assert_eq!(seq.take_bar, 2);
        assert_eq!(seq.jam.song.take, take);
    }

    #[test]
    fn stopping_cancels_pending_launch_and_finishes_or_disarms_take() {
        let assignments = Navigation::INITIAL.assignments;
        let mut seq = Sequencer::INITIAL;
        let mut player = Player::default();
        seq.record_take();
        player.setup(&seq.jam, seq.transport, true);
        seq.launch_scene(2, assignments);
        seq.transport.toggle();
        player.setup(&seq.jam, seq.transport, true);
        seq.follow_song(player.progress, assignments);
        assert_eq!(seq.jam.song.take.bars, 0);
        assert_eq!(seq.jam.pending(player.progress), None);
        assert!(!seq.jam.recording);
        assert!(seq.can_save(player.progress));
        seq.record_take();
        player.setup(&seq.jam, seq.transport, true);
        let panel = seq.scene(assignments);
        for _ in 0..=MAX_BARS {
            player.downbeat(&seq.jam, || panel);
        }
        seq.follow_song(player.progress, assignments);
        assert_eq!(seq.jam.song.take.bars, MAX_BARS);
        assert!(player.progress.full);
        assert!(!seq.jam.recording);
    }

    #[test]
    fn locked_live_override_wins_then_rejoins_on_the_next_recorded_launch() {
        let mut seq = Sequencer::INITIAL;
        let assignments = Navigation::INITIAL.assignments;
        let opening = seq.jam.song.scenes[0];
        seq.jam.song.take = Take {
            initial: opening,
            bars: 4,
            ..Take::EMPTY
        };
        seq.jam.song.take.set_launch(1, Some(1));
        seq.jam.song.take.set_launch(3, Some(2));
        seq.transport.toggle();
        seq.launch_scene(3, assignments); // was queued in FREE
        seq.lock_take(true);
        let mut player = Player::default();
        player.setup(&seq.jam, seq.transport, true);
        player.downbeat(&seq.jam, || opening);
        assert_eq!(player.progress.active, Some(0));
        seq.launch_scene(3, assignments);
        player.setup(&seq.jam, seq.transport, false);
        for id in [3, 3, 2, 0] {
            player.downbeat(&seq.jam, || opening);
            assert_eq!(player.progress.active, Some(id));
        }
        assert_eq!(seq.jam.song.take.launch(1), Some(1));
        seq.launch_scene(1, assignments);
        seq.lock_take(false);
        player.setup(&seq.jam, seq.transport, false);
        player.downbeat(&seq.jam, || opening);
        assert_eq!(player.progress.active, Some(0));
    }

    #[test]
    fn song_encoding_checks_every_nibble_and_byte_count() {
        let mut song = Song::INITIAL;
        song.take.bars = 3;
        song.take.set_launch(0, Some(1));
        song.take.set_launch(2, Some(3));
        let mut bytes = [0; 27];
        let n = song.encode(&mut bytes).expect("song buffer");
        assert_eq!(Song::decode(&bytes[..n]), Some(song));
        assert_eq!(Song::decode(&bytes[..n - 1]), None);
        bytes[n - 1] = 0x03; // contains an event past the final bar
        assert_eq!(Song::decode(&bytes[..n]), None);
        bytes[n - 1] = 0xf4;
        assert_eq!(Song::decode(&bytes[..n]), None);
        bytes[10] = 33;
        assert_eq!(Song::decode(&bytes), None);
    }
}
