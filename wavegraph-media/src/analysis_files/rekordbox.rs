use super::AnalysisFiles;
use crate::{ExportPath, TrackSource, source::in_directory};
use alloc::{collections::BTreeMap, sync::Arc};
use cap_std::fs::Dir;
use core::num::NonZeroU16;
use std::{
    io,
    path::{Path, PathBuf},
};
use wavegraph_rbox::anlz::{self, Event};

/// Members of a rekordbox per-track analysis set.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum AnalysisKind {
    /// Primary grid and overview.
    Dat,
    /// Extended analysis including scrolling waveforms.
    Ext,
    /// Additional device-specific analysis.
    TwoEx,
}

/// Vendor analysis files matched to one recording by their embedded path.
#[derive(Debug)]
pub struct RekordboxAnalysis {
    pub(super) files: [Option<TrackSource>; 3],
    bpm: Option<NonZeroU16>,
}
impl RekordboxAnalysis {
    /// Tempo in tenths of a BPM when the primary grid has one consistent tempo.
    #[must_use]
    pub const fn constant_bpm(&self) -> Option<NonZeroU16> {
        self.bpm
    }
    /// Stream a companion's records. Returns false if this companion is absent.
    /// # Errors
    /// Reports file access or invalid ANLZ data.
    pub fn read(&self, kind: AnalysisKind, visit: impl FnMut(Event<'_>)) -> io::Result<bool> {
        let Some(source) = &self.files[kind as usize] else {
            return Ok(false);
        };
        anlz::read_from(source.open()?, visit)?;
        Ok(true)
    }
}
const TREE: &str = "PIONEER/USBANLZ";
fn kind(path: &Path) -> Option<AnalysisKind> {
    let stem = path.file_stem()?.to_str()?;
    if !stem.get(..4)?.eq_ignore_ascii_case("ANLZ")
        || stem.len() != 8
        || !stem[4..].bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let ext = path.extension()?;
    if ext.eq_ignore_ascii_case("dat") {
        Some(AnalysisKind::Dat)
    } else if ext.eq_ignore_ascii_case("ext") {
        Some(AnalysisKind::Ext)
    } else if ext.eq_ignore_ascii_case("2ex") {
        Some(AnalysisKind::TwoEx)
    } else {
        None
    }
}

fn inspect(source: &TrackSource) -> Option<(PathBuf, Option<NonZeroU16>)> {
    let file = source.open().ok()?;
    if file.metadata().ok()?.len() > 64 * 1024 * 1024 {
        return None;
    }
    path_and_tempo(file)
}

pub(super) fn path_and_tempo(file: impl io::Read) -> Option<(PathBuf, Option<NonZeroU16>)> {
    let mut path = Vec::new();
    let mut ended = false;
    let mut valid = true;
    let mut consistent = true;
    let mut tempo = None;
    anlz::read_from(file, |event| match event {
        Event::PathUnit(_) if ended || path.len() > 4096 => valid = false,
        Event::PathUnit(0) => ended = true,
        Event::PathUnit(unit) => path.push(unit),
        Event::Beat {
            tempo_centi_bpm, ..
        } => {
            if tempo.is_some_and(|v| v != tempo_centi_bpm) || tempo_centi_bpm == 0 {
                consistent = false;
            }
            tempo = Some(tempo_centi_bpm);
        }
        _ => {}
    })
    .ok()?;
    if !valid || !ended {
        return None;
    }
    let path = String::from_utf16(&path).ok()?;
    let path = PathBuf::from(ExportPath::parse(&path).ok()?.as_str());
    let bpm = tempo
        .filter(|_| consistent)
        .and_then(|v| NonZeroU16::new((v / 10).saturating_add(u16::from(v % 10 >= 5))));
    Some((path, bpm))
}

#[derive(Default)]
struct Set {
    files: [Option<TrackSource>; 3],
    bpm: Option<NonZeroU16>,
    ambiguous: bool,
}

/// Each distinct basename is a set. Do not combine companions from different exports.
pub(crate) fn associate(entries: &mut [crate::LibraryEntry]) {
    let Some(first) = entries.first() else { return };
    let root = first.root.clone();
    let mut sets: BTreeMap<PathBuf, Option<(PathBuf, Set)>> = entries
        .iter()
        .filter(|entry| entry.vendor_analysis.is_none())
        .map(|entry| (entry.track().path.clone(), None))
        .collect();
    let mut pending = if !sets.is_empty() {
        vec![PathBuf::from(TREE)]
    } else {
        Vec::new()
    };
    while let Some(parent) = pending.pop() {
        let Ok(children) = in_directory(&root, &parent, Dir::entries) else {
            continue;
        };
        for child in children.flatten() {
            let Ok(ty) = child.file_type() else { continue };
            let name = parent.join(child.file_name());
            if ty.is_dir() {
                pending.push(name);
                continue;
            }
            let Some(kind) = kind(&name).filter(|_| ty.is_file()) else {
                continue;
            };
            let stem = name.with_extension("");
            let source = TrackSource::scoped(root.clone(), name);
            let Some((track, bpm)) = inspect(&source) else {
                continue;
            };
            let Some(slot) = sets.get_mut(&track) else {
                continue;
            };
            let (first, set) = slot.get_or_insert_with(|| (stem.clone(), Set::default()));
            if first != &stem {
                set.ambiguous = true;
                continue;
            }
            if set.files[kind as usize].replace(source).is_some() {
                set.ambiguous = true;
            }
            if kind == AnalysisKind::Dat {
                set.bpm = bpm;
            }
        }
    }
    for entry in entries {
        let mut files = AnalysisFiles::adjacent(entry.source());
        files.tagged_tempo = entry.metadata().musical.bpm_tenths;
        files.rekordbox = if let Some(expected) = &entry.vendor_analysis {
            from_reference(&root, &entry.track().path, expected).map(Arc::new)
        } else {
            sets.get(&entry.track().path)
                .and_then(Option::as_ref)
                .map(|(_, set)| set)
                .filter(|s| !s.ambiguous)
                .map(|s| {
                    Arc::new(RekordboxAnalysis {
                        files: s.files.clone(),
                        bpm: s.bpm,
                    })
                })
        };
        entry.analysis = Some(files);
    }
}

fn from_reference(root: &Arc<Dir>, track: &Path, primary: &Path) -> Option<RekordboxAnalysis> {
    if !primary.starts_with(TREE) || kind(primary) != Some(AnalysisKind::Dat) {
        return None;
    }
    let mut analysis = RekordboxAnalysis {
        files: Default::default(),
        bpm: None,
    };
    for (kind, path) in [
        (AnalysisKind::Dat, primary.to_owned()),
        (AnalysisKind::Ext, primary.with_extension("EXT")),
        (AnalysisKind::TwoEx, primary.with_extension("2EX")),
    ] {
        let source = TrackSource::scoped(root.clone(), path);
        if let Some((name, bpm)) = inspect(&source)
            && name == track
        {
            analysis.files[kind as usize] = Some(source);
            if kind == AnalysisKind::Dat {
                analysis.bpm = bpm;
            }
        }
    }
    analysis
        .files
        .iter()
        .any(Option::is_some)
        .then_some(analysis)
}
