//! The rack remembers each open editor's share of the adjustable height.
//! Each frame fits an authored faceplate with a fixed control arrangement.
mod face;
mod master;
mod side;

use super::{
    BassAction, Bounds, DRUM808, DRUM909, GRID_X, HEIGHT, RackView, STEPS, Selection, WIDTH, lanes,
};
pub(super) use face::max_height;
pub(super) use side::MixerStrip;
use wavegraph_ui::layout::{
    Growth, PanelTransform, SizeRequest, Slot, Track, arrange, arrange_split, drag_split,
};

pub(super) const HEADER: u16 = 150;
pub(super) const FOOTER: u16 = 111;
const DEVICE_HEIGHT: u16 = 84;
const GATE_HEIGHT: u16 = 28;
pub(super) const FX_HEIGHT: u16 = DEVICE_HEIGHT + GATE_HEIGHT;
pub(super) const GAP: u16 = 4;
pub(super) const RULER: u16 = 29;
const BANK_COLUMNS: usize = 8;
const BANK_ROWS: u16 = crate::patterns::NAMES.len().div_ceil(BANK_COLUMNS) as u16;
const BANK_MARGIN: f32 = 6.;
pub(super) const STEPS_LABEL_WIDTH: f32 = 36.;
const COUNTER_WIDTH: f32 = 56.;
const COUNTER_HEIGHT: f32 = 25.;
const BAR_WIDTH: f32 = 87.;
const BANK_TOP: SizeRequest = SizeRequest::new(18, 21);
const BANK_KEY_HEIGHT: SizeRequest = SizeRequest::new(20, 25);
const STRIP_BANK_TOP: u16 = 7;
const STRIP_BANK_KEY: u16 = 24;
// The strip exposes two rows of bank keys, the knob row and the step overview.
pub(super) const STRIP: u16 = 2 * STRIP_BANK_TOP + BANK_ROWS * STRIP_BANK_KEY;
const BANK: SizeRequest = SizeRequest::new(
    BANK_TOP.minimum + BANK_ROWS * BANK_KEY_HEIGHT.minimum + 14 + 23,
    BANK_TOP.preferred + BANK_ROWS * BANK_KEY_HEIGHT.preferred + 20 + 23,
);
pub(super) const KEYBOARD_TOP: u16 = 61;
pub(super) const KEYBOARD_MARGIN: u16 = 5;
pub(super) const KEY_HEIGHT: SizeRequest = SizeRequest::new(32, 52);
const STEP_TOP: SizeRequest = SizeRequest::new(18, 23);
const STEP_GAP: SizeRequest = SizeRequest::new(4, 6);
const ACTION_BOTTOM: SizeRequest = SizeRequest::new(24, 34); // action row and lower margin
const ACTION_GAP: u16 = 3;
const GRID_MARGIN: u16 = 11;
const LANE_PITCH: SizeRequest = SizeRequest::new(20, 26);
const DIAL_CENTER_MIN: u16 = 44;
const DIAL_TO_SCOPE: u16 = 57; // legend, fader and VU meter
const SCOPE_MARGIN: u16 = 7;
const SCOPE_HEIGHT_808: u16 = 27;
const SCOPE_HEIGHT_909: u16 = 42;
const ROW_SLOTS: [usize; 4] = [1, 3, 6, 8];

fn spacing(size: SizeRequest, compact: f32) -> f32 {
    f32::from(size.preferred) - f32::from(size.preferred - size.minimum) * compact
}

const fn bass_editor(columns: usize) -> SizeRequest {
    let rows = STEPS.div_ceil(columns) as u16;
    let keyboard = SizeRequest::new(
        KEYBOARD_TOP + KEY_HEIGHT.minimum + KEYBOARD_MARGIN,
        KEYBOARD_TOP + KEY_HEIGHT.preferred + KEYBOARD_MARGIN,
    );
    let steps = SizeRequest::new(
        STEP_TOP.minimum + rows * (21 + STEP_GAP.minimum) + ACTION_GAP + ACTION_BOTTOM.minimum,
        STEP_TOP.preferred
            + rows * (23 + STEP_GAP.preferred)
            + ACTION_GAP
            + ACTION_BOTTOM.preferred,
    );
    keyboard.max(steps).max(BANK)
}

const fn drum_editor(lanes: usize, scope_height: u16) -> SizeRequest {
    let lanes = lanes as u16;
    let grid = SizeRequest::new(
        2 * GRID_MARGIN + lanes * LANE_PITCH.minimum,
        2 * GRID_MARGIN + lanes * LANE_PITCH.preferred,
    );
    let channel = DIAL_CENTER_MIN + DIAL_TO_SCOPE + SCOPE_MARGIN;
    grid.max(SizeRequest::new(channel + 12, channel + scope_height))
        .max(BANK)
}

pub(super) const fn editor_requests(bass_columns: usize) -> [SizeRequest; 4] {
    [
        bass_editor(bass_columns),
        bass_editor(bass_columns),
        drum_editor(DRUM808.len(), SCOPE_HEIGHT_808),
        drum_editor(DRUM909.len(), SCOPE_HEIGHT_909),
    ]
}

const fn minimum_rack_height(editors: [SizeRequest; 4]) -> f32 {
    let chrome = HEADER + FOOTER + 4 * (GAP + FX_HEIGHT) + RULER;
    (chrome as u32
        + editors[0].minimum as u32
        + editors[1].minimum as u32
        + editors[2].minimum as u32
        + editors[3].minimum as u32) as f32
}

const MIN_HEIGHT: f32 = minimum_rack_height(editor_requests(STEPS / 2));
pub(crate) const FULL_RACK_HEIGHT: f32 = HEIGHT.max(MIN_HEIGHT);
// Four performance strips and a 64-unit master scope below them.
#[cfg(test)]
const COMPACT_HEIGHT: f32 = (HEADER + FOOTER + 4 * (GAP + STRIP + FX_HEIGHT) + 64) as f32;

/// While this row is folded, only the adjacent open editor gets its space.
/// Keeping this adjustment separate restores the stored split on reopening.
#[derive(Clone, Copy, PartialEq)]
struct FoldTransfer {
    receiver: usize,
    factor: f32,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct RackSizing {
    pub(super) folded: [bool; 4],
    fx_folded: [bool; 4],
    weights: Option<[f32; 4]>,
    transfers: [Option<FoldTransfer>; 4],
    /// Split the master's reclaimed height around this user-positioned edge.
    /// Its distance from the footer survives a resize of the outer window.
    divider: Option<(usize, f32)>,
}

impl RackSizing {
    pub(super) fn toggle_fold(&mut self, track: usize) {
        self.folded[track] = !self.folded[track];
        self.transfers[track] = None;
    }

    fn stored_weights(self, editors: [SizeRequest; 4]) -> [f32; 4] {
        self.weights.unwrap_or_else(|| {
            let drum = editors[2].preferred.max(editors[3].preferred);
            [editors[0].preferred, editors[1].preferred, drum, drum].map(f32::from)
        })
    }

    fn weights(self, editors: [SizeRequest; 4]) -> [f32; 4] {
        let mut weights = self.stored_weights(editors);
        for transfer in self.transfers.into_iter().flatten() {
            weights[transfer.receiver] *= transfer.factor;
        }
        weights
    }

    fn ruler(self) -> u16 {
        if self.folded[2] && self.folded[3] {
            0
        } else {
            RULER
        }
    }

    fn rows(self, height: f32, editors: [SizeRequest; 4]) -> [Slot; 12] {
        let weights = self.weights(editors);
        let row = |track: usize| {
            if self.folded[track] {
                (STRIP, 0.)
            } else {
                (editors[track].minimum, weights[track])
            }
        };
        let gap = |i: usize| (GAP + if self.fx_folded[i] { 0 } else { FX_HEIGHT }, 0.);
        let scope_weight = if self.folded == [true; 4] { 1. } else { 0. };
        let vertical = [
            (HEADER, 0.),
            row(0),
            gap(0),
            row(1),
            gap(1),
            (self.ruler(), 0.),
            row(2),
            gap(2),
            row(3),
            (0, scope_weight),
            gap(3),
            (FOOTER, 0.),
        ];
        arrange_split(height, &vertical)
            .expect("minimum rack height fits every open editor and fixed chrome")
    }
}

#[derive(Clone, Copy)]
pub(super) struct DividerDrag {
    tracks: [usize; 2],
    start_y: f32,
    extents: [f32; 2],
    visible: [f32; 2],
    room: [f32; 2],
    edge_from_footer: f32,
    minima: [u16; 2],
    weights: [f32; 2],
    unit: f32,
    stored_weights: [f32; 4],
    initial: RackSizing,
}

impl DividerDrag {
    pub(super) fn new(layout: RackLayout, sizing: RackSizing, tracks: [usize; 2], y: f32) -> Self {
        let weights = sizing.weights(layout.editors);
        // An unconstrained row gives the solver's scale. Rows pinned to a
        // minimum can only increase this ratio. At an all-minimum layout
        // the smallest ratio keeps every other row pinned during a fold.
        let unit = (0..4)
            .filter(|&i| !sizing.folded[i] && weights[i] > 0.)
            .map(|i| layout.split_heights[i] / weights[i])
            .reduce(f32::min)
            .expect("divider joins two open editors");
        Self {
            tracks,
            start_y: y,
            extents: tracks.map(|i| layout.split_heights[i]),
            visible: tracks.map(|i| layout.row_height(i)),
            room: tracks
                .map(|i| (max_height(i, true, layout.width) - layout.row_height(i)).max(0.)),
            edge_from_footer: layout.rows[tracks[0]].end - layout.footer_top,
            minima: tracks.map(|i| layout.editors[i].minimum),
            weights: tracks.map(|i| weights[i]),
            unit,
            stored_weights: sizing.stored_weights(layout.editors),
            initial: sizing,
        }
    }

    pub(super) fn update(self, y: f32, sizing: &mut RackSizing) -> bool {
        let delta = y - self.start_y;
        if !delta.is_finite() {
            return false;
        }
        let shrink = usize::from(delta > 0.);
        let travel = (self.visible[shrink] - f32::from(self.minima[shrink])).max(0.);
        let mut next = self.initial;
        if delta.abs() >= travel + f32::from(GAP) {
            // Snap only after an extra divider-width of travel past the stop.
            let grow = 1 - shrink;
            let source = self.tracks[shrink];
            next.folded[source] = true;
            let released = self.extents[shrink] - f32::from(STRIP)
                + f32::from(self.initial.ruler() - next.ruler());
            let target = self.extents[grow] + released;
            next.transfers[source] = Some(FoldTransfer {
                receiver: self.tracks[grow],
                factor: target / (self.unit * self.weights[grow]),
            });
        } else if delta != 0. {
            // Begin shrinking at the visible edge, even when the previous
            // split lent some of this editor's share to the master.
            // The other face may still have room to grow, as when a second
            // drag reverses a previous adjustment after pointer release.
            let room = self.room[1 - shrink];
            let lent = (self.extents[shrink] - self.visible[shrink] - room).max(0.);
            let movement = if delta.abs() > room {
                delta + lent.copysign(delta)
            } else {
                delta
            };
            if let Some(weights) = drag_split(self.extents, self.minima, self.weights, movement)
                && weights != self.weights
            {
                let mut stored = self.stored_weights;
                for (j, i) in self.tracks.into_iter().enumerate() {
                    stored[i] *= weights[j] / self.weights[j];
                }
                next.weights = Some(stored);
                let movement = delta.abs().min(travel).copysign(delta);
                next.divider = Some((self.tracks[0], self.edge_from_footer + movement));
            }
        }
        if *sizing == next {
            return false;
        }
        *sizing = next;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RackLayout {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(super) header: master::MasterHeader,
    pub(super) time: Slot,
    pub(super) bank: Slot,
    pub(super) bass_columns: usize,
    editors: [SizeRequest; 4],
    fx_folded: [bool; 4],
    rows: [Slot; 4],
    // Keep the user's weighted shares for divider gestures, including any
    // space a width-limited faceplate has lent to the master bus.
    pub(super) split_heights: [f32; 4],
    face_fits: [PanelTransform; 4],
    ruler: Slot,
    scope: Slot,
    pub(super) footer_top: f32,
}

impl RackLayout {
    pub(super) fn for_view(view: RackView, mut sizing: RackSizing) -> Self {
        sizing.fx_folded = view.fx_folded;
        Self::place(WIDTH, view.height(), sizing).in_window((super::RACK_WIDTH, view.height()))
    }

    #[cfg(test)]
    pub(super) fn for_window(view: RackView, sizing: RackSizing, window: (f32, f32)) -> Self {
        Self::for_view(view, sizing).in_window(window)
    }

    #[cfg(test)]
    pub(crate) fn new(width: f32, height: f32) -> Self {
        Self::resolve(width, height, RackSizing::default())
    }

    #[cfg(test)]
    pub(super) fn resolve(width: f32, height: f32, sizing: RackSizing) -> Self {
        let height = height.max(if sizing.folded == [true; 4] {
            COMPACT_HEIGHT
        } else {
            MIN_HEIGHT
        });
        Self::place(width, height, sizing)
    }

    fn place(width: f32, height: f32, sizing: RackSizing) -> Self {
        let width = width.max(WIDTH);
        let (time, bank, bass_columns) = face::columns();
        let editors = editor_requests(bass_columns);
        let mut slots = sizing.rows(height, editors);
        let split_heights = ROW_SLOTS.map(|i| slots[i].extent());
        let released = face::pack(&mut slots, sizing.folded, width);
        let header_extra = if slots[9].extent() > 0. {
            // With all editors folded the scope already has its own lane.
            slots[9].end += released;
            0.
        } else {
            // Put reclaimed height on the appropriate side of a dragged
            // boundary. A width-limited neighbor can then accept a new
            // preference without leaving a hole or pinning the handle.
            let above = match sizing.divider {
                Some((track, edge)) if !sizing.folded[track] => {
                    let desired = height - f32::from(FOOTER) + edge;
                    (desired - slots[ROW_SLOTS[track]].end).clamp(0., released)
                }
                _ => released,
            };
            for slot in &mut slots[1..=9] {
                slot.start += above;
                slot.end += above;
            }
            slots[9].end += released - above;
            above
        };
        let rows = core::array::from_fn(|i| Slot {
            expanded: !sizing.folded[i],
            ..slots[ROW_SLOTS[i]]
        });
        Self {
            width,
            height,
            header: master::MasterHeader::new(width, f32::from(HEADER - GAP) + header_extra),
            time,
            bank,
            bass_columns,
            editors,
            fx_folded: sizing.fx_folded,
            rows,
            split_heights,
            face_fits: core::array::from_fn(|i| face::fit(i, rows[i], width, split_heights[i])),
            ruler: slots[5],
            scope: {
                let dy = if sizing.fx_folded[3] {
                    0.
                } else {
                    f32::from(FX_HEIGHT)
                };
                Slot {
                    start: slots[9].start + dy,
                    end: slots[9].end + dy,
                    ..slots[9]
                }
            },
            footer_top: height - f32::from(FOOTER),
        }
    }

    /// The master absorbs spare height. Each channel mixer fills the width
    /// between its fitted instrument and the right edge of the window.
    pub(super) fn in_window(mut self, (width, height): (f32, f32)) -> Self {
        if width > self.width {
            self.header = master::MasterHeader::new(width, self.header.bounds.height);
        }
        if height > self.height {
            let extra = height - self.height;
            if !self.has_lower_scope() {
                self.header.bounds.height += extra;
                for (track, row) in self.rows.iter_mut().enumerate() {
                    row.start += extra;
                    row.end += extra;
                    let scale = self.face_fits[track].scale();
                    self.face_fits[track] = face::at_top(track, row.start, scale);
                }
                self.ruler.start += extra;
                self.ruler.end += extra;
                self.scope.start += extra;
            }
            self.scope.end += extra;
            self.footer_top = height - f32::from(FOOTER);
            self.height = height;
        }
        self
    }

    pub(crate) fn collapsed(&self, track: usize) -> bool {
        !self.rows[track].expanded
    }

    pub(super) fn top(&self, track: usize) -> f32 {
        self.rows[track].start
    }

    pub(super) fn row_height(&self, track: usize) -> f32 {
        self.rows[track].extent()
    }

    /// The gap below an open row trades height with the next open editor.
    /// Intervening strips and the shared ruler keep their fixed heights.
    pub(super) fn divider(&self, upper: usize) -> Option<(Bounds, [usize; 2])> {
        if self.collapsed(upper) {
            return None;
        }
        let lower = (upper + 1..4).find(|&i| !self.collapsed(i))?;
        Some((
            Bounds::new(
                20.,
                self.gates(upper).y + self.gates(upper).height,
                self.header.bounds.width - 20. - f32::from(GAP),
                f32::from(GAP),
            ),
            [upper, lower],
        ))
    }

    pub(super) fn divider_at(&self, x: f32, y: f32) -> Option<[usize; 2]> {
        (0..3)
            .filter_map(|i| self.divider(i))
            // Keep an eight-unit pointer target around the thin visible seam.
            .find(|(b, _)| Bounds::new(b.x, b.y - 2., b.width, b.height + 4.).contains(x, y))
            .map(|(_, pair)| pair)
    }

    pub(super) fn drum_ruler(&self) -> Option<Slot> {
        (self.ruler.extent() > 0.).then_some(self.ruler)
    }

    pub(super) fn fold_button(&self, track: usize) -> Bounds {
        Bounds::new(0., self.top(track), 32., 32.)
    }

    pub(super) fn voice_panel_end(&self, track: usize) -> f32 {
        if self.collapsed(track) {
            // The folded strip puts the first dial immediately after the name panel.
            self.knob_center(track, 0).0 - 22.
        } else if track < 2 {
            203.
        } else {
            247.
        }
    }

    pub(super) fn channel_fx(&self, track: usize) -> Bounds {
        let inset = f32::from(GAP);
        Bounds::new(
            self.voice_panel_end(track) - inset - 25.,
            self.top(track) + inset,
            25.,
            20.,
        )
    }

    pub(super) fn waveform(&self, track: usize) -> Bounds {
        Bounds::new(118., self.top(track) + 7., 53., 21.)
    }

    pub(super) fn muffler_switch(&self, track: usize, detent: u8) -> Bounds {
        Bounds::new(
            81. + 21. * f32::from(detent),
            self.top(track) + 57. - 2. * self.compact_spacing(track),
            21.,
            19.,
        )
    }
    pub(super) fn column(&self) -> f32 {
        (self.time.end - GRID_X) / STEPS as f32
    }

    pub(super) fn cell(&self, track: usize, lane: usize, step: usize) -> Bounds {
        let w = self.column();
        let margin = f32::from(GRID_MARGIN);
        let h = (self.row_height(track) - 2. * margin) / lanes(track).len() as f32;
        Bounds::new(
            GRID_X + step as f32 * w,
            self.top(track) + margin + h * lane as f32,
            w,
            h,
        )
    }

    /// The rail shares its lane's full hit height and stops short of step one.
    pub(super) fn drum_gain(&self, track: usize, lane: usize) -> Bounds {
        const LEFT: f32 = 307.;
        let row = self.cell(track, lane, 0);
        Bounds::new(LEFT, row.y, row.x - LEFT - 12., row.height)
    }

    pub(super) fn grid_hit(&self, track: usize, bar: usize, x: f32, y: f32) -> Option<Selection> {
        let step = ((x - GRID_X) / self.column()).floor();
        if !(0.0..STEPS as f32).contains(&step) {
            return None;
        }
        let step = step as usize;
        (0..lanes(track).len())
            .find(|&lane| self.cell(track, lane, step).contains(x, y))
            .map(|lane| Selection {
                track,
                lane,
                step: bar * STEPS + step,
            })
    }

    pub(super) fn bass_dial(
        &self,
        track: usize,
        index: usize,
    ) -> wavegraph_303::ui::rack::RackDial {
        use wavegraph_303::ui::rack::Layout;
        let layout = if self.collapsed(track) {
            Layout::Folded
        } else {
            Layout::Expanded {
                compact: self.compact_spacing(track),
            }
        };
        layout
            .dial((0., self.top(track)), index)
            .expect("303 rack dial")
    }

    pub(super) fn knob_center(&self, track: usize, index: usize) -> (f32, f32) {
        if track < 2 {
            self.bass_dial(track, index).center
        } else if self.collapsed(track) {
            (242. + 70. * index as f32, self.top(track) + 23.)
        } else {
            (
                52. + 54. * index as f32,
                self.top(track) + (self.row_height(track) * 0.34).max(f32::from(DIAL_CENTER_MIN)),
            )
        }
    }

    pub(super) fn fader(&self, track: usize) -> Bounds {
        let width = if track < 2 || self.collapsed(track) {
            119.
        } else {
            156.
        };
        let y = if self.collapsed(track) {
            self.top(track) + 34.
        } else if track < 2 {
            self.top(track) + 61. - 3. * self.compact_spacing(track)
        } else {
            self.channel_scope(track).y - 28.
        };
        Bounds::new(73., y, width, 18.)
    }

    pub(crate) fn channel_scope(&self, track: usize) -> Bounds {
        let bottom = self.rows[track].end;
        if track < 2 {
            let compact = self.compact_spacing(track);
            let y = self.top(track) + 92. - 8. * compact;
            Bounds::new(35., y, 157., bottom - 5. + 2. * compact - y)
        } else {
            // The fader and meter sit above the scope. Keep them below the
            // dial legends as the producer takes height away from this row.
            let (_, dial_y) = self.knob_center(track, 0);
            let scope_height = if track == 2 {
                SCOPE_HEIGHT_808
            } else {
                SCOPE_HEIGHT_909
            };
            let end = bottom - f32::from(SCOPE_MARGIN);
            let y = (end - f32::from(scope_height)).max(dial_y + f32::from(DIAL_TO_SCOPE));
            Bounds::new(36., y, 193., end - y)
        }
    }

    // Tighten the spacing below the bass faceplate's usual height. The drum
    // editors are always taller and share the normal pattern-bank spacing.
    fn compact_spacing(&self, track: usize) -> f32 {
        let bass = self.editors[0];
        let normal = f32::from(bass.preferred);
        ((normal - self.row_height(track)) / f32::from(KEY_HEIGHT.preferred - KEY_HEIGHT.minimum))
            .clamp(0., 1.)
    }

    pub(super) fn bank_panel(&self, track: usize) -> Bounds {
        Bounds::new(
            self.bank.start,
            self.top(track),
            self.bank.extent(),
            self.row_height(track),
        )
    }

    pub(super) fn bank_key(&self, track: usize, slot: usize) -> Bounds {
        let panel = self.bank_panel(track);
        let (top, height) = if self.collapsed(track) {
            (18., 20.)
        } else {
            let compact = self.compact_spacing(track);
            let top = spacing(BANK_TOP, compact);
            let key = spacing(BANK_KEY_HEIGHT, compact);
            let rows = f32::from(BANK_ROWS);
            // The two key rows and the footer share spare height equally.
            let spare =
                (panel.height - top - rows * key - COUNTER_HEIGHT - 2. * BANK_MARGIN).max(0.);
            (top, key + spare / (rows + 1.))
        };
        let counter = if self.collapsed(track) { 61. } else { 0. };
        let width = (panel.width - 2. * BANK_MARGIN - counter) / BANK_COLUMNS as f32;
        Bounds::new(
            panel.x + BANK_MARGIN + width * (slot % BANK_COLUMNS) as f32,
            panel.y + top + height * (slot / BANK_COLUMNS) as f32,
            width,
            height,
        )
    }

    pub(super) fn bank_length(&self, track: usize) -> Bounds {
        let panel = self.bank_panel(track);
        let y = if self.collapsed(track) {
            let label_height = 14.;
            panel.y + (panel.height - COUNTER_HEIGHT + label_height) * 0.5
        } else {
            let last = self.bank_key(track, crate::patterns::NAMES.len() - 1);
            let top = last.y + last.height;
            (top + panel.y + panel.height - COUNTER_HEIGHT) * 0.5
        };
        Bounds::new(
            self.bank.end - BANK_MARGIN - COUNTER_WIDTH,
            y,
            COUNTER_WIDTH,
            COUNTER_HEIGHT,
        )
    }

    pub(super) fn duplicate_key(&self, track: usize) -> Bounds {
        let last = self.bank_key(track, BANK_COLUMNS - 1);
        Bounds::new(last.x + last.width - 104., last.y - 17., 65., 15.)
    }

    pub(super) fn shuffle_key(&self, track: usize) -> Bounds {
        if self.collapsed(track) {
            let first = self.bank_key(track, 0);
            let copy = self.duplicate_key(track);
            Bounds::new(first.x, copy.y, copy.x - first.x - 2., copy.height)
        } else {
            let length = self.bank_length(track);
            Bounds::new(
                length.x - STEPS_LABEL_WIDTH - 54.,
                length.centered_y(20.),
                51.,
                20.,
            )
        }
    }

    pub(super) fn undo_copy_key(&self, track: usize) -> Bounds {
        let dup = self.duplicate_key(track);
        Bounds::new(dup.x + dup.width + 2., dup.y, 37., dup.height)
    }

    pub(super) fn shuffle_lamp(&self, track: usize) -> Bounds {
        let key = self.shuffle_key(track);
        Bounds::new(key.x + 3., key.centered_y(8.), 6., 8.)
    }

    pub(super) fn bar_selector(&self, track: usize) -> Bounds {
        if track < 2 {
            Bounds::new(self.time.start, self.top(track) + 1., BAR_WIDTH, 17.)
        } else {
            let length = self.bank_length(track);
            Bounds::new(
                self.bank.start + BANK_MARGIN,
                length.y + (length.height - 20.) * 0.5,
                73.,
                20.,
            )
        }
    }

    pub(super) fn bar_arrow(&self, track: usize, next: bool) -> Bounds {
        let b = self.bar_selector(track);
        Bounds::new(
            if next { b.x + b.width - 18. } else { b.x },
            b.y,
            18.,
            b.height,
        )
    }

    pub(super) fn bass_step(&self, track: usize, step: usize) -> Bounds {
        let cols = self.bass_columns;
        let pitch = self.time.extent() / cols as f32;
        let compact = self.compact_spacing(track);
        let top = self.top(track) + spacing(STEP_TOP, compact);
        let bottom = self.bass_action(track, BassAction::OctaveDown).y - f32::from(ACTION_GAP);
        let row_pitch = (bottom - top) / (STEPS / cols) as f32;
        Bounds::new(
            self.time.start + pitch * (step % cols) as f32,
            top + row_pitch * (step / cols) as f32,
            pitch - 5.,
            row_pitch - spacing(STEP_GAP, compact),
        )
    }

    pub(super) fn bass_action(&self, track: usize, action: BassAction) -> Bounds {
        let pitch = (self.time.extent() - 1.) / BassAction::ALL.len() as f32;
        let compact = self.compact_spacing(track);
        Bounds::new(
            self.time.start + pitch * f32::from(action as u8),
            self.rows[track].end - spacing(ACTION_BOTTOM, compact),
            pitch - 5.,
            25. - 5. * compact,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_keys_tile_the_bank_in_full_and_folded_racks() {
        for folded in [[false; 4], [true; 4]] {
            let art = RackLayout::for_view(
                RackView::FULL,
                RackSizing {
                    folded,
                    ..Default::default()
                },
            )
            .authored();
            for track in 0..4 {
                let first = art.bank_key(track, 0);
                let last = art.bank_key(track, crate::patterns::NAMES.len() - 1);
                let field = art.bank_length(track);
                let panel = art.bank_panel(track);
                let shuffle = art.shuffle_key(track);
                assert_eq!(field.x + field.width, art.bank.end - BANK_MARGIN);
                let fx = art.channel_fx(track);
                assert_eq!(fx.x + fx.width + f32::from(GAP), art.voice_panel_end(track));
                assert_eq!(fx.y, panel.y + f32::from(GAP));
                assert_eq!(
                    (panel.y, panel.height),
                    (art.top(track), art.row_height(track))
                );
                assert!(
                    art.bank_panel(track)
                        .contains(field.x + field.width - 1., field.y + field.height - 1.)
                );
                if art.collapsed(track) {
                    assert!(shuffle.x + shuffle.width < art.duplicate_key(track).x);
                    assert!(shuffle.y + shuffle.height < first.y);
                    assert!(last.x + last.width < field.x && first.width >= 17.);
                    assert!(fx.x + fx.width < art.knob_center(track, 0).0 - 22.);
                } else {
                    assert!(shuffle.x + shuffle.width < field.x - STEPS_LABEL_WIDTH);
                    assert!(shuffle.y >= last.y + last.height);
                    assert_eq!(
                        first.x - art.bank.start,
                        art.bank.end - (last.x + last.width)
                    );
                    assert!(field.y >= last.y + last.height && first.width >= 24.);
                    let above = field.y - (last.y + last.height);
                    let below = panel.y + panel.height - (field.y + field.height);
                    assert!((above - below).abs() < 0.001);
                    if track >= 2 {
                        let bar = art.bar_selector(track);
                        assert!(bar.x + bar.width < shuffle.x);
                        assert_eq!(bar.x, first.x);
                        assert!(
                            (bar.y + bar.height * 0.5 - field.y - field.height * 0.5).abs() < 0.001
                        );
                    } else {
                        assert_eq!(art.bar_selector(track).x, art.bass_step(track, 0).x);
                        let wave = art.waveform(track);
                        assert!(wave.x + wave.width < fx.x);
                    }
                }
                assert!(first.height >= 20.);
                for slot in 0..crate::patterns::NAMES.len() {
                    let key = art.bank_key(track, slot);
                    if slot % BANK_COLUMNS != 0 {
                        let left = art.bank_key(track, slot - 1);
                        assert_eq!(left.x + left.width, key.x);
                        assert!(!left.contains(key.x, key.y) && key.contains(key.x, key.y));
                    }
                    if slot >= BANK_COLUMNS {
                        let above = art.bank_key(track, slot - BANK_COLUMNS);
                        assert_eq!(above.y + above.height, key.y);
                        assert!(!above.contains(key.x, key.y) && key.contains(key.x, key.y));
                    }
                }
            }
        }
    }

    #[test]
    fn banks_and_mixers_fill_each_fitted_row_and_leave_only_the_seams() {
        use crate::panel::RACK_WIDTH;
        for (width, folded, view) in [
            (RACK_WIDTH, [false; 4], RackView::default()),
            (1820., [false, true, false, false], RackView::FULL),
        ] {
            let rack = RackLayout::for_window(
                view,
                RackSizing {
                    folded,
                    ..Default::default()
                },
                (width, view.height()),
            );
            let art = rack.authored();
            for t in 0..4 {
                let bank = art.bank_panel(t);
                let fit = rack.face_fit(t);
                let (_, bank_top) = fit.to_surface(bank.x.into(), bank.y.into());
                let (bank_right, bank_bottom) =
                    fit.to_surface((bank.x + bank.width).into(), (bank.y + bank.height).into());
                let mixer = rack.mixer(t);
                assert!((bank_top - f64::from(mixer.y)).abs() < 0.001);
                assert!((bank_bottom - f64::from(mixer.y + mixer.height)).abs() < 0.001);
                assert!(
                    (f64::from(mixer.x) - bank_right - f64::from(GAP) * fit.scale()).abs() < 0.001
                );
                assert!((width - (mixer.x + mixer.width) - f32::from(GAP)).abs() < 0.001);
                let strip = MixerStrip::new(mixer);
                assert!(strip.level.y + strip.level.height <= strip.meter.y);
                assert!(strip.meter.y + strip.meter.height <= strip.sends[0].y);
                assert!(strip.sends[1].y + strip.sends[1].height <= mixer.y + mixer.height);
            }
        }
    }

    #[test]
    fn every_fold_combination_allocates_the_height_through_to_the_footer() {
        for height in [MIN_HEIGHT, 679.5, 807., 1080., 2161.] {
            for mask in 0_u8..16 {
                let folded = core::array::from_fn(|track| mask & (1 << track) != 0);
                for weights in [
                    None,
                    Some([98., 110.5, 160.5, 182.]),
                    Some([1., 1., 4., 1.]),
                ] {
                    let rack = RackLayout::resolve(
                        1639.5,
                        height,
                        RackSizing {
                            folded,
                            weights,
                            ..Default::default()
                        },
                    );
                    assert_eq!(rack.rows.map(|r| !r.expanded), folded);
                    let footer = rack.footer_top;
                    let gates = rack.gates(3);
                    let rows_end = gates.y + gates.height;
                    let scope = rack.master_scope();
                    if folded == [true; 4] {
                        assert_eq!(rack.rows.map(|row| row.extent()), [f32::from(STRIP); 4]);
                        assert!(scope.y > rows_end && scope.height > 0.);
                        assert!((scope.y + scope.height - (footer - f32::from(GAP))).abs() < 0.001);
                    } else {
                        assert!((rows_end + f32::from(GAP) - footer).abs() < 0.001);
                        assert!(scope.y + scope.height <= rack.top(0));
                    }
                }
            }
        }
    }

    #[test]
    fn dragging_back_restores_the_measured_preferences() {
        let mut sizing = RackSizing {
            folded: [false, false, true, true],
            ..Default::default()
        };
        let rack = RackLayout::resolve(WIDTH, HEIGHT, sizing);
        let (_, pair) = rack
            .divider(0)
            .expect("both bass editors share spare height");
        let drag = DividerDrag::new(rack, sizing, pair, 0.);
        assert!(drag.update(10., &mut sizing));
        let resized = RackLayout::resolve(WIDTH, HEIGHT, sizing);
        assert!((resized.row_height(1) - rack.row_height(1) + 10.).abs() < 0.001);
        assert!(drag.update(0., &mut sizing));
        assert_eq!(sizing.weights, None);
    }

    #[test]
    fn drag_folds_exchange_height_locally_across_a_fixed_strip_and_shared_ruler() {
        // With the second bass and 909 tucked away, folding the 808 also
        // returns the shared ruler to the first bass. Folding the bass
        // instead keeps that ruler above the 808.
        for (source, receiver, direction) in [(2, 0, 1.), (0, 2, -1.)] {
            let mut sizing = RackSizing {
                folded: [false, true, false, true],
                weights: Some([105., 120., 190., 197.]),
                ..Default::default()
            };
            let original = RackLayout::resolve(WIDTH, HEIGHT, sizing);
            let (_, pair) = original.divider(0).expect("two open editors");
            let drag = DividerDrag::new(original, sizing, pair, 0.);
            let stop = original.row_height(source) - f32::from(original.editors[source].minimum);
            drag.update(direction * (stop + f32::from(GAP) - 1.), &mut sizing);
            assert!(!sizing.folded[source]);
            drag.update(direction * (stop + f32::from(GAP) + 1.), &mut sizing);
            assert!(sizing.folded[source]);
            let folded = RackLayout::resolve(WIDTH, HEIGHT, sizing);
            assert_eq!(folded.row_height(source), f32::from(STRIP));
            let expected = original.split_heights[receiver] + original.split_heights[source]
                - f32::from(STRIP)
                + original.ruler.extent()
                - folded.ruler.extent();
            assert!((folded.split_heights[receiver] - expected).abs() < 0.001);
            assert!((folded.row_height(1) - original.row_height(1)).abs() < 0.001);
            assert!((folded.row_height(3) - original.row_height(3)).abs() < 0.001);

            // Reopening with the fold triangle after release, or pulling
            // back to pointer-down during the drag, restores the stored split.
            let mut reopened = sizing;
            reopened.toggle_fold(source);
            assert_eq!(RackLayout::resolve(WIDTH, HEIGHT, reopened), original);
            drag.update(direction * (stop + 1.), &mut sizing);
            let at_stop = RackLayout::resolve(WIDTH, HEIGHT, sizing);
            assert!(!at_stop.collapsed(source));
            assert!(
                (at_stop.row_height(source) - f32::from(original.editors[source].minimum)).abs()
                    < 0.001
            );
            drag.update(0., &mut sizing);
            assert_eq!(RackLayout::resolve(WIDTH, HEIGHT, sizing), original);
        }
    }

    #[test]
    fn folding_beside_a_pinned_editor_keeps_the_other_open_editors_fixed() {
        let mut sizing = RackSizing {
            weights: Some([1., 118., 178., 178.]),
            ..Default::default()
        };
        let original = RackLayout::resolve(WIDTH, HEIGHT, sizing);
        assert_eq!(
            original.row_height(0),
            f32::from(original.editors[0].minimum)
        );
        let (_, pair) = original.divider(0).expect("two open editors");
        let drag = DividerDrag::new(original, sizing, pair, 0.);
        drag.update(400., &mut sizing);
        let folded = RackLayout::resolve(WIDTH, HEIGHT, sizing);
        assert!(folded.collapsed(1));
        for other in 2..4 {
            assert!((folded.top(other) - original.top(other)).abs() < 0.001);
            assert!((folded.row_height(other) - original.row_height(other)).abs() < 0.001);
        }
    }

    #[test]
    fn a_divider_at_both_playable_minima_still_offers_a_deliberate_fold() {
        let mut sizing = RackSizing::default();
        let original = RackLayout::resolve(WIDTH, MIN_HEIGHT, sizing);
        let (_, pair) = original.divider(2).expect("both drum editors are open");
        let drag = DividerDrag::new(original, sizing, pair, 0.);
        assert!(!drag.update(f32::from(GAP) - 1., &mut sizing));
        assert!(drag.update(f32::from(GAP), &mut sizing));
        let folded = RackLayout::resolve(WIDTH, MIN_HEIGHT, sizing);
        assert!(folded.collapsed(3));
        assert_eq!(folded.split_heights[..2], original.split_heights[..2]);
        assert_eq!(
            folded.split_heights[2] + f32::from(STRIP),
            original.split_heights[2] + original.split_heights[3]
        );
        assert!(drag.update(0., &mut sizing));
        assert_eq!(RackLayout::resolve(WIDTH, MIN_HEIGHT, sizing), original);
    }

    #[test]
    fn both_six_lane_drum_grids_have_the_same_minimum_and_preferred_height() {
        let rack = RackLayout::new(WIDTH, HEIGHT);
        let [bass, harmony, rhythm, drums] = rack.rows.map(Slot::extent);
        assert!((bass - harmony).abs() < 0.001);
        assert!((rhythm - drums).abs() < 0.001);
        let measured = rack.editors;
        assert_eq!(measured[2], measured[3]);
        assert!(
            (rhythm / bass - f32::from(measured[3].preferred) / f32::from(measured[0].preferred))
                .abs()
                < 0.001
        );
        let folded = RackLayout::resolve(
            WIDTH,
            HEIGHT,
            RackSizing {
                folded: [true, false, false, false],
                ..Default::default()
            },
        );
        assert!((folded.row_height(2) - folded.row_height(3)).abs() < 0.001);
        assert!(folded.split_heights[2] > rhythm);
        assert!((folded.row_height(2) - rhythm).abs() < 0.001);
    }

    #[test]
    fn an_instrument_can_raise_its_floor_independently_of_its_weight() {
        let sizing = RackSizing::default();
        let mut editors = editor_requests(STEPS / 2);
        let normal = sizing.weights(editors);
        // A hypothetical replacement for the second bass needs a larger keyboard.
        editors[1] = editors[1].with_minimum(165);
        assert_eq!(sizing.weights(editors), normal);
        let slots = sizing.rows(HEIGHT, editors);
        assert!((slots[ROW_SLOTS[1]].extent() - 165.).abs() < 0.001);
        assert!((slots[ROW_SLOTS[2]].extent() - slots[ROW_SLOTS[3]].extent()).abs() < 0.001);
        assert!(slots[ROW_SLOTS[0]].extent() >= f32::from(editors[0].minimum));
        editors[1] = editors[1].with_minimum(450);
        let required = minimum_rack_height(editors);
        assert!(required > HEIGHT);
        let slots = sizing.rows(required, editors);
        assert!((slots[ROW_SLOTS[1]].extent() - 450.).abs() < 0.001);
    }

    #[test]
    fn stacking_controls_measures_rows_while_parallel_columns_share_height() {
        let four = drum_editor(4, SCOPE_HEIGHT_808);
        let six = drum_editor(6, SCOPE_HEIGHT_909);
        assert_eq!((four.minimum, six.minimum), (120, 142));
        assert_eq!(six.preferred, 2 * GRID_MARGIN + 6 * LANE_PITCH.preferred);
        assert_eq!(
            drum_editor(7, SCOPE_HEIGHT_909).preferred,
            six.preferred + LANE_PITCH.preferred
        );
        assert_eq!(bass_editor(16), bass_editor(8)); // the keyboard still needs its height
        assert!(bass_editor(4).preferred > bass_editor(8).preferred);
    }

    #[test]
    fn the_bass_faceplate_keeps_its_proportions_when_the_drums_release_height() {
        let rack = RackLayout::new(WIDTH, HEIGHT);
        let locators = rack.locators();
        assert_eq!(rack.master_scope().x, locators.x + locators.width + 16.);
        assert_eq!(rack.master_scope().height, 38.);

        let bass = RackLayout::resolve(
            WIDTH,
            HEIGHT,
            RackSizing {
                folded: [false, false, true, true],
                ..RackSizing::default()
            },
        );
        assert!(bass.split_heights[0] > rack.split_heights[0]);
        assert!((bass.row_height(0) - rack.row_height(0)).abs() < 0.001);
        let art = bass.authored();
        assert_eq!(art.bass_step(0, STEPS - 1), rack.bass_step(0, STEPS - 1));
        assert_eq!(art.bass_key(0, 0), rack.bass_key(0, 0));
        assert_eq!(art.channel_scope(0), rack.channel_scope(0));
        let fit = bass.face_fit(0);
        assert_eq!(fit.scale(), 1.);
        let (_, top) = fit.to_surface(0., art.top(0).into());
        assert!((top - f64::from(bass.top(0))).abs() < 0.001);
        assert!(bass.master_scope().height > rack.master_scope().height);
    }

    #[test]
    fn the_step_keyboard_and_bank_keep_their_arrangement_across_frame_widths() {
        for width in [WIDTH, 1640., 2048.] {
            let art = RackLayout::new(width, HEIGHT).authored();
            let first = art.bass_step(0, 0);
            let ninth = art.bass_step(0, 8);
            let last = art.bass_step(0, 15);
            assert!(ninth.y > first.y && ninth.x == first.x);
            assert!(last.y == ninth.y && last.x + last.width < art.bank.start);
            assert_eq!(art.width, WIDTH);
        }
    }

    #[test]
    fn the_shortest_open_editors_keep_their_controls_and_labels() {
        for width in [WIDTH, 1640.] {
            let frame = RackLayout::new(width, MIN_HEIGHT);
            let rack = frame.authored();
            for (track, request) in rack.editors.into_iter().enumerate() {
                assert_eq!(frame.row_height(track), f32::from(request.minimum));
                let end = rack.top(track) + rack.row_height(track);
                let bank = rack.bank_key(track, 15);
                let bar = rack.bar_selector(track);
                assert!(bank.y + bank.height < rack.bank_length(track).y);
                if track < 2 {
                    assert!(bar.x >= rack.time.start && bar.x + bar.width <= rack.time.end);
                    assert!(bar.y + bar.height <= rack.bass_step(track, 0).y);
                } else {
                    assert!(bar.x + bar.width <= rack.bank_length(track).x - STEPS_LABEL_WIDTH);
                }
                assert!(bar.y + bar.height < end);
                let scope = rack.channel_scope(track);
                assert!(scope.height >= 10. && scope.y + scope.height < end);
                if track < 2 {
                    let key = rack.bass_key(track, 0);
                    let accidental = rack.bass_key(track, 1);
                    assert!(accidental.height >= 20. && accidental.height < key.height);
                    assert!(key.y + key.height < end);
                    let last = rack.bass_step(track, STEPS - 1);
                    let action = rack.bass_action(track, BassAction::OctaveUp);
                    assert!(last.height >= 21. && last.y + last.height < action.y);
                    assert!(action.y + action.height < end);
                } else {
                    let (_, dial) = rack.knob_center(track, 0);
                    assert!(dial + 28. <= rack.fader(track).y);
                    assert!(rack.cell(track, 0, 0).height >= 18.);
                }
            }
        }
    }
}
