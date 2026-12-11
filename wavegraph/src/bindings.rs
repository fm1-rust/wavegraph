//! Resolve a rack's musical assignments before binding its DSP nodes.

use crate::{InstrumentId, TrackId};
use alloc::{format, vec::Vec};
use std::io;
use wavegraph_compiler::Node;

/// A musical track's current rack assignment, resolved for one compiled graph.
/// Persist the track and instrument IDs. Look up the node indices again when
/// binding a new graph.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrackBinding {
    /// Project-local identity of the musical track.
    pub id: TrackId,
    /// Project-local instrument instance, independent of the voice's WGL alias.
    pub instrument: InstrumentId<&'static str>,
    /// DSP node that receives the track's instrument events.
    pub voice: u8,
    /// Strip that receives the track's insert automation.
    pub strip: u8,
    /// Mixer containing this track's fader and sends.
    pub mixer: u8,
    /// Zero-based input on the mixer.
    pub input: u8,
}

const KEYS: [&str; 4] = ["track", "instance", "strip", "mix"];

fn binding(
    catalog: crate::InstrumentCatalog,
    nodes: &[Node],
    voice: usize,
) -> Result<TrackBinding, String> {
    let node = &nodes[voice];
    let option = |name: &str| {
        node.options
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, text)| text.as_str())
            .ok_or_else(|| format!("missing '{name}' in track binding"))
    };
    let endpoint = |alias: &str, kinds: &[&str]| {
        nodes
            .iter()
            .position(|n| n.alias == alias && kinds.contains(&n.kind.as_str()))
            .and_then(|i| u8::try_from(i).ok())
            .ok_or_else(|| {
                format!(
                    "invalid track endpoint '{alias}' (expected {})",
                    kinds.join(" or ")
                )
            })
    };
    let track = option("track")?;
    let id = track
        .parse::<u32>()
        .ok()
        .and_then(TrackId::new)
        .ok_or_else(|| format!("invalid track number '{track}'"))?;
    let text = option("instance")?;
    let instance = InstrumentId::parse(text)
        .filter(|id| id.kind == node.kind)
        .ok_or_else(|| format!("expected a '{}' instance ID, found '{text}'", node.kind))?;
    let kind = catalog
        .find(instance.kind)
        .map(|d| d.kind)
        .ok_or_else(|| format!("unsupported track instrument '{}'", instance.kind))?;
    let mix = option("mix")?;
    let (mixer, port) = mix
        .split_once('.')
        .ok_or_else(|| format!("expected mixer.input, found '{mix}'"))?;
    let input = crate::effects::MIXER_INPUTS
        .iter()
        .position(|&p| p == port)
        .and_then(|i| u8::try_from(i).ok())
        .ok_or_else(|| format!("invalid mixer input '{mix}'"))?;
    Ok(TrackBinding {
        id,
        instrument: InstrumentId::new(kind, instance.number()).expect("parsed nonzero instance"),
        voice: u8::try_from(voice).map_err(|e| e.to_string())?,
        strip: endpoint(option("strip")?, &["strip", "strip4"])?,
        mixer: endpoint(mixer, &["mixer4"])?,
        input,
    })
}

/// Consume host options so that each native processor sees only its own options.
pub(crate) fn resolve(
    catalog: crate::InstrumentCatalog,
    nodes: &mut [Node],
) -> io::Result<Vec<TrackBinding>> {
    let mut tracks = Vec::<TrackBinding>::new();
    for voice in 0..nodes.len() {
        let node = &nodes[voice];
        if !node.options.iter().any(|(k, _)| KEYS.contains(&k.as_str())) {
            continue;
        }
        let invalid = |reason: &str| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("line {} ({}): {reason}", node.line, node.alias),
            )
        };
        let track = binding(catalog, nodes, voice).map_err(|e| invalid(&e))?;
        for existing in &tracks {
            if existing.id == track.id {
                return Err(invalid("duplicate musical track number"));
            }
            if existing.instrument == track.instrument {
                return Err(invalid("duplicate instrument instance ID"));
            }
            if existing.strip == track.strip
                || (existing.mixer, existing.input) == (track.mixer, track.input)
            {
                return Err(invalid("two tracks claim the same strip or mixer input"));
            }
        }
        tracks.push(track);
        nodes[voice]
            .options
            .retain(|(key, _)| !KEYS.contains(&key.as_str()));
    }
    tracks.sort_unstable_by_key(|track| track.id);
    Ok(tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_or_conflicting_track_assignments_fail_at_bind_time() {
        for (from, to) in [
            ("track=2", "track=1"),
            ("instance=tb303_2", "instance=tb303_1"),
            ("instance=tb303_2", "instance=tr808_2"),
            ("strip=strip2", "strip=strip1"),
            ("mix=mixer.b", "mix=mixer.a"),
            ("mix=mixer.b", "mix=strip2.a"),
            ("mix=mixer.b", "mix=mixer.e"),
            ("strip=strip2", ""),
        ] {
            let mut patch =
                crate::compile(&crate::RACK_3389.replace(from, to)).expect("valid signal graph");
            assert!(
                resolve(crate::BUILTINS, &mut patch.nodes).is_err(),
                "accepted {to}"
            );
        }
    }
}
