//! Scene memories and performance takes in the saved bank format.

use wavegraph_sequencer::song::{self, Take};

/// Four clip selections and lane enables, independent of host instrument IDs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Scene {
    slots: u16,
    enables: u8,
}

impl Scene {
    /// Capture four zero-based clip indices in channel order.
    #[must_use]
    pub fn new(slots: [u8; 4], enabled: [bool; 4]) -> Option<Self> {
        if slots.iter().any(|&slot| slot >= 16) {
            return None;
        }
        let mut scene = Self::default();
        for (lane, (slot, on)) in slots.into_iter().zip(enabled).enumerate() {
            scene.slots |= u16::from(slot) << (4 * lane);
            scene.enables |= u8::from(on) << lane;
        }
        Some(scene)
    }

    /// Zero-based clip indices in channel order.
    #[must_use]
    pub fn slots(self) -> [u8; 4] {
        core::array::from_fn(|i| ((self.slots >> (i * 4)) & 15) as u8)
    }
    /// Sequencer lane enables in channel order.
    #[must_use]
    pub fn enabled(self) -> [bool; 4] {
        core::array::from_fn(|i| self.enables & (1 << i) != 0)
    }

    fn legacy(self) -> u16 {
        self.slots()
            .into_iter()
            .enumerate()
            .fold(u16::from(self.enables) << 12, |bits, (i, s)| {
                bits | (u16::from(s) << (i * 3))
            })
    }
    fn from_legacy(bits: u16) -> Self {
        let mut slots = 0;
        for i in 0..4 {
            slots |= ((bits >> (i * 3)) & 7) << (i * 4);
        }
        Self {
            slots,
            enables: (bits >> 12) as u8,
        }
    }
}
impl song::Scene for Scene {
    const INITIAL: [Self; 4] = [
        Self {
            slots: 0x0000,
            enables: 15,
        },
        Self {
            slots: 0x1111,
            enables: 15,
        },
        Self {
            slots: 0x2222,
            enables: 15,
        },
        Self {
            slots: 0x3333,
            enables: 15,
        },
    ];
}

/// Four scene memories and a performance take.
pub type Song = song::Song<Scene>;

/// Maximum length of a framed song with all 32 bars.
pub const MAX_SONG_LEN: usize = 6 + 5 * 3 + 1 + song::MAX_BARS as usize / 2;

/// Write the optional song prefix of an edit bank. S1 retains the original
/// two-byte snapshots. S2 uses three bytes when any lane selects slots 9–16.
pub fn write_song(song: &Song, out: &mut [u8]) -> Option<usize> {
    if *song == Song::INITIAL {
        return Some(0);
    }
    let scenes = song.scenes.into_iter().chain([song.take.initial]);
    let wide = scenes.clone().any(|scene| scene.slots & 0x8888 != 0);
    let stride = if wide { 3 } else { 2 };
    let bars_at = 6 + 5 * stride;
    let len = bars_at + 1 + usize::from(song.take.bars.div_ceil(2));
    let out = out.get_mut(..len)?;
    out[..4].copy_from_slice(if wide { b"\0\0S2" } else { b"\0\0S1" });
    out[4..6].copy_from_slice(&u16::try_from(len - 6).ok()?.to_le_bytes());
    for (dest, scene) in out[6..bars_at].chunks_exact_mut(stride).zip(scenes) {
        let slots = if wide {
            dest[2] = scene.enables;
            scene.slots
        } else {
            scene.legacy()
        };
        dest[..2].copy_from_slice(&slots.to_le_bytes());
    }
    out[bars_at] = song.take.bars;
    song.take.encode_launches(&mut out[bars_at + 1..])?;
    Some(len)
}

/// Read an S1 or S2 song prefix, returning the remaining step records.
#[must_use]
pub fn read_song(tail: &[u8]) -> Option<(Song, &[u8])> {
    if !tail.starts_with(&[0, 0]) {
        return Some((Song::INITIAL, tail));
    }
    let (head, rest) = tail.split_first_chunk::<6>()?;
    let stride = match &head[..4] {
        b"\0\0S1" => 2,
        b"\0\0S2" => 3,
        _ => return None,
    };
    let (song, steps) =
        rest.split_at_checked(usize::from(u16::from_le_bytes([head[4], head[5]])))?;
    let (scenes, take) = song.split_at_checked(5 * stride)?;
    let mut snapshots = [Scene::default(); 5];
    for (scene, bytes) in snapshots.iter_mut().zip(scenes.chunks_exact(stride)) {
        let slots = u16::from_le_bytes([bytes[0], bytes[1]]);
        *scene = match bytes.get(2) {
            None => Scene::from_legacy(slots),
            Some(&enables) if enables < 16 => Scene { slots, enables },
            _ => return None,
        };
    }
    let [a, b, c, d, initial] = snapshots;
    let (&bars, launches) = take.split_first()?;
    Some((
        Song {
            scenes: [a, b, c, d],
            take: Take::from_launches(initial, bars, launches)?,
        },
        steps,
    ))
}
