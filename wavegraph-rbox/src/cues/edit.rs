use super::{Format, InvalidCues, List, parse, word};
use alloc::{vec, vec::Vec};

/// An ANLZ container holding an empty extended hot cue list, for an ordinary audio file.
#[must_use]
pub fn empty_cue_file() -> Vec<u8> {
    let mut bytes = b"PMAI".to_vec();
    for word in [28_u32, 48, 1, 0x10000, 0x10000, 0] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(b"PCO2");
    for word in [20_u32, 20, 1, 0] {
        bytes.extend(word.to_be_bytes());
    }
    bytes
}

fn entry(format: Format, slot: u8, ms: u32) -> Vec<u8> {
    // Match the fixed, comment-free point records produced by rekordbox 7.
    let (header, length) = match format {
        Format::Basic => (28_u32, 56_u8),
        Format::Extended => (16, 88),
    };
    let mut entry = vec![0; usize::from(length)];
    entry[..4].copy_from_slice(&format.entry());
    entry[4..8].copy_from_slice(&header.to_be_bytes());
    entry[8..12].copy_from_slice(&u32::from(length).to_be_bytes());
    entry[12..16].copy_from_slice(&(u32::from(slot) + 1).to_be_bytes());
    if format == Format::Basic {
        entry[20..24].copy_from_slice(&0x10000_u32.to_be_bytes());
        entry[24..28].fill(0xff);
    } else {
        entry[29] = 1;
        entry[45..48].copy_from_slice(&[0x00, 0xc4, 0x32]);
    }
    let position = &mut entry[format.kind()..];
    position[..4].copy_from_slice(&[1, 0, 3, 0xe8]);
    position[4..8].copy_from_slice(&ms.to_be_bytes());
    position[8..12].fill(0xff);
    entry
}

/// Set or clear one zero-based hot cue in the file's native list. Preserves comments,
/// colors and unknown fields on an existing point, and all unrelated records and tags.
/// In an EXT with both formats, an empty legacy placeholder stays empty.
/// Returns whether any bytes changed. A basic list by itself supports A–C.
/// An error leaves the input unchanged.
/// # Errors
/// Reports an invalid file, slot, unsupported list or attempted move of a hot loop.
pub fn edit_hot_cue(
    file: &mut Vec<u8>,
    slot: u8,
    time_ms: Option<u32>,
) -> Result<bool, InvalidCues> {
    let [basic, extended] = parse(file)?;
    if slot >= 8 || (extended.is_none() && (basic.is_none() || slot >= 3)) {
        return Err(InvalidCues);
    }
    let basic = basic.filter(|l| slot < 3 && (extended.is_none() || l.count != 0));
    match (basic, extended) {
        (Some(a), Some(b)) => {
            // Edit the later section first to keep the earlier offsets valid.
            // Publish both changes together, even if one list contains a hot loop.
            let (last, first) = if a.start > b.start { (a, b) } else { (b, a) };
            let mut updated = file.clone();
            let changed_last = edit_list(&mut updated, last, slot, time_ms)?;
            let changed_first = edit_list(&mut updated, first, slot, time_ms)?;
            if changed_last || changed_first {
                *file = updated;
            }
            Ok(changed_last || changed_first)
        }
        (Some(list), None) | (None, Some(list)) => edit_list(file, list, slot, time_ms),
        (None, None) => Err(InvalidCues),
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "parse validated each offset against the file and the slot is bounded."
)]
fn edit_list(
    file: &mut Vec<u8>,
    list: List,
    slot: u8,
    ms: Option<u32>,
) -> Result<bool, InvalidCues> {
    let range = list.entries[usize::from(slot)].as_ref();
    if let (Some(range), Some(ms)) = (range, ms) {
        if list.points[usize::from(slot)] == Some(ms) {
            return Ok(false);
        }
        let kind = range.start + list.format.kind();
        if file[kind] != 1 {
            return Err(InvalidCues);
        }
        file[kind + 4..kind + 8].copy_from_slice(&ms.to_be_bytes());
        return Ok(true);
    }
    let (range, replacement, count) = match (range, ms) {
        (Some(range), None) => (range.clone(), Vec::new(), list.count.checked_sub(1)),
        (None, Some(ms)) => (
            list.end..list.end,
            entry(list.format, slot, ms),
            list.count.checked_add(1),
        ),
        _ => return Ok(false),
    };
    let shift = |n: u32| {
        n.checked_sub(u32::try_from(range.len()).ok()?)?
            .checked_add(u32::try_from(replacement.len()).ok()?)
    };
    let file_len = shift(word(file, 8)?).ok_or(InvalidCues)?;
    let section_len = shift(word(file, list.start + 8)?).ok_or(InvalidCues)?;
    let count = count.ok_or(InvalidCues)?;
    file.splice(range, replacement);
    file[8..12].copy_from_slice(&file_len.to_be_bytes());
    file[list.start + 8..list.start + 12].copy_from_slice(&section_len.to_be_bytes());
    let offset = list.start + list.format.count();
    file[offset..offset + 2].copy_from_slice(&count.to_be_bytes());
    Ok(true)
}
