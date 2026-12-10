//! Hot cue positions in rekordbox ANLZ files. Times are milliseconds on the track timeline.
//! See the [cue layouts](https://djl-analysis.deepsymmetry.org/rekordbox-export-analysis/anlz.html).

use core::{fmt, ops::Range};

#[cfg(feature = "std")]
mod edit;
#[cfg(feature = "std")]
pub use edit::{edit_hot_cue, empty_cue_file};

/// Hot cues A through H, indexed from zero. A hot loop contributes its start point.
pub type HotCues = [Option<u32>; 8];

/// The cue list chosen from one companion. Extended lists include slots D–H.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum HotCueList {
    /// Legacy `PCOB` list.
    Basic(HotCues),
    /// `PCO2` list, including an explicitly empty one.
    Extended(HotCues),
}

impl HotCueList {
    /// Positions in milliseconds, by pad number.
    #[must_use]
    pub const fn points(self) -> HotCues {
        match self {
            Self::Basic(points) | Self::Extended(points) => points,
        }
    }
}

/// A malformed or ambiguous ANLZ cue list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidCues;
impl fmt::Display for InvalidCues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid ANLZ hot cue list")
    }
}
impl core::error::Error for InvalidCues {}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Format {
    Basic,
    Extended,
}
impl Format {
    fn count(self) -> usize {
        match self {
            Self::Basic => 18,
            Self::Extended => 16,
        }
    }
    fn entry(self) -> [u8; 4] {
        match self {
            Self::Basic => *b"PCPT",
            Self::Extended => *b"PCP2",
        }
    }
    fn kind(self) -> usize {
        match self {
            Self::Basic => 28,
            Self::Extended => 16,
        }
    }
}

fn word(bytes: &[u8], at: usize) -> Result<u32, InvalidCues> {
    let bytes = bytes
        .get(at..)
        .and_then(|s| s.first_chunk())
        .ok_or(InvalidCues)?;
    Ok(u32::from_be_bytes(*bytes))
}

#[cfg_attr(
    not(feature = "std"),
    allow(dead_code, reason = "The host editor also uses the section offsets.")
)]
struct List {
    start: usize,
    end: usize,
    format: Format,
    count: u16,
    entries: [Option<Range<usize>>; 8],
    points: HotCues,
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "All offsets are bounded by the enclosing, validated slice."
)]
fn parse(file: &[u8]) -> Result<[Option<List>; 2], InvalidCues> {
    let len = |bytes: &[u8], at| usize::try_from(word(bytes, at)?).map_err(|_| InvalidCues);
    let total = len(file, 8)?;
    let mut start = len(file, 4)?;
    if !file.starts_with(b"PMAI")
        || !(12..=file.len()).contains(&total)
        || !(12..=total).contains(&start)
    {
        return Err(InvalidCues);
    }
    let mut lists = [None, None];
    while start < total {
        let rest = &file[start..total];
        let header = len(rest, 4)?;
        let section = rest.get(..len(rest, 8)?).ok_or(InvalidCues)?;
        if !(12..=section.len()).contains(&header) {
            return Err(InvalidCues);
        }
        let end = start + section.len();
        let format = match &section[..4] {
            b"PCOB" => Format::Basic,
            b"PCO2" => Format::Extended,
            _ => {
                start = end;
                continue;
            }
        };
        if word(&section[..header], 12)? == 1 {
            let count_at = format.count();
            let count = u16::from_be_bytes(
                *section[..header]
                    .get(count_at..)
                    .and_then(|s| s.first_chunk())
                    .ok_or(InvalidCues)?,
            );
            let mut list = List {
                start,
                end,
                format,
                count,
                entries: Default::default(),
                points: [None; 8],
            };
            let mut pos = header;
            for _ in 0..count {
                let rest = &section[pos..];
                let entry = rest.get(..len(rest, 8)?).ok_or(InvalidCues)?;
                if !entry.starts_with(&format.entry())
                    || !(12..=entry.len()).contains(&len(entry, 4)?)
                {
                    return Err(InvalidCues);
                }
                let number = word(entry, 12)?;
                let kind = format.kind();
                let time = word(entry, kind + 4)?;
                if let Some(index) = number
                    .checked_sub(1)
                    .and_then(|i| usize::try_from(i).ok())
                    .filter(|&i| i < 8)
                {
                    if list.entries[index]
                        .replace(start + pos..start + pos + entry.len())
                        .is_some()
                    {
                        return Err(InvalidCues);
                    }
                    if matches!(entry[kind], 1 | 2) {
                        list.points[index] = Some(time);
                    }
                }
                pos += entry.len();
            }
            if pos != section.len() || lists[format as usize].replace(list).is_some() {
                return Err(InvalidCues);
            }
        }
        start = end;
    }
    Ok(lists)
}

/// Read the extended hot cue list, falling back to the basic list when absent.
/// `None` means this file has no hot cue list. An empty list is authoritative.
/// Memory cues and memory loops belong to another list.
/// # Errors
/// Returns an error for inconsistent section or entry lengths or duplicate slots.
pub fn hot_cues(file: &[u8]) -> Result<Option<HotCueList>, InvalidCues> {
    let [basic, extended] = parse(file)?;
    Ok(extended
        .map(|list| HotCueList::Extended(list.points))
        .or_else(|| basic.map(|list| HotCueList::Basic(list.points))))
}
