use super::*;

impl Panel {
    /// The mixer compares all four channels in the space freed below a drag.
    pub(super) fn draw_lower_meters(&self, c: &mut impl Canvas, live: Option<[f32; 4]>) {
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
            if let Some(peaks) = live {
                c.rect(
                    meter.x,
                    meter.y,
                    meter.width * meter_value(peaks[track]),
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

    pub(super) fn draw_mixer_meter(&self, c: &mut impl Canvas, track: usize, peak: Option<f32>) {
        let strip = layout::MixerStrip::new(self.layout.mixer(track));
        let meter = strip.meter;
        if peak.is_none() && strip.meter_labels {
            let y = meter.y + meter.height + 1.;
            c.text(meter.x, y, 9., "-48", MUTED);
            c.centered_text(meter.x + meter.width * 0.5, y, 9., "-24", MUTED);
            c.text(meter.x + meter.width - 18., y, 9., "0 dB", MUTED);
        }
        channel_meter(c, meter, peak, FACES[track].accent);
    }
}
