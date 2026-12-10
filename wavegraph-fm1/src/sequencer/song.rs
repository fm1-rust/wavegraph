//! FM-1 scene snapshots and persistence for the shared arrangement player.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Bit offsets are bounded by four channels and 32 bars."
)]
use super::{Sequencer, Transport, pattern::Slot};
use crate::panel::{Assignment, CHANNELS, Channel};
use core::ops::{Deref, DerefMut};
use wavegraph_sequencer::song as shared;

pub(crate) use shared::MAX_BARS;
pub(crate) use wavegraph_patterns::fm1::{Scene, Song};
pub(crate) type Jam = shared::Jam<Scene>;
pub(crate) type Progress = shared::Progress<Scene>;

pub(super) fn scene(slots: [Slot; CHANNELS], enabled: [bool; CHANNELS]) -> Scene {
    Scene::new(slots.map(Slot::index), enabled).expect("valid FM-1 slots")
}

pub(super) fn slots(scene: Scene) -> [Slot; CHANNELS] {
    scene.slots().map(Slot::at)
}

impl Sequencer {
    fn scene(&self, assignments: [Assignment; CHANNELS]) -> Scene {
        scene(
            Channel::ALL.map(|c| self.slot(c, assignments[c.index()].part)),
            self.enabled,
        )
    }

    fn apply_scene(&mut self, scene: Scene, assignments: [Assignment; CHANNELS]) {
        let slots = slots(scene);
        for channel in Channel::ALL {
            self.selected[assignments[channel.index()].part as usize]
                .set(channel, slots[channel.index()]);
        }
        self.enabled = scene.enabled();
    }

    pub(crate) fn launch_scene(&mut self, id: u8, assignments: [Assignment; CHANNELS]) {
        let Some(scene) = self.jam.launch(id, self.transport.generation) else {
            return;
        };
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
        if !self.jam.recording && !self.transport.playing() {
            self.transport.toggle();
        }
        self.jam.record(self.transport.generation);
    }

    pub(crate) fn lock_take(&mut self, locked: bool) {
        self.jam.lock(locked);
    }

    pub(crate) fn follow_song(&mut self, progress: Progress, assignments: [Assignment; CHANNELS]) {
        let feedback = self.jam.follow(progress);
        if let Some(scene) = feedback.scene {
            self.apply_scene(scene, assignments);
        }
        if feedback.take_changed {
            self.take_bar = self.take_bar.min(self.jam.song.take.bars.saturating_sub(1));
            self.save.changed();
        }
    }

    pub(crate) fn can_save(&self, progress: Progress) -> bool {
        self.jam.can_save(progress)
    }
}

/// Adapts panel channel selections and transport to the shared player.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Player(shared::Player<Scene>);

impl Deref for Player {
    type Target = shared::Player<Scene>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Player {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Player {
    pub(super) fn setup(&mut self, jam: &Jam, transport: Transport, restart: bool) {
        self.0.setup(jam, transport.generation, restart);
    }

    pub(super) fn verify_active(
        &mut self,
        jam: &Jam,
        slots: [Slot; CHANNELS],
        enabled: [bool; CHANNELS],
    ) {
        self.0.verify_active(jam, scene(slots, enabled));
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
        let desired = scene(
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
        assert_eq!(player.banks().map(|p| p.slot), slots(desired));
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
            assert_eq!(player.progress.scene(), scene);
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
        let mut player = Player::default();
        seq.record_take();
        player.setup(&seq.jam, seq.transport, false);
        let scene = seq.scene(Navigation::INITIAL.assignments);
        for _ in 0..3 {
            player.downbeat(&seq.jam, || scene);
        }
        seq.record_take();
        player.setup(&seq.jam, seq.transport, false);
        let take = player.progress.take().expect("recorded take");
        seq.follow_song(player.progress, Navigation::INITIAL.assignments);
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
        seq.jam.song.take = shared::Take::new(opening);
        seq.jam.song.take.bars = 4;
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
}
