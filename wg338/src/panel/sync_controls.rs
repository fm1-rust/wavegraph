use super::song::{PAGE, Source};
use super::{Bounds, Panel, RackLayout};
use crate::sync::{Bank, Direction, Job, Outcome, host_scene};
use std::io;
use wavegraph::Editor;
use wavegraph_patterns::bank::Scene;
use wavegraph_sequencer::song::LoopBars;

pub(super) const SEND: Bounds = Bounds::new(944., 0., 132., 27.);
pub(super) const RECEIVE: Bounds = Bounds::new(1082., 0., 163., 27.);

impl RackLayout {
    fn scene_row_key(&self, left: f32, width: f32) -> Bounds {
        Bounds::new(left, self.scene_row().centered_y(27.), width, 27.)
    }

    pub(super) fn scene_key(&self, i: usize) -> Bounds {
        self.scene_row_key(133. + 34. * i as f32, 31.)
    }

    pub(super) fn store_key(&self) -> Bounds {
        self.scene_row_key(75., 53.)
    }

    pub(super) fn lane_key(&self, i: usize) -> Bounds {
        self.scene_row_key(334. + 53. * i as f32, 48.)
    }
}

pub(super) struct SyncControls {
    pub(super) bank: Bank,
    pub(super) enabled: [bool; 4],
    pub(super) connected: bool,
    pub(super) direction: Option<Direction>,
    pub(super) job: Option<Job>,
    pub(super) status: String,
    pub(super) received_take: bool,
    pub(super) performance: Option<wavegraph::ArrangementPlayback>,
    pub(super) source: Source,
    pub(super) loop_enabled: bool,
    pub(super) loop_bars: LoopBars,
    pub(super) page: u8,
    pub(super) edit_bar: Option<u8>,
}
impl Default for SyncControls {
    fn default() -> Self {
        Self {
            bank: Bank::default(),
            enabled: [true; 4],
            connected: false,
            direction: None,
            job: None,
            status: String::new(),
            received_take: false,
            performance: None,
            source: Source::Pattern,
            loop_enabled: false,
            loop_bars: LoopBars::WHOLE,
            page: 0,
            edit_bar: None,
        }
    }
}

impl Panel {
    pub(crate) fn set_fm1_connected(&mut self, connected: bool) {
        self.sync.connected = connected;
        self.sync.status.clear();
    }

    pub(super) fn ensure_arrangement(&self, editor: &mut Editor) -> io::Result<()> {
        if editor.arrangement().is_none() {
            editor.set_arrangement(self.sync.bank.arrangement(self.voice_nodes())?)?;
        }
        Ok(())
    }

    pub(super) fn sync_arrangement(
        &mut self,
        editor: &mut Editor,
        playback: &wavegraph::Playback,
    ) -> bool {
        let state = playback
            .arrangement
            .filter(|state| Some(state.generation) == editor.arrangement_generation());
        let followed = editor.follow_arrangement(playback);
        let changed = self.sync.performance != state || followed.is_some();
        let previous = core::mem::replace(&mut self.sync.performance, state);
        if let Some(state) = state {
            if let Some(scene) = followed {
                for (i, node) in self.voice_nodes().into_iter().enumerate() {
                    if let Some(lane) = scene.lanes().iter().find(|lane| lane.node == node) {
                        self.sync.enabled[i] = lane.enabled;
                    }
                }
            }
            if state.progress.take().is_some() {
                self.sync.received_take = true;
            }
            let active_page = |p: wavegraph::ArrangementPlayback| {
                (p.progress.recording || p.progress.playing_take)
                    .then_some(p.progress.take_bar / PAGE)
            };
            if let Some(page) = active_page(state)
                && Some(page) != previous.and_then(active_page)
            {
                self.sync.page = page;
            }
        }
        changed
    }
    pub(super) fn voice_nodes(&self) -> [u8; 4] {
        self.tracks.each_ref().map(|t| t.binding.voice)
    }
    pub(super) fn current_scene(&self, editor: &Editor) -> Scene {
        let slots = self
            .voice_nodes()
            .map(|n| editor.selected_slot(n).unwrap_or(0));
        Scene::new(slots, self.sync.enabled).expect("factory slot")
    }

    pub(super) fn recall(&mut self, editor: &mut Editor, scene: Scene) -> io::Result<()> {
        let slots = scene.slots();
        let enabled = scene.enabled();
        let lanes = core::array::from_fn::<_, 4, _>(|i| wavegraph::TrackSceneLane {
            track: self.tracks[i].binding.id,
            slot: slots[i],
            enabled: enabled[i],
        });
        editor.launch_track_scene(lanes)?;
        self.sync.enabled = enabled;
        self.files.manual_scene = Some(scene);
        if !self.playing {
            for (i, lane) in lanes.into_iter().enumerate() {
                self.show_bank(editor, i, lane.slot, 0);
            }
        }
        Ok(())
    }
    pub(super) fn sync_press(&mut self, x: f32, y: f32, shift: bool, editor: &mut Editor) -> bool {
        if self.sync.direction == Some(Direction::Receive) {
            return true;
        }
        if self.press_song_bar(x, y, editor) {
            return true;
        }
        if self.layout.store_key().contains(x, y) {
            self.destination = (self.destination != Some(super::banks::Destination::Scene))
                .then_some(super::banks::Destination::Scene);
            return true;
        }
        if let Some(i) = (0..4).find(|&i| self.layout.scene_key(i).contains(x, y)) {
            let result = self.ensure_arrangement(editor).and_then(|()| {
                if shift || self.destination == Some(super::banks::Destination::Scene) {
                    let packed = self.current_scene(editor);
                    editor.store_arrangement_scene(
                        i as u8,
                        host_scene(self.voice_nodes(), packed)?,
                    )?;
                    self.sync.bank.song.scenes[i] = packed;
                    self.destination = None;
                } else {
                    editor.launch_arrangement_scene(i as u8)?;
                    let packed = self.sync.bank.song.scenes[i];
                    self.sync.enabled = packed.enabled();
                    self.files.manual_scene = Some(packed);
                }
                Ok(())
            });
            if let Err(e) = result {
                self.error = Some(e.to_string());
            }
            return true;
        }
        if let Some(i) = (0..4).find(|&i| self.layout.lane_key(i).contains(x, y)) {
            let current = self.current_scene(editor);
            let mut enabled = current.enabled();
            enabled[i] = !enabled[i];
            if let Err(e) = self.recall(
                editor,
                Scene::new(current.slots(), enabled).expect("factory slot"),
            ) {
                self.error = Some(e.to_string());
            }
            return true;
        }
        if super::RECORD.contains(x, y) {
            if let Err(e) = self.record_song(editor) {
                self.error = Some(e.to_string());
            }
            return true;
        }
        if super::SOURCE_SWITCH.contains(x, y) {
            let next = match self.sync.source {
                Source::Pattern => Source::Song,
                Source::Song => Source::Pattern,
            };
            if let Err(e) = self.select_source(next, editor) {
                self.error = Some(e.to_string());
            }
            return true;
        }
        if self.layout.loop_latch().contains(x, y) {
            if let Err(e) = self.set_loop(!self.sync.loop_enabled, self.sync.loop_bars, editor) {
                self.error = Some(e.to_string());
            }
            return true;
        }
        for source in Source::ALL {
            if self.layout.source_key(source).contains(x, y) {
                if let Err(e) = self.select_source(source, editor) {
                    self.error = Some(e.to_string());
                }
                return true;
            }
        }
        for next in [false, true] {
            if self.layout.page_key(next).contains(x, y)
                && let Some(page) = self.song_page(editor)
                && page.bars > PAGE
            {
                self.sync.page = if next {
                    (page.first / PAGE + 1).min((page.bars - 1) / PAGE)
                } else {
                    (page.first / PAGE).saturating_sub(1)
                };
                return true;
            }
        }
        if !self.sync.connected || self.files.busy {
            return false;
        }
        let direction = if self.layout.sync_button(SEND).contains(x, y) {
            Direction::Send
        } else if self.layout.sync_button(RECEIVE).contains(x, y) {
            Direction::Receive
        } else {
            return false;
        };
        if self.sync.direction.is_some() {
            return true;
        }
        if !editor.can_save_arrangement() {
            self.sync.status = "Finish recording before transferring a bank".into();
            return true;
        }
        if direction == Direction::Receive && self.playing {
            self.sync.status = "Pause WG-338 before receiving a bank".into();
            return true;
        }
        let job = match direction {
            Direction::Receive => Job::Receive,
            Direction::Send => match self.sync.bank.capture(editor, self.voice_nodes()) {
                Ok(bank) => Job::Send(bank, self.sync.received_take),
                Err(e) => {
                    self.sync.status = e.to_string();
                    return true;
                }
            },
        };
        self.sync.job = Some(job);
        self.sync.direction = Some(direction);
        self.sync.status = "Finding FM-1…".into();
        true
    }
    pub(crate) fn take_sync_job(&mut self) -> Option<Job> {
        self.sync.job.take()
    }
    pub(crate) fn sync_progress(&mut self, n: u8) {
        self.sync.status = match self.sync.direction {
            Some(Direction::Send) => format!("Sending bank    {n}%"),
            Some(Direction::Receive) => format!("Receiving bank    {n}%"),
            None => return,
        };
    }
    pub(crate) fn sync_finished(&mut self, result: Result<Outcome, String>, editor: &mut Editor) {
        self.sync.direction = None;
        self.sync.status = match result {
            Ok(Outcome::Unchanged) => "The saved FM-1 bank already matches".into(),
            Ok(Outcome::Sent) => "Saved on FM-1".into(),
            Ok(Outcome::Received(bank)) => {
                if let Err(e) = bank.apply(editor, self.voice_nodes()) {
                    e.to_string()
                } else {
                    self.sync.bank = bank;
                    self.files.manual_scene = Some(self.current_scene(editor));
                    self.destination = None;
                    self.undo_copy = None;
                    self.sync.received_take = true;
                    self.sync.page = 0;
                    self.sync.edit_bar = None;
                    self.sync.performance = None;
                    // Receiving a bank installs a fresh, stopped arrangement.
                    self.sync.source = Source::Pattern;
                    self.sync.loop_enabled = false;
                    self.sync.loop_bars = LoopBars::WHOLE;
                    "Received rack patterns, 4 scenes, and the performance take".into()
                }
            }
            Err(error) if !self.sync.connected => {
                self.error = Some(error);
                String::new()
            }
            Err(error) => error,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, OutputMode, RACK_3389};

    #[test]
    fn store_and_recall_four_distinct_slots_with_lane_mutes() -> io::Result<()> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        // An invalid lane must not launch the valid prefix of the scene.
        let before = panel.current_scene(&editor);
        let lane = wavegraph::TrackSceneLane {
            track: crate::patterns::TRACKS[0],
            slot: 7,
            enabled: true,
        };
        let unknown = wavegraph::TrackId::new(5).expect("one-based track");
        for invalid in [
            lane,
            wavegraph::TrackSceneLane {
                track: unknown,
                ..lane
            },
        ] {
            assert_eq!(
                editor
                    .launch_track_scene([lane, invalid])
                    .expect_err("invalid scene")
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(panel.current_scene(&editor), before);
        }
        let scene = Scene::new([15, 8, 11, 7], [false, true, false, true]).expect("valid scene");
        panel.recall(&mut editor, scene)?;
        let key = panel.layout.scene_key(3);
        assert!(panel.press(key.x + 1., key.y + 1., true, &mut editor));
        panel.recall(
            &mut editor,
            Scene::new([0; 4], [true; 4]).expect("first slots"),
        )?;
        panel.set_shell_size(1900., 1400.);
        let short = panel.layout();
        let key = short.scene_key(3);
        assert!(panel.press(key.x + 1., key.y + 1., false, &mut editor));
        assert_eq!(panel.current_scene(&editor), scene);
        assert_eq!(panel.sync.enabled, [false, true, false, true]);
        let send = short.sync_button(SEND);
        let receive = short.sync_button(RECEIVE);
        let disconnected = panel.performance_state(&editor);
        for key in [send, receive] {
            assert!(!panel.press(key.x + 1., key.y + 1., false, &mut editor));
            assert!(panel.take_sync_job().is_none());
        }
        panel.set_fm1_connected(true);
        assert!(disconnected != panel.performance_state(&editor));
        assert!(panel.press(send.x + 1., send.y + 1., false, &mut editor));
        assert!(matches!(panel.take_sync_job(), Some(Job::Send(_, false))));
        panel.sync_finished(Ok(Outcome::Unchanged), &mut editor);
        assert!(panel.press(receive.x + 1., receive.y + 1., false, &mut editor));
        assert!(matches!(panel.take_sync_job(), Some(Job::Receive)));
        panel.set_fm1_connected(false);
        panel.sync_finished(Err("Cable disconnected".into()), &mut editor);
        assert_eq!(panel.error.as_deref(), Some("Cable disconnected"));
        assert!(!panel.press(receive.x + 1., receive.y + 1., false, &mut editor));
        panel.set_fm1_connected(true);
        assert!(panel.press(receive.x + 1., receive.y + 1., false, &mut editor));
        assert!(matches!(panel.take_sync_job(), Some(Job::Receive)));
        host.shutdown()
    }
}
