//! Cue-list interoperability and lossless single-pad edits.
#![cfg(feature = "std")]

use std::io::{self, Read as _};
use wavegraph_rbox::{
    anlz::{self, Section},
    cues::{HotCueList, edit_hot_cue, empty_cue_file, hot_cues},
};

fn legacy() -> io::Result<Vec<u8>> {
    // Sparse PCPT records, in descending pad order like a rekordbox 7 USB export.
    let mut header = vec![0, 0, 0, 1, 0, 0, 0, 2, 255, 255, 255, 255];
    for (slot, time) in [(3u32, 64_026u32), (1, 0)] {
        let mut record = [0; 56];
        record[..4].copy_from_slice(b"PCPT");
        record[7] = 28;
        record[11] = 56;
        record[12..16].copy_from_slice(&slot.to_be_bytes());
        record[28] = 1;
        record[32..36].copy_from_slice(&time.to_be_bytes());
        header.extend(record);
    }
    let mut data = [header.as_slice(), b"opaque bytes".as_slice()];
    let mut file = Vec::new();
    anlz::write_to(
        &mut file,
        &[
            Section::Other {
                tag: *b"PCOB",
                header_extra: 12,
                bytes: 124,
            },
            Section::other(*b"TEST", 12),
        ],
        |i, buf| data[i].read(buf),
    )?;
    Ok(file)
}

#[test]
fn legacy_cues_and_unrelated_bytes_round_trip() -> Result<(), Box<dyn core::error::Error>> {
    let mut file = legacy()?;
    let original = file.clone();
    let Some(HotCueList::Basic(points)) = hot_cues(&file)? else {
        return Err("expected legacy list".into());
    };
    assert_eq!(
        points,
        [Some(0), None, Some(64_026), None, None, None, None, None]
    );
    assert!(edit_hot_cue(&mut file, 1, Some(1000))?);
    assert!(file.ends_with(b"opaque bytes"));
    assert!(!edit_hot_cue(&mut file, 1, Some(1000))?);
    assert!(edit_hot_cue(&mut file, 1, None)?);
    assert_eq!(file, original);
    assert!(edit_hot_cue(&mut file, 7, Some(8000)).is_err());
    Ok(())
}

#[test]
fn extended_hot_loops_and_hidden_memory_lists_survive_another_pad_edit()
-> Result<(), Box<dyn core::error::Error>> {
    let mut file = empty_cue_file();
    edit_hot_cue(&mut file, 7, Some(12_345))?;
    // PCP2 can have a loop, arbitrary comment and color, and device-private tail bytes.
    file[48 + 16] = 2;
    file[48 + 24..48 + 28].copy_from_slice(&18_765u32.to_be_bytes());
    file[48 + 40..48 + 44].copy_from_slice(&4u32.to_be_bytes());
    file[48 + 44..48 + 48].copy_from_slice(&[0, b'H', 0, 0]);
    file[48 + 48..48 + 52].copy_from_slice(&[0x0d, 0x10, 0xba, 0x56]);
    // Append a separate memory list containing the same bytes, but with slot zero.
    let mut memory = file[28..].to_vec();
    memory[12..16].fill(0);
    memory[20 + 12..20 + 16].fill(0);
    file.extend(&memory);
    let len = u32::try_from(file.len())?;
    file[8..12].copy_from_slice(&len.to_be_bytes());
    let original = file.clone();
    assert_eq!(hot_cues(&file)?.ok_or("no list")?.points()[7], Some(12_345));
    assert!(edit_hot_cue(&mut file, 7, Some(999)).is_err());
    edit_hot_cue(&mut file, 3, Some(2000))?;
    assert!(file.ends_with(&memory));
    edit_hot_cue(&mut file, 3, None)?;
    assert_eq!(file, original);
    Ok(())
}

#[test]
fn two_populated_formats_are_edited_together() -> Result<(), Box<dyn core::error::Error>> {
    let mut file = legacy()?;
    let mut extended = empty_cue_file();
    edit_hot_cue(&mut extended, 0, Some(0))?;
    file.extend_from_slice(&extended[28..]);
    let size = u32::try_from(file.len())?;
    file[8..12].copy_from_slice(&size.to_be_bytes());
    let at = file
        .windows(4)
        .rposition(|tag| tag == b"PCPT")
        .ok_or("missing A")?;
    file[at + 28] = 2;
    let original = file.clone();
    assert!(edit_hot_cue(&mut file, 0, Some(3000)).is_err());
    assert_eq!(file, original);
    assert!(edit_hot_cue(&mut file, 0, None)?);
    assert_eq!(hot_cues(&file)?.ok_or("no list")?.points()[0], None);
    Ok(())
}

#[test]
fn truncated_or_conflicting_lists_are_rejected() -> Result<(), Box<dyn core::error::Error>> {
    let mut file = empty_cue_file();
    edit_hot_cue(&mut file, 0, Some(0))?;
    for n in 0..file.len() {
        assert!(hot_cues(&file[..n]).is_err());
    }
    let mut duplicate = file.clone();
    duplicate.extend_from_slice(&file[48..]);
    let len = u32::try_from(duplicate.len())?;
    duplicate[8..12].copy_from_slice(&len.to_be_bytes());
    duplicate[36..40].copy_from_slice(&(len - 28).to_be_bytes());
    duplicate[44..46].copy_from_slice(&2u16.to_be_bytes());
    assert!(hot_cues(&duplicate).is_err());
    file[48 + 8..48 + 12].fill(0xff);
    assert!(edit_hot_cue(&mut file, 4, Some(70)).is_err());
    Ok(())
}
