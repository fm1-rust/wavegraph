//! Host-owned scene snapshots and the shared performance player.

use super::performance_events::PublishedEvents;
use crate::SceneLane;
use alloc::sync::Arc;
use std::io;
use wavegraph_sequencer::song::{Jam, LoopBars, Player, Progress, Song};

/// Maximum number of instrument bindings in a desktop scene.
pub const MAX_LANES: usize = 256;

/// A scene's clip selections and sequencer enables, addressed by instrument.
///
/// Storage is bounded by the compiled graph's node limit. Copying a scene on
/// the audio thread never allocates. A scene may address any subset of banks;
/// lanes omitted from a launch keep their current phrase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scene {
    lanes: [SceneLane; MAX_LANES],
    len: u16,
}

impl Scene {
    /// An empty scene leaves every instrument unchanged.
    pub const EMPTY: Self = Self {
        lanes: [SceneLane {
            node: 0,
            slot: 0,
            enabled: false,
        }; MAX_LANES],
        len: 0,
    };

    /// Collect a scene without allocating. Each instrument can occur once.
    ///
    /// # Errors
    /// Returns InvalidInput for duplicate instruments or more than 256 lanes.
    /// The editor validates the node and slot addresses when the scene is queued.
    pub fn new(lanes: impl IntoIterator<Item = SceneLane>) -> io::Result<Self> {
        Self::try_new(lanes.into_iter().map(Ok))
    }

    pub(crate) fn try_new(
        lanes: impl IntoIterator<Item = io::Result<SceneLane>>,
    ) -> io::Result<Self> {
        let mut scene = Self::EMPTY;
        for lane in lanes {
            let lane = lane?;
            if scene.lanes().iter().any(|old| old.node == lane.node) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate scene lane",
                ));
            }
            let out = scene.lanes.get_mut(usize::from(scene.len)).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "too many scene lanes")
            })?;
            *out = lane;
            scene.len = scene.len.saturating_add(1);
        }
        scene.lanes[..usize::from(scene.len)].sort_unstable_by_key(|lane| lane.node);
        Ok(scene)
    }

    /// Selections in instrument-node order.
    #[must_use]
    pub fn lanes(&self) -> &[SceneLane] {
        &self.lanes[..usize::from(self.len)]
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl wavegraph_sequencer::song::Scene for Scene {
    const INITIAL: [Self; 4] = [Self::EMPTY; 4];
}

/// Four scene memories and a recorded, bar-quantized performance.
pub type Arrangement = Song<Scene>;

/// Arrangement state accompanying the last submitted audio block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArrangementPlayback {
    /// Configuration generation. A replacement song cannot inherit old feedback.
    pub generation: u32,
    /// Latest manual selection already observed when this scene became audible.
    /// The editor uses this to retain newer queued selections over older audio feedback.
    pub selection_intent: u64,
    /// Latest recording command represented by this submitted audio block.
    pub recording_intent: u64,
    /// Audible launches, take position, and completed recording feedback.
    pub progress: Progress<Scene>,
    /// Recording is armed or underway.
    pub recording: bool,
    /// The recorded take is being looped.
    pub locked: bool,
}

pub(crate) struct Performance {
    pub(crate) events: PublishedEvents,
    pub(crate) capture: Option<Arc<crate::TakeEvents>>,
    pub(crate) previous_bar: Option<Scene>,
    pub(crate) jam: Jam<Scene>,
    pub(crate) player: Player<Scene>,
    pub(crate) generation: u32,
    pub(crate) selection_intent: u64,
    pub(crate) recording_intent: u64,
    pub(crate) follow_take: bool,
    pub(crate) repeat: Option<LoopBars>,
}

impl Performance {
    pub(crate) fn new(song: Arrangement, generation: u32) -> Self {
        Self {
            jam: Jam::new(song),
            events: PublishedEvents::default(),
            capture: None,
            previous_bar: None,
            player: Player::default(),
            generation,
            selection_intent: 0,
            recording_intent: 0,
            follow_take: false,
            repeat: Some(LoopBars::WHOLE),
        }
    }

    pub(crate) fn playback(&self) -> ArrangementPlayback {
        ArrangementPlayback {
            generation: self.generation,
            selection_intent: self.selection_intent,
            recording_intent: self.recording_intent,
            progress: self.player.progress,
            recording: self.jam.recording,
            locked: self.jam.locked,
        }
    }

    pub(crate) fn finish_capture(&mut self) {
        if self.previous_bar.take().is_some()
            && let Some(mut events) = self.capture.take()
        {
            if let Some(e) = Arc::get_mut(&mut events) {
                e.motion.retain(|l| !l.points.is_empty());
            }
            self.events.events = events;
        } else {
            self.capture = None;
        }
    }

    pub(crate) fn gesture(&mut self, node: u8, setting: wavegraph_303::Message, next_tick: u64) {
        if !self.jam.recording {
            return;
        }
        if let Some(events) = self.capture.as_mut().and_then(Arc::get_mut) {
            let p = self.player.progress;
            events.record(
                p.recording.then(|| {
                    super::performance_events::take_tick(p.take_bar, next_tick.saturating_sub(1))
                }),
                node,
                setting,
            );
        }
    }

    pub(crate) fn loop_bars(&self) -> LoopBars {
        if self.follow_take {
            self.repeat.unwrap_or(LoopBars::WHOLE)
        } else {
            LoopBars::WHOLE
        }
    }

    pub(crate) fn at_song_end(&self) -> bool {
        let p = &self.player.progress;
        self.follow_take
            && self.repeat.is_none()
            && self.jam.locked
            && p.playing_take
            && p.take_bar.saturating_add(1) >= self.jam.song.take.bars
    }

    pub(crate) fn follow(&mut self) -> Option<Scene> {
        let scene = self.jam.follow(self.player.progress).scene;
        // Re-enter arrangement playback on the audio clock as soon as the
        // closing bar is acknowledged, even if no UI frame is submitted.
        if self.follow_take && !self.jam.recording && !self.jam.locked {
            self.jam.lock(true);
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_have_one_canonical_order_and_reject_duplicate_bindings() -> io::Result<()> {
        let a = SceneLane {
            node: 12,
            slot: 7,
            enabled: true,
        };
        let b = SceneLane {
            node: 3,
            slot: 1,
            enabled: false,
        };
        assert_eq!(Scene::new([a, b])?, Scene::new([b, a])?);
        assert!(Scene::new([a, a]).is_err());
        Ok(())
    }
}
