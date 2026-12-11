//! Render the transport through the same DSP graph as the speakers.
use super::Project;
use crate::panel::song::Source;
use core::sync::atomic::{AtomicU64, Ordering};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Write},
    path::Path,
};
use wavegraph::{MidiCommand, OutputMode, SAMPLE_RATE};

/// Commit only a complete, flushed file. A failed export preserves an existing destination.
pub(crate) fn write_file(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (temporary, file) = loop {
        let name = format!(
            ".wg338-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let temporary = path.with_file_name(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        let mut writer = BufWriter::new(file);
        write(&mut writer)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

fn boundary(bars: u8, bpm: u16) -> u32 {
    (u64::from(bars) * 240 * u64::from(SAMPLE_RATE)).div_ceil(u64::from(bpm)) as u32
}

pub(crate) fn export(project: &Project, dest: &mut impl Write) -> io::Result<()> {
    let super::Opened {
        mut session,
        editor,
        panel,
    } = project.open(OutputMode::Headless)?;
    let bars = if panel.sync.source == Source::Song {
        let bars = panel.take_bars(&editor);
        if bars == 0 {
            return Err(io::Error::other(
                "Record a take or select Pattern to export",
            ));
        }
        bars
    } else {
        0
    };
    let (first, last) = panel.sync.loop_bars.bounds(bars);
    let first = boundary(first - 1, editor.tempo());
    let end = boundary(last, editor.tempo());
    let bytes = (end - first) * 6;
    dest.write_all(b"RIFF")?;
    dest.write_all(&(bytes + 36).to_le_bytes())?;
    dest.write_all(b"WAVEfmt ")?;
    for field in [
        16_u32.to_le_bytes(),
        [1, 0, 2, 0],
        SAMPLE_RATE.to_le_bytes(),
        (SAMPLE_RATE * 6).to_le_bytes(),
        [6, 0, 24, 0],
    ] {
        dest.write_all(&field)?;
    }
    dest.write_all(b"data")?;
    dest.write_all(&bytes.to_le_bytes())?;
    // Pre-roll from bar one for the preceding notes, automation, and effect history.
    editor.set_take_loop(None)?;
    editor.control().send(MidiCommand::Play)?;

    // The first pull applies Play. Discard only the frames before the first
    // locator so an excerpt shares its complete DSP history with a full export.
    let mut frame = 0;
    while frame < end {
        let (samples, _) = session.render_block()?;
        for pair in samples {
            if frame >= end {
                break;
            }
            if frame >= first {
                for v in pair {
                    dest.write_all(&v.clamp(-8_388_608, 8_388_607).to_le_bytes()[..3])?;
                }
            }
            frame += 1;
        }
    }
    Ok(())
}
