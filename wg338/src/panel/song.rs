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
    pub(super) launches: [u8; PAGE as usize],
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
        Self {
            first,
            bars,
            cells,
            launches: [0; PAGE as usize],
        }
    }
}

impl RackLayout {
    pub(super) fn song_cell(&self, column: usize) -> Bounds {
        Bounds::new(
            self.page_key(false).x + 26. + 26. * column as f32,
            self.scene_row().centered_y(33.),
            24.,
            33.,
        )
    }

    fn edit_lane(&self, track: usize) -> Bounds {
        Bounds::new(
            951. + 72. * track as f32,
            self.step_inspector().centered_y(32.),
            69.,
            32.,
        )
    }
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
    pub(super) fn bar_edits(&self, editor: &Editor) -> Option<(u8, [Option<u8>; 4])> {
        let bar = self.sync.edit_bar?;
        let events = editor.take_events();
        let slots = self.voice_nodes().map(|node| {
            events
                .launches
                .binary_search_by_key(&(bar, node), |e| (e.bar, e.node))
                .ok()
                .map(|i| events.launches[i].slot)
        });
        Some((bar, slots))
    }

    pub(super) fn draw_bar_edits(&self, c: &mut impl super::Canvas, editor: &Editor) -> bool {
        let Some((bar, slots)) = self.bar_edits(editor) else {
            return false;
        };
        let strip = self.layout.step_inspector();
        c.text(
            897.,
            strip.centered_y(13.),
            12.,
            &format!("BAR {:02}", bar + 1),
            0xffab6f,
        );
        for (t, label) in ["303 A", "303 B", "808", "909"].into_iter().enumerate() {
            let b = self.layout.edit_lane(t);
            c.rect(b.x, b.y, b.width, b.height, 0x171b1a);
            c.centered_text(b.x + b.width * 0.5, b.y + 1., 10., label, 0xabb4ae);
            let value = slots[t].map_or_else(|| "HOLD".to_owned(), |s| format!("{:02}", s + 1));
            c.centered_text(b.x + b.width * 0.5, b.y + 15., 12., &value, 0xeff2ed);
            c.text(b.x + 3., b.y + 14., 13., "-", 0x8fcabb);
            c.text(b.x + b.width - 12., b.y + 14., 13., "+", 0x8fcabb);
        }
        true
    }

    pub(super) fn press_song_bar(&mut self, x: f32, y: f32, editor: &mut Editor) -> bool {
        if self.sync.source != Source::Song || !editor.can_save_arrangement() {
            return false;
        }
        let bars = self.take_bars(editor);
        if let Some(i) = (0..usize::from(PAGE)).find(|&i| self.layout.song_cell(i).contains(x, y)) {
            let bar = self.sync.page * PAGE + i as u8;
            if bar < bars {
                self.sync.edit_bar = (self.sync.edit_bar != Some(bar)).then_some(bar);
            }
            return true;
        }
        let Some((bar, slots)) = self.bar_edits(editor) else {
            return false;
        };
        if self.file_revision().1.is_some() {
            return false;
        }
        let Some(t) = (0..4).find(|&t| self.layout.edit_lane(t).contains(x, y)) else {
            return false;
        };
        let b = self.layout.edit_lane(t);
        let forwards = x >= b.x + b.width * 0.5;
        let mut events = (*editor.take_events()).clone();
        let node = self.voice_nodes()[t];
        let next = match slots[t] {
            _ if (b.x + 17. ..b.x + b.width - 17.).contains(&x) => None,
            None => {
                let current = editor
                    .arrangement()
                    .and_then(|s| events.lane_at(&s, bar, node))
                    .map_or(0, |(l, _)| l.slot);
                Some(if forwards {
                    (current + 1) % 16
                } else {
                    (current + 15) % 16
                })
            }
            Some(15) if forwards => None,
            Some(0) if !forwards => None,
            Some(n) => Some(if forwards { n + 1 } else { n - 1 }),
        };
        events.edit_launch(bar, node, next);
        self.error = editor.set_take_events(events).err().map(|e| e.to_string());
        true
    }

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
            let mut page = editor.arrangement().map_or_else(
                || SongPage::new(&self.sync.bank.song, self.sync.page),
                |song| SongPage::new(&song, self.sync.page),
            );
            let data = editor.take_events();
            let nodes = self.voice_nodes();
            let start = data.launches.partition_point(|l| l.bar < page.first);
            for launch in data.launches[start..]
                .iter()
                .take_while(|l| l.bar < page.first + PAGE)
            {
                if let Some(t) = nodes.iter().position(|&n| n == launch.node) {
                    page.launches[usize::from(launch.bar - page.first)] |= 1 << t;
                }
            }
            page
        })
    }

    pub(super) fn select_source(&mut self, source: Source, editor: &mut Editor) -> io::Result<()> {
        self.prepare_song(editor)?;
        editor.follow_take(source == Source::Song)?;
        self.sync.source = source;
        self.sync.edit_bar = None;
        Ok(())
    }

    pub(super) fn record_song(&mut self, editor: &mut Editor) -> io::Result<()> {
        self.prepare_song(editor)?;
        editor.record_over_take()?;
        self.sync.source = Source::Song;
        self.sync.edit_bar = None;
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

#[cfg(test)]
mod performance_tests {
    use super::*;
    use crate::panel::{RECORD, project::Project};
    use wavegraph::{MidiCommand, OutputMode, RACK_3389, Session};
    use wavegraph_303::{Message, Parameter, ui::rack};

    fn advance(
        session: &mut Session,
        editor: &mut Editor,
        panel: &mut Panel,
        step: u64,
    ) -> io::Result<()> {
        for _ in 0..4000 {
            session.render_block()?;
            let state = editor.playback();
            panel.sync_playback(editor, &state);
            if state.step.is_some_and(|s| s >= step) {
                return Ok(());
            }
        }
        Err(io::Error::other("transport did not reach test step"))
    }

    fn tap(panel: &mut Panel, editor: &mut Editor, b: Bounds) {
        panel.press(b.x + b.width / 2., b.y + b.height / 2., false, editor);
        panel.release();
        assert_eq!(panel.error, None);
    }

    #[test]
    fn record_one_drum_and_a_fine_bass_sweep_then_repair_one_bar() -> io::Result<()> {
        let (mut session, mut editor) = Session::with_track_banks(
            wavegraph::compile(RACK_3389)?,
            300,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        tap(&mut panel, &mut editor, RECORD);
        advance(&mut session, &mut editor, &mut panel, 2)?;
        let node = panel.voice_nodes()[0];
        let kit = panel.voice_nodes()[3];
        let index = rack::DIALS
            .iter()
            .position(|&(_, p)| p == Parameter::Cutoff)
            .expect("bound test instrument and take");
        let dial = panel.artwork.bass_dial(0, index);
        let (x, y) = panel
            .layout
            .face_fit(0)
            .to_surface(dial.center.0.into(), dial.center.1.into());
        let (x, y) = (x as f32, y as f32);
        panel.press(x, y, false, &mut editor);
        panel.drag(x, y - 7., true, &mut editor);
        advance(&mut session, &mut editor, &mut panel, 6)?;
        panel.drag(x, y - 16., true, &mut editor);
        if let Some(edit) = panel.release() {
            panel.dial_edit(&editor, edit);
        }
        let layout = panel.layout();
        tap(&mut panel, &mut editor, layout.bank_key(3, 2));
        tap(&mut panel, &mut editor, layout.bank_key(3, 4));
        assert_eq!(editor.selected_slot(kit), Some(4));
        advance(&mut session, &mut editor, &mut panel, 17)?;
        assert_eq!(
            editor
                .playback()
                .slot(kit)
                .expect("bound test instrument and take")
                .slot,
            4
        );
        advance(&mut session, &mut editor, &mut panel, 34)?;
        tap(&mut panel, &mut editor, RECORD);
        for _ in 0..8 {
            session.render_block()?;
        }
        editor.control().send(MidiCommand::Stop)?;
        for _ in 0..8 {
            session.render_block()?;
        }
        let state = editor.playback();
        panel.sync_playback(&mut editor, &state);
        let data = editor.take_events();
        assert_eq!(
            editor
                .arrangement()
                .expect("bound test instrument and take")
                .take
                .bars,
            3
        );
        assert_eq!(
            data.launches,
            [wavegraph::BarLaunch {
                bar: 1,
                node: kit,
                slot: 4
            }]
        );
        let lane = &data.motion[0];
        assert_eq!(data.motion.len(), 1);
        assert_eq!((lane.node, lane.parameter), (node, Parameter::Cutoff));
        assert_eq!(lane.points.len(), 2);
        assert!(lane.points[0].tick < lane.points[1].tick);
        assert!(matches!(lane.points[1].setting, Message::CutoffHz(_)));
        let project = panel.project(&editor)?;
        let mut reopened = project.open(OutputMode::Headless)?;
        assert_eq!(*reopened.editor.take_events(), *data);
        let mut recorded_audio = Vec::new();
        super::super::project::export(&project, &mut recorded_audio)?;
        let mut static_controls = (*data).clone();
        static_controls.motion.clear();
        reopened.editor.set_take_events(static_controls)?;
        let mut static_audio = Vec::new();
        super::super::project::export(
            &reopened.panel.project(&reopened.editor)?,
            &mut static_audio,
        )?;
        assert_eq!(static_audio.len(), recorded_audio.len());
        assert!(
            static_audio[44..] != recorded_audio[44..],
            "the recorded sweep reaches the WAV"
        );
        let bar = panel.layout.song_cell(1);
        tap(&mut panel, &mut editor, bar);
        let b = panel.layout.edit_lane(3);
        panel.press(b.x + b.width - 3., b.y + 12., false, &mut editor);
        let edited = editor.take_events();
        assert_eq!(
            edited.launches,
            [wavegraph::BarLaunch {
                bar: 1,
                node: kit,
                slot: 5
            }]
        );
        assert_eq!(edited.motion, data.motion);
        let mut legacy = project.0;
        assert_eq!(legacy[8..10], 2_u16.to_le_bytes());
        let tail_len = {
            let mut w = crate::panel::project::wire::Writer::default();
            super::super::project::write_events_for_test(&mut w, &data, panel.voice_nodes())?;
            w.0.len()
        };
        legacy.truncate(legacy.len() - tail_len);
        legacy[8..10].copy_from_slice(&1_u16.to_le_bytes());
        assert!(
            Project(legacy)
                .open(OutputMode::Headless)?
                .editor
                .take_events()
                .launches
                .is_empty()
        );
        editor.set_track_303_parameter(crate::patterns::TRACKS[0], Message::CutoffHz(1234.567))?;
        editor.control().send(MidiCommand::Play)?;
        advance(&mut session, &mut editor, &mut panel, 0)?;
        assert_eq!(
            editor
                .playback()
                .bass_performance(node)
                .expect("bass feedback")
                .base()
                .message(Parameter::Cutoff),
            lane.initial.expect("opening sound")
        );
        advance(&mut session, &mut editor, &mut panel, 10)?;
        assert_eq!(
            editor
                .playback()
                .bass_performance(node)
                .expect("bound test instrument and take")
                .base()
                .message(Parameter::Cutoff),
            lane.points[1].setting
        );
        advance(&mut session, &mut editor, &mut panel, 17)?;
        assert_eq!(
            editor
                .playback()
                .slot(kit)
                .expect("bound test instrument and take")
                .slot,
            5
        );
        assert_eq!(
            editor
                .playback()
                .slot(panel.voice_nodes()[2])
                .expect("bound test instrument and take")
                .slot,
            0
        );
        Ok(())
    }
}
