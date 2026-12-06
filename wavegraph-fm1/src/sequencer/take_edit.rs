//! Bar-level editing of a recorded scene performance.

use super::{Sequencer, song::MAX_BARS};

impl Sequencer {
    pub(crate) fn edit_take(
        &mut self,
        bar_delta: i8,
        move_delta: i8,
        scene_delta: i8,
        length_delta: i8,
        clear: bool,
    ) {
        let take = &mut self.jam.song.take;
        if self.transport.playing() || take.bars == 0 {
            return;
        }
        let before = *take;
        if length_delta != 0 {
            take.resize(
                take.bars
                    .saturating_add_signed(length_delta)
                    .clamp(1, MAX_BARS),
            );
        }
        let last = take.bars.saturating_sub(1);
        self.take_bar = self.take_bar.saturating_add_signed(bar_delta).min(last);
        if move_delta != 0
            && let Some(scene) = take.launch(self.take_bar)
        {
            let destination = self.take_bar.saturating_add_signed(move_delta).min(last);
            if take.launch(destination).is_none() {
                take.set_launch(self.take_bar, None);
                take.set_launch(destination, Some(scene));
                self.take_bar = destination;
            }
        }
        if clear {
            take.set_launch(self.take_bar, None);
        } else if scene_delta != 0 {
            let scene = match take.launch(self.take_bar) {
                Some(scene) => scene.saturating_add_signed(scene_delta).min(3),
                None if scene_delta > 0 => 0,
                None => 3,
            };
            take.set_launch(self.take_bar, Some(scene));
        }
        if *take != before {
            self.save.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::save::SaveStatus;

    #[test]
    fn moving_and_clearing_a_launch_preserves_its_neighbours() {
        let mut seq = Sequencer::INITIAL;
        seq.jam.song.take.bars = 8;
        seq.jam.song.take.set_launch(2, Some(1));
        seq.jam.song.take.set_launch(6, Some(3));
        seq.edit_take(2, 4, 0, 0, false);
        assert_eq!(seq.take_bar, 2);
        assert_eq!(seq.save, SaveStatus::Clean);
        seq.edit_take(0, 2, 0, 0, false);
        assert_eq!(seq.take_bar, 4);
        assert_eq!(seq.jam.song.take.launch(2), None);
        assert_eq!(seq.jam.song.take.launch(4), Some(1));
        assert_eq!(seq.save, SaveStatus::Changed);
        seq.edit_take(0, 0, 1, 0, false);
        assert_eq!(seq.jam.song.take.launch(4), Some(2));
        seq.edit_take(0, 0, 0, 0, true);
        assert_eq!(seq.jam.song.take.launch(4), None);
        assert_eq!(seq.jam.song.take.launch(6), Some(3));
    }

    #[test]
    fn shortening_clamps_the_cursor_and_extending_adds_hold_bars() {
        let mut seq = Sequencer::INITIAL;
        seq.jam.song.take.bars = 8;
        seq.jam.song.take.set_launch(7, Some(3));
        seq.edit_take(7, 0, 0, 0, false);
        seq.edit_take(0, 0, 0, -4, false);
        assert_eq!(seq.take_bar, 3);
        assert_eq!(seq.jam.song.take.bars, 4);
        seq.edit_take(0, 0, 0, 4, false);
        assert_eq!(seq.jam.song.take.launch(7), None);
        let before = seq;
        seq.transport.toggle();
        seq.edit_take(1, 0, 1, 1, false);
        assert_eq!(seq.jam.song, before.jam.song);
        assert_eq!(seq.take_bar, before.take_bar);
    }
}
