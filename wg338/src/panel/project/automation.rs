//! Version two appends performance events addressed by musical track.
use super::{Reader, Writer, invalid};
use std::io;
use wavegraph::{BAR_TICKS, BarLaunch, BassMotion, BassPoint, TakeEvents};
use wavegraph_303::Parameter;
use wavegraph_sequencer::song::MAX_BARS;

pub(in crate::panel) fn write(w: &mut Writer, song: &TakeEvents, nodes: [u8; 4]) -> io::Result<()> {
    let track = |node| {
        nodes
            .iter()
            .position(|&n| n == node)
            .map(|i| i as u8)
            .ok_or_else(invalid)
    };
    w.word(u16::try_from(song.launches.len()).map_err(|_| invalid())?);
    for e in &song.launches {
        w.0.extend([e.bar, track(e.node)?, e.slot]);
    }
    w.byte(u8::try_from(song.motion.len()).map_err(|_| invalid())?);
    for lane in &song.motion {
        w.byte(track(lane.node)?);
        w.bass(lane.initial.ok_or_else(invalid)?)?;
        w.word(u16::try_from(lane.points.len()).map_err(|_| invalid())?);
        for p in &lane.points {
            w.word(p.tick);
            w.bass(p.setting)?;
        }
    }
    Ok(())
}

pub(super) fn read(r: &mut Reader<'_>, nodes: [u8; 4]) -> io::Result<TakeEvents> {
    let mut song = TakeEvents::default();
    let count = r.word()?;
    if count > u16::from(MAX_BARS) * 4 {
        return Err(invalid());
    }
    for _ in 0..count {
        let [bar, track, slot] = r.array()?;
        let node = *nodes.get(usize::from(track)).ok_or_else(invalid)?;
        song.launches.push(BarLaunch { bar, node, slot });
    }
    let lanes = r.byte()?;
    if usize::from(lanes) > 2 * Parameter::ALL.len() {
        return Err(invalid());
    }
    for _ in 0..lanes {
        let node = *nodes[..2].get(usize::from(r.byte()?)).ok_or_else(invalid)?;
        let initial = r.bass()?;
        let parameter = Parameter::from_message(initial).ok_or_else(invalid)?;
        let count = r.word()?;
        if count > u16::from(MAX_BARS) * BAR_TICKS {
            return Err(invalid());
        }
        let mut points = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            points.push(BassPoint {
                tick: r.word()?,
                setting: r.bass()?,
            });
        }
        song.motion.push(BassMotion {
            node,
            parameter,
            initial: Some(initial),
            points,
        });
    }
    Ok(song)
}
