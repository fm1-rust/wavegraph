use super::{Bounds, Panel};
use crate::sync::{Bank, Direction, Job, Outcome, Song};
use std::io;
use wavegraph::{Editor, SceneLane};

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
            editor.set_arrangement(self.sync.bank.song.arrangement(self.nodes(editor))?)?;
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
                for (i, node) in self.nodes(editor).into_iter().enumerate() {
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
    fn nodes(&self, editor: &Editor) -> [u8; 4] {
        core::array::from_fn(|i| editor.patterns()[self.tracks[i].pattern].node)
    }
    pub(super) fn current_scene(&self, editor: &Editor) -> u16 {
        let mut scene = 0;
        for (i, n) in self.nodes(editor).into_iter().enumerate() {
            scene |= u16::from(editor.selected_slot(n).unwrap_or(0)) << (3 * i);
            scene |= u16::from(self.sync.enabled[i]) << (12 + i);
        }
        scene
    }
    fn recall(&mut self, editor: &mut Editor, scene: u16) -> io::Result<()> {
        let nodes = self.nodes(editor);
        let lanes: [_; 4] = core::array::from_fn(|i| SceneLane {
            node: nodes[i],
            slot: ((scene >> (3 * i)) & 7) as u8,
            enabled: scene & (1 << (12 + i)) != 0,
        });
        editor.launch_scene(lanes)?;
        self.sync.enabled = lanes.map(|l| l.enabled);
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
                        Song::scene(self.nodes(editor), packed)?,
                    )?;
                    self.sync.bank.song.scenes[i] = packed;
                } else {
                    editor.launch_arrangement_scene(i as u8)?;
                    let packed = self.sync.bank.song.scenes[i];
                    self.sync.enabled =
                        core::array::from_fn(|lane| packed & (1 << (12 + lane)) != 0);
                }
                Ok(())
            });
            if let Err(e) = result {
                self.sync.status = e.to_string();
            }
            return true;
        }
        if let Some(i) = (0..4).find(|&i| self.layout.footer_bounds(lane_key(i)).contains(x, y)) {
            if let Err(e) = self.recall(editor, self.current_scene(editor) ^ (1 << (12 + i))) {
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
            Direction::Send => match self.sync.bank.capture(editor, self.nodes(editor)) {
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
                if let Err(e) = bank.apply(editor, self.nodes(editor)) {
                    e.to_string()
                } else {
                    self.sync.bank = bank;
                    self.sync.received_take = true;
                    "Received 32 clips, 4 scenes, and the performance take".into()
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
        let (host, mut editor) = Host::start_with_pattern_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        let master = panel.layout().master_fx();
        assert!(panel.press(master.x + 1., master.y + 1., false, &mut editor));
        let scene = 0xa35a;
        panel.recall(&mut editor, scene)?;
        let key = scene_key(3);
        assert!(panel.press(key.x + 1., key.y + 1., true, &mut editor));
        panel.recall(&mut editor, 0xf000)?;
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
