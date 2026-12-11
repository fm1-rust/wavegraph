//! Instrument launches and 32-PPQN bass automation accompanying a scene take.
use crate::{Arrangement, SceneLane};
use alloc::sync::Arc;
use wavegraph_303::{Message, Parameter, Program};
use wavegraph_sequencer::song::MAX_BARS;

/// Musical ticks per four-beat bar at 32 PPQN.
pub const BAR_TICKS: u16 = 128;

pub(crate) fn take_tick(bar: u8, transport_tick: u64) -> u16 {
    // A u8 bar times 128 plus a seven-bit offset fits a u16.
    (u16::from(bar) << 7) | u16::try_from(transport_tick & 0x7f).expect("seven-bit offset")
}

/// One instrument overrides its scene's slot on this zero-based bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BarLaunch {
    /// Bar within the take, starting at zero.
    pub bar: u8,
    /// Bound instrument node.
    pub node: u8,
    /// Zero-based slot.
    pub slot: u8,
}

/// One absolute native parameter value at a tick from the start of a take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BassPoint {
    /// Zero-based 32-PPQN tick.
    pub tick: u16,
    /// Full-precision instrument setting.
    pub setting: Message,
}

/// Movements of one control on one bass instrument.
#[derive(Clone, Debug, PartialEq)]
pub struct BassMotion {
    /// Bound bass instrument node.
    pub node: u8,
    /// Control addressed by every point in the lane.
    pub parameter: Parameter,
    /// Base sound at the recording downbeat, before the first movement.
    pub initial: Option<Message>,
    /// Strictly increasing ticks. Changes within a tick keep the last value.
    pub points: Vec<BassPoint>,
}

/// Desktop performance data alongside the firmware-compatible scene take.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TakeEvents {
    /// Instrument launches, sorted by bar and node.
    pub launches: Vec<BarLaunch>,
    /// Independent automation lanes.
    pub motion: Vec<BassMotion>,
}

impl TakeEvents {
    pub(crate) fn recording(banks: usize, bass: impl Iterator<Item = u8>) -> Self {
        let ticks = usize::from(MAX_BARS).saturating_mul(usize::from(BAR_TICKS));
        let motion = bass
            .flat_map(|node| {
                Parameter::ALL.map(|parameter| BassMotion {
                    node,
                    parameter,
                    initial: None,
                    points: Vec::with_capacity(ticks),
                })
            })
            .collect();
        Self {
            launches: Vec::with_capacity(usize::from(MAX_BARS).saturating_mul(banks)),
            motion,
        }
    }

    /// Set a single instrument's slot on a bar. Pass None to inherit the held or scene slot.
    pub fn edit_launch(&mut self, bar: u8, node: u8, slot: Option<u8>) {
        let key = self
            .launches
            .binary_search_by_key(&(bar, node), |e| (e.bar, e.node));
        match (key, slot) {
            (Ok(i), Some(slot)) => self.launches[i].slot = slot,
            (Ok(i), None) => {
                self.launches.remove(i);
            }
            (Err(i), Some(slot)) => self.launches.insert(i, BarLaunch { bar, node, slot }),
            (Err(_), None) => {}
        }
    }

    pub(crate) fn launches_at(&self, bar: u8) -> &[BarLaunch] {
        let i = self.launches.partition_point(|e| e.bar < bar);
        let count = self.launches[i..].partition_point(|e| e.bar == bar);
        &self.launches[i..i.saturating_add(count)]
    }

    /// Resolve the slot, enable, and most recent phrase start through a given bar.
    #[must_use]
    pub fn lane_at(&self, song: &Arrangement, bar: u8, node: u8) -> Option<(SceneLane, u8)> {
        let lane = |s: crate::Scene| s.lanes().iter().copied().find(|l| l.node == node);
        let mut current = lane(song.take.initial)?;
        let mut since = 0;
        for b in 0..=bar {
            let mut next = song
                .take
                .launch(b)
                .and_then(|id| lane(song.scenes[usize::from(id)]))
                .unwrap_or(current);
            if let Some(change) = self.launches_at(b).iter().find(|v| v.node == node) {
                next.slot = change.slot;
            }
            if current != next {
                since = b;
                current = next;
            }
        }
        Some((current, since))
    }

    pub(crate) fn initial(&mut self, node: u8, program: &Program) {
        for lane in self.motion.iter_mut().filter(|lane| lane.node == node) {
            lane.initial
                .get_or_insert_with(|| program.message(lane.parameter));
        }
    }

    pub(crate) fn record(&mut self, tick: Option<u16>, node: u8, setting: Message) {
        let Some(parameter) = Parameter::from_message(setting) else {
            return;
        };
        let Some(lane) = self
            .motion
            .iter_mut()
            .find(|l| (l.node, l.parameter) == (node, parameter))
        else {
            return;
        };
        let Some(tick) = tick else {
            lane.initial = Some(setting);
            return;
        };
        if let Some(last) = lane.points.last_mut()
            && last.tick == tick
        {
            last.setting = setting;
            return;
        }
        lane.points.push(BassPoint { tick, setting });
    }

    pub(crate) fn settings_at(
        &self,
        tick: u16,
        chase: bool,
        mut emit: impl FnMut(u8, Message) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        for lane in self.motion.iter().filter(|l| !l.points.is_empty()) {
            let next = lane.points.partition_point(|p| p.tick <= tick);
            let previous = next.checked_sub(1).map(|i| lane.points[i]);
            let setting = if chase {
                previous.map(|p| p.setting).or(lane.initial)
            } else {
                previous.filter(|p| p.tick == tick).map(|p| p.setting)
            };
            if let Some(setting) = setting {
                emit(lane.node, setting)?;
            }
        }
        Ok(())
    }
}

/// Feedback compares the identity of immutable takes, even for a dense sweep.
#[derive(Clone, Debug, Default)]
pub(crate) struct PublishedEvents {
    pub revision: u64,
    pub events: Arc<TakeEvents>,
}
impl PartialEq for PublishedEvents {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && Arc::ptr_eq(&self.events, &other.events)
    }
}
