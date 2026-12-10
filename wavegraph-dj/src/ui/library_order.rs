//! Display order is independent of the track indices used by decks and analysis workers.
use wavegraph_media::{MusicalMetadata, Track, key::Key};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Column {
    Title,
    #[default]
    Artist,
    Album,
    Bpm,
    Key,
}

impl Column {
    pub(super) const ALL: [Self; 5] =
        [Self::Title, Self::Artist, Self::Album, Self::Bpm, Self::Key];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Artist => "Artist",
            Self::Album => "Album",
            Self::Bpm => "BPM",
            Self::Key => "Key",
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sort {
    pub(super) column: Column,
    pub(super) descending: bool,
}

#[derive(Default)]
struct ColumnOrder {
    rows: Vec<usize>,
    known: usize,
}

fn rank<T>(value: Option<T>, row: usize) -> (bool, Option<T>, usize) {
    (value.is_none(), value, row)
}

impl ColumnOrder {
    fn new<T: Ord>(values: impl Iterator<Item = Option<T>>) -> Self {
        let mut ranks: Vec<_> = values.enumerate().map(|(row, v)| rank(v, row)).collect();
        ranks.sort_unstable();
        Self {
            known: ranks.partition_point(|r| !r.0),
            rows: ranks.into_iter().map(|r| r.2).collect(),
        }
    }

    // Reversing just the known prefix keeps missing fields at the bottom both ways.
    fn position(&self, index: usize, descending: bool) -> usize {
        if descending && index < self.known {
            self.known.saturating_sub(1).saturating_sub(index)
        } else {
            index
        }
    }

    fn replace<T: Copy + Ord>(
        &mut self,
        row: usize,
        old: Option<T>,
        new: Option<T>,
        value: impl Fn(usize) -> Option<T>,
    ) {
        let previous = self
            .rows
            .binary_search_by_key(&rank(old, row), |&i| rank(value(i), i))
            .expect("each track has an entry in every column order");
        self.rows.remove(previous);
        let next = rank(new, row);
        let position = self.rows.partition_point(|&i| rank(value(i), i) < next);
        self.rows.insert(position, row);
        self.known = self
            .known
            .saturating_sub(usize::from(old.is_some()))
            .saturating_add(usize::from(new.is_some()));
    }
}

#[derive(Default)]
pub(super) struct LibraryRows {
    orders: [ColumnOrder; 5],
    music: Vec<MusicalMetadata>,
    pub(super) sort: Sort,
    /// Position in the current display order, also used by the browse encoder.
    pub(super) selected: Option<usize>,
}

impl LibraryRows {
    /// Build the permutations on the folder-scanning worker. Header clicks only switch views.
    pub(super) fn new<'a>(
        tracks: impl Iterator<Item = &'a Track> + Clone,
        music: Vec<MusicalMetadata>,
    ) -> Self {
        let text = |s: &str| (!s.is_empty()).then(|| s.to_lowercase());
        let orders = [
            ColumnOrder::new(tracks.clone().map(|t| text(&t.title))),
            ColumnOrder::new(tracks.clone().map(|t| text(&t.artist))),
            ColumnOrder::new(tracks.map(|t| text(&t.album))),
            ColumnOrder::new(music.iter().map(|m| m.bpm_tenths)),
            ColumnOrder::new(music.iter().map(|m| m.key.map(Key::camelot_index))),
        ];
        Self {
            orders,
            music,
            ..Self::default()
        }
    }

    pub(super) fn music(&self, row: usize) -> MusicalMetadata {
        self.music[row]
    }

    pub(super) fn row(&self, position: usize) -> usize {
        let order = &self.orders[self.sort.column as usize];
        order.rows[order.position(position, self.sort.descending)]
    }

    pub(super) fn selected_row(&self) -> Option<usize> {
        self.selected.map(|position| self.row(position))
    }

    fn locate(&self, row: usize) -> Option<usize> {
        let order = &self.orders[self.sort.column as usize];
        order
            .rows
            .iter()
            .position(|&i| i == row)
            .map(|i| order.position(i, self.sort.descending))
    }

    pub(super) fn select(&mut self, row: usize, position: usize) {
        // Analysis can move a row between painting it and receiving its click.
        self.selected = if self.row(position) == row {
            Some(position)
        } else {
            self.locate(row)
        };
    }

    pub(super) fn sort_by(&mut self, column: Column) {
        let selected = self.selected_row();
        self.sort.descending = self.sort.column == column && !self.sort.descending;
        self.sort.column = column;
        self.selected = selected.and_then(|row| self.locate(row));
    }

    pub(super) fn update(&mut self, row: usize, new: MusicalMetadata) -> bool {
        let Some(&old) = self.music.get(row) else {
            return false;
        };
        if old == new {
            return false;
        }
        let selected = self.selected_row();
        let bpm_changed = old.bpm_tenths != new.bpm_tenths;
        let key_changed = old.key != new.key;
        if bpm_changed {
            self.orders[Column::Bpm as usize].replace(row, old.bpm_tenths, new.bpm_tenths, |i| {
                self.music[i].bpm_tenths
            });
        }
        if key_changed {
            self.orders[Column::Key as usize].replace(
                row,
                old.key.map(Key::camelot_index),
                new.key.map(Key::camelot_index),
                |i| self.music[i].key.map(Key::camelot_index),
            );
        }
        self.music[row] = new;
        if (self.sort.column == Column::Bpm && bpm_changed)
            || (self.sort.column == Column::Key && key_changed)
        {
            self.selected = selected.and_then(|id| self.locate(id));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU16;

    fn music(bpm: u16, key: &str) -> MusicalMetadata {
        MusicalMetadata {
            bpm_tenths: NonZeroU16::new(bpm),
            key: Key::from_label(key),
        }
    }

    fn rows() -> LibraryRows {
        let tracks = [
            ("Zebra", "moss", "Beta"),
            ("alpha", "Pine", ""),
            ("Beta", "", "amber"),
            ("echo", "cedar", "Cobalt"),
        ]
        .map(|(title, artist, album)| Track {
            path: title.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
        });
        LibraryRows::new(
            tracks.iter(),
            vec![
                music(1200, "10A"),
                music(990, "2B"),
                music(0, ""),
                music(1500, "2A"),
            ],
        )
    }

    fn ids(rows: &LibraryRows) -> Vec<usize> {
        (0..rows.music.len()).map(|i| rows.row(i)).collect()
    }

    #[test]
    fn every_header_sorts_in_both_directions_and_leaves_missing_fields_last() {
        let mut rows = rows();
        assert_eq!(ids(&rows), [3, 0, 1, 2]);
        rows.select(1, 2);
        for (column, ascending, descending) in [
            (Column::Title, [1, 2, 3, 0], [0, 3, 2, 1]),
            (Column::Artist, [3, 0, 1, 2], [1, 0, 3, 2]),
            (Column::Album, [2, 0, 3, 1], [3, 0, 2, 1]),
            (Column::Bpm, [1, 0, 3, 2], [3, 0, 1, 2]),
            (Column::Key, [3, 1, 0, 2], [0, 1, 3, 2]),
        ] {
            rows.sort_by(column);
            assert_eq!(ids(&rows), ascending);
            assert_eq!(rows.selected_row(), Some(1));
            rows.sort_by(column);
            assert_eq!(ids(&rows), descending);
            assert_eq!(rows.selected_row(), Some(1));
        }
    }

    #[test]
    fn analysis_moves_only_the_changed_track_and_keeps_selection_on_its_recording() {
        let mut rows = rows();
        rows.sort_by(Column::Key);
        rows.select(2, 3);
        assert!(rows.update(2, music(1195, "1B")));
        assert_eq!(ids(&rows), [2, 3, 1, 0]);
        assert_eq!(rows.selected, Some(0));
        rows.select(3, 0); // Click from before the key update.
        assert_eq!(rows.selected_row(), Some(3));
        rows.sort_by(Column::Bpm);
        assert_eq!(ids(&rows), [1, 2, 0, 3]);
        assert!(!rows.update(2, music(1195, "1B")));
        assert!(!rows.update(40, music(1195, "1B")));
        assert!(rows.update(0, music(1195, "1B")));
        rows.sort_by(Column::Bpm);
        assert_eq!(ids(&rows), [3, 2, 0, 1]);
        assert!(rows.update(3, MusicalMetadata::default()));
        assert_eq!(ids(&rows), [2, 0, 1, 3]);
        assert_eq!(rows.selected_row(), Some(3));
    }

    #[test]
    fn every_wheel_label_has_a_distinct_color_in_wheel_order() {
        let mut colors = Vec::new();
        for number in 1..=12 {
            for suffix in ["A", "B"] {
                let label = format!("{number}{suffix}");
                let key = Key::from_label(&label).expect("known key");
                assert_eq!(key.camelot(), label);
                assert_eq!(key.camelot_index(), colors.len());
                let color = super::super::KEY_COLORS[key.camelot_index()];
                assert!(!colors.contains(&color));
                colors.push(color);
            }
        }
    }
}
