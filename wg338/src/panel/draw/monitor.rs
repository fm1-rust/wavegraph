use super::*;

impl Panel {
    /// The mixer compares all four channels in the space freed below a drag.
    pub(super) fn draw_lower_meters(
        &self,
        c: &mut impl Canvas,
        live: Option<&wavegraph::Playback>,
    ) {
        for (track, face) in FACES.iter().enumerate() {
            let Some(area) = self.layout.lower_channel(track) else {
                return;
            };
            let label = area.height >= 22.;
            let top = if label { 16. } else { 0. };
            let pad = ((area.height - top) * 0.1).min(4.);
            let meter = Bounds::new(
                area.x + 4.,
                area.y + top + pad,
                area.width - 8.,
                area.height - top - 2. * pad,
            );
            if let Some(playback) = live {
                c.rect(
                    meter.x,
                    meter.y,
                    meter.width * meter_value(playback.mixer_peaks[track]),
                    meter.height,
                    face.accent,
                );
            } else {
                fill(c, area, ROW);
                if label {
                    c.text(meter.x, area.y + 2., 10., TITLES[track], MUTED);
                }
                fill(c, meter, GRID);
                for division in 1..=4 {
                    c.rect(
                        meter.x + meter.width * (division as f32 * 0.25) - 1.,
                        meter.y,
                        1.,
                        meter.height,
                        RULE,
                    );
                }
            }
        }
    }

    /// The channel level uses any width released by shrinking its faceplate.
    pub(super) fn draw_channel_monitors(
        &self,
        c: &mut impl Canvas,
        live: Option<&wavegraph::Playback>,
    ) {
        for (track, face) in FACES.iter().enumerate() {
            let area = self.layout.channel_monitor(track);
            if area.width <= 0. {
                continue;
            }
            let labeled = area.width >= 70.;
            let pad = (area.width / 8.).min(6.);
            let top = if labeled { 24. } else { 3. };
            let scale_width = if labeled { 30. } else { 0. };
            let meter = Bounds::new(
                area.x + pad,
                area.y + top,
                area.width - 2. * pad - scale_width,
                area.height - top - 3.,
            );
            if live.is_none() {
                fill(c, area, ROW);
                if labeled {
                    c.text(meter.x, area.y + 6., 10., "LEVEL dB", MUTED);
                    meter_scale(c, meter, meter.x + meter.width + 4.);
                }
            }
            vertical_meter(c, meter, live.map(|p| p.mixer_peaks[track]), face.accent);
        }
    }
}
