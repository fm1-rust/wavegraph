use super::{Bounds, Panel};
use crate::sync::{Bank, Direction, Job, Outcome, host_scene};
use std::io;
use wavegraph::Editor;
use wavegraph_patterns::fm1::Scene;

pub(super) const SEND: Bounds = Bounds::new(712., 752., 132., 27.);
pub(super) const RECEIVE: Bounds = Bounds::new(850., 752., 163., 27.);
pub(super) const RECORD: Bounds = Bounds::new(1029., 752., 54., 27.);
pub(super) const LOOP: Bounds = Bounds::new(1090., 752., 58., 27.);
pub(super) fn scene_key(i: usize) -> Bounds {
    Bounds::new(98. + 39. * i as f32, 752., 34., 27.)
}
pub(super) fn lane_key(i: usize) -> Bounds {
    Bounds::new(334. + 53. * i as f32, 752., 48., 27.)
}

pub(super) struct SyncControls {
    pub(super) bank: Bank,
    pub(super) enabled: [bool; 4],
    pub(super) direction: Option<Direction>,
    pub(super) job: Option<Job>,
    pub(super) status: String,
    received_take: bool,
    pub(super) performance: Option<wavegraph::ArrangementPlayback>,
}
impl Default for SyncControls {
    fn default() -> Self {
        Self {
            bank: Bank::default(),
            enabled: [true; 4],
            direction: None,
            job: None,
            status: String::new(),
            received_take: false,
            performance: None,
        }
    }
}

impl Panel {
    fn ensure_arrangement(&self, editor: &mut Editor) -> io::Result<()> {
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
        self.sync.performance = state;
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
        }
        changed
    }
    fn voice_nodes(&self) -> [u8; 4] {
        self.tracks.each_ref().map(|t| t.binding.voice)
    }
    pub(super) fn current_scene(&self, editor: &Editor) -> Scene {
        let slots = self
            .voice_nodes()
            .map(|n| editor.selected_slot(n).unwrap_or(0));
        Scene::new(slots, self.sync.enabled).expect("factory slot")
    }

    fn recall(&mut self, editor: &mut Editor, scene: Scene) -> io::Result<()> {
        let slots = scene.slots();
        let enabled = scene.enabled();
        let lanes = core::array::from_fn::<_, 4, _>(|i| wavegraph::TrackSceneLane {
            track: self.tracks[i].binding.id,
            slot: slots[i],
            enabled: enabled[i],
        });
        editor.launch_track_scene(lanes)?;
        self.sync.enabled = enabled;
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
        if let Some(i) = (0..4).find(|&i| self.layout.footer_bounds(scene_key(i)).contains(x, y)) {
            let result = self.ensure_arrangement(editor).and_then(|()| {
                if shift {
                    let packed = self.current_scene(editor);
                    editor.store_arrangement_scene(
                        i as u8,
                        host_scene(self.voice_nodes(), packed)?,
                    )?;
                    self.sync.bank.song.scenes[i] = packed;
                } else {
                    editor.launch_arrangement_scene(i as u8)?;
                    let packed = self.sync.bank.song.scenes[i];
                    self.sync.enabled = packed.enabled();
                }
                Ok(())
            });
            if let Err(e) = result {
                self.sync.status = e.to_string();
            }
            return true;
        }
        if let Some(i) = (0..4).find(|&i| self.layout.footer_bounds(lane_key(i)).contains(x, y)) {
            let current = self.current_scene(editor);
            let mut enabled = current.enabled();
            enabled[i] = !enabled[i];
            if let Err(e) = self.recall(
                editor,
                Scene::new(current.slots(), enabled).expect("factory slot"),
            ) {
                self.sync.status = e.to_string();
            }
            return true;
        }
        if self.layout.footer_right_bounds(RECORD).contains(x, y) {
            if let Err(e) = self
                .ensure_arrangement(editor)
                .and_then(|()| editor.record_take())
            {
                self.sync.status = e.to_string();
            }
            return true;
        }
        if self.layout.footer_right_bounds(LOOP).contains(x, y) {
            if let Err(e) = self
                .ensure_arrangement(editor)
                .and_then(|()| editor.toggle_take())
            {
                self.sync.status = e.to_string();
            }
            return true;
        }
        let direction = if self.layout.footer_right_bounds(SEND).contains(x, y) {
            Direction::Send
        } else if self.layout.footer_right_bounds(RECEIVE).contains(x, y) {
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
                    self.sync.received_take = true;
                    "Received rack patterns, 4 scenes, and the performance take".into()
                }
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
        let master = panel.layout().master_fx();
        assert!(panel.press(master.x + 1., master.y + 1., false, &mut editor));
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
        let key = scene_key(3);
        assert!(panel.press(key.x + 1., key.y + 1., true, &mut editor));
        panel.recall(
            &mut editor,
            Scene::new([0; 4], [true; 4]).expect("first slots"),
        )?;
        // Shorten the rack between store and recall. The scenes and transfer
        // buttons follow the footer in the compact rack.
        panel.set_view(crate::panel::RackView::STRIPS);
        let short = panel.layout();
        let key = short.footer_bounds(key);
        assert!(panel.press(key.x + 1., key.y + 1., false, &mut editor));
        assert_eq!(panel.current_scene(&editor), scene);
        assert_eq!(panel.sync.enabled, [false, true, false, true]);
        let send = short.footer_right_bounds(SEND);
        assert!(panel.press(send.x + 1., send.y + 1., false, &mut editor));
        assert!(matches!(panel.take_sync_job(), Some(Job::Send(_, false))));
        panel.sync_finished(Ok(Outcome::Unchanged), &mut editor);
        let receive = short.footer_right_bounds(RECEIVE);
        assert!(panel.press(receive.x + 1., receive.y + 1., false, &mut editor));
        assert!(matches!(panel.take_sync_job(), Some(Job::Receive)));
        host.shutdown()
    }
}
