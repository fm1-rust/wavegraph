//! The transport source and the visible eight-bar page of a scene take.
use super::{Bounds, Editor, Panel, RackLayout};
use std::io;
use wavegraph_sequencer::song::{LoopBars, Scene, Song};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Source {
    #[default]
    Pattern,
    Song,
}

impl Source {
    pub(super) const ALL: [Self; 2] = [Self::Pattern, Self::Song];
}

pub(super) const PAGE: u8 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SongPage {
    pub(super) first: u8,
    pub(super) bars: u8,
    pub(super) cells: [&'static str; PAGE as usize],
}

impl SongPage {
    fn new<S: Scene>(song: &Song<S>, page: u8) -> Self {
        let bars = song.take.bars;
        let first = page.min(bars.saturating_sub(1) / PAGE) * PAGE;
        let cells = core::array::from_fn(|i| {
            let bar = first + i as u8;
            if bar >= bars {
                return "";
            }
            // Bar one can restore a rack snapshot that matches none of A-D.
            let scene = song.take.launch(bar).or_else(|| {
                (bar == 0)
                    .then(|| song.scenes.iter().position(|s| *s == song.take.initial))
                    .flatten()
                    .map(|i| i as u8)
            });
            scene.map_or(if bar == 0 { "*" } else { "-" }, |s| {
                ["A", "B", "C", "D"][usize::from(s)]
            })
        });
        Self { first, bars, cells }
    }
}

impl RackLayout {
    pub(super) fn page_key(&self, next: bool) -> Bounds {
        Bounds::new(
            if next { 794. } else { 556. },
            self.scene_row().centered_y(31.),
            22.,
            31.,
        )
    }
}

impl Panel {
    /// A fresh or received take uses the loop setting on the desktop transport.
    fn prepare_song(&self, editor: &mut Editor) -> io::Result<()> {
        self.ensure_arrangement(editor)?;
        editor.set_take_loop(self.sync.loop_enabled.then_some(self.sync.loop_bars))
    }

    pub(super) fn set_loop(
        &mut self,
        enabled: bool,
        bars: LoopBars,
        editor: &mut Editor,
    ) -> io::Result<()> {
        self.ensure_arrangement(editor)?;
        editor.set_take_loop(enabled.then_some(bars))?;
        self.sync.loop_enabled = enabled;
        self.sync.loop_bars = bars;
        Ok(())
    }

    pub(super) fn song_page(&self, editor: &Editor) -> Option<SongPage> {
        (self.sync.source == Source::Song).then(|| {
            editor.arrangement().map_or_else(
                || SongPage::new(&self.sync.bank.song, self.sync.page),
                |song| SongPage::new(&song, self.sync.page),
            )
        })
    }

    pub(super) fn select_source(&mut self, source: Source, editor: &mut Editor) -> io::Result<()> {
        self.prepare_song(editor)?;
        editor.follow_take(source == Source::Song)?;
        self.sync.source = source;
        Ok(())
    }

    pub(super) fn record_song(&mut self, editor: &mut Editor) -> io::Result<()> {
        self.prepare_song(editor)?;
        editor.record_over_take()?;
        self.sync.source = Source::Song;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::time::Duration;
    use std::time::Instant;
    use wavegraph::{ArrangementPlayback, Host, OutputMode, RACK_3389};

    #[test]
    fn bars_show_launches_holds_and_the_opening_rack() {
        let mut song = wavegraph_patterns::bank::Song::INITIAL;
        song.take.initial = song.scenes[2];
        song.take.bars = 10;
        song.take.set_launch(8, Some(3));
        assert_eq!(
            SongPage::new(&song, 0).cells,
            ["C", "-", "-", "-", "-", "-", "-", "-"]
        );
        assert_eq!(
            SongPage::new(&song, 3).cells,
            ["D", "-", "", "", "", "", "", ""]
        );
        song.take.initial = wavegraph_patterns::bank::Scene::new([15; 4], [false; 4])
            .expect("valid custom opening scene");
        assert_eq!(SongPage::new(&song, 0).cells[0], "*");
    }

    #[test]
    fn received_one_bar_take_leaves_a_long_pattern_alone_and_plays_once_in_song() -> io::Result<()>
    {
        fn wait(editor: &Editor, ready: impl Fn(&wavegraph::Playback) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(8);
            while !ready(&editor.playback()) {
                assert!(Instant::now() < deadline, "missing playback position");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            300,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        panel.set_loop(true, LoopBars::WHOLE, &mut editor)?;
        let mut bank = crate::sync::Bank::default();
        bank.song.take.bars = 1;
        panel.sync_finished(Ok(crate::sync::Outcome::Received(bank)), &mut editor);
        assert_eq!(editor.arrangement().expect("received take").take.bars, 1);
        assert_eq!(panel.sync.source, Source::Pattern);
        assert!(!panel.sync.loop_enabled);

        let bass = panel.tracks[0].binding.voice;
        let slot = editor.selected_slot(bass).expect("selected bass pattern");
        editor.set_slot_loop_steps(bass, slot, 64)?;
        editor.toggle_transport()?;
        wait(&editor, |p| p.slot(bass).is_some_and(|s| s.step >= 48));

        panel.select_source(Source::Song, &mut editor)?;
        wait(&editor, |p| {
            p.arrangement.is_some_and(|a| a.progress.playing_take)
        });
        wait(&editor, |p| p.step.is_none() && p.paused_step.is_none());
        host.shutdown()
    }

    #[test]
    fn source_keys_inspect_empty_song_and_record_without_a_window_update() -> io::Result<()> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        let pattern = panel.layout.source_key(Source::Pattern);
        let song = panel.layout.source_key(Source::Song);
        let tap = |panel: &mut Panel, editor: &mut Editor, key: Bounds| {
            assert!(panel.press(key.x + 1., key.y + 1., false, editor));
            assert_eq!(panel.error, None);
        };
        let wait = |editor: &Editor, ready: fn(ArrangementPlayback) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !editor.arrangement_playback().is_some_and(ready) {
                assert!(Instant::now() < deadline, "missing playback state");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        assert!(panel.song_page(&editor).is_none());
        tap(&mut panel, &mut editor, super::super::SOURCE_SWITCH);
        assert_eq!(panel.sync.source, Source::Song);
        tap(&mut panel, &mut editor, super::super::SOURCE_SWITCH);
        assert_eq!(panel.sync.source, Source::Pattern);
        tap(&mut panel, &mut editor, song);
        assert_eq!(panel.song_page(&editor).expect("song selected").bars, 0);
        assert_eq!(editor.playback().step, None);
        tap(&mut panel, &mut editor, pattern);
        tap(&mut panel, &mut editor, super::super::RECORD);
        assert_eq!(panel.sync.source, Source::Song);
        wait(&editor, |p| {
            p.recording && p.progress.take().is_some_and(|t| t.bars > 0)
        });
        tap(&mut panel, &mut editor, pattern);
        tap(&mut panel, &mut editor, song);
        tap(&mut panel, &mut editor, super::super::RECORD);
        wait(&editor, |p| {
            !p.recording && p.locked && p.recording_intent == 2
        });
        tap(&mut panel, &mut editor, pattern);
        wait(&editor, |p| !p.locked && !p.recording);
        tap(&mut panel, &mut editor, song);
        wait(&editor, |p| p.locked);
        tap(&mut panel, &mut editor, super::super::RECORD);
        wait(&editor, |p| {
            p.recording && !p.locked && p.recording_intent == 3
        });
        host.shutdown()
    }
}
