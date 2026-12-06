//! Bake the splash at build time. Opening the window needs no asset I/O or font rendering.
use ab_glyph::{Font, FontRef, ScaleFont, point};
use core::f32::consts::TAU;
use std::{fs, path::Path};

const WIDTH: usize = 560;
const HEIGHT: usize = 260;
const WORDMARK: &[u8] = include_bytes!("../../wavegraph-fm1/assets/wordmark.2bpp");
type Rgb = [u8; 3];
const PANEL: Rgb = [28, 30, 32];

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "Pixel positions are bounded by the fixed 560 × 260 artwork."
)]
pub(super) fn write(out: &Path) {
    let mut pixels = vec![PANEL; WIDTH * HEIGHT];
    let mut last_y = 67;
    for x in 0..WIDTH {
        let t = x as f32 / WIDTH as f32;
        // The FM-1 boot scope's phase-modulated trace and second harmonic.
        let phase = TAU * (1.8 * t + 0.14 * (TAU * 3.0 * t).sin());
        let y = (67.0 - 32.0 * phase.sin() - 8.0 * (2.0 * phase).sin()).round() as usize;
        for row in 0..136 {
            pixels[row * WIDTH + x] = if (last_y.min(y)..=last_y.max(y)).contains(&row) {
                [27, 124, 67]
            } else if x % 28 == 0 || row % 28 == 0 {
                [28, 49, 40]
            } else {
                [17, 30, 24]
            };
        }
        last_y = y;
    }

    let green = [[0, 69, 33], [0, 142, 58], [49, 255, 123]];
    for (i, &byte) in WORDMARK.iter().enumerate() {
        for sub in 0..4 {
            let ink = (byte >> (6 - 2 * sub)) & 3;
            if ink != 0 {
                let x = 24 + (i * 4 + sub) % 208;
                let y = 26 + (i * 4 + sub) / 208;
                pixels[y * WIDTH + x] = green[usize::from(ink - 1)];
            }
        }
    }

    let face = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).expect("bundled font");
    let mut label = |text: &str, x: f32, baseline: f32, size: f32, ink: Rgb| {
        let font = face.as_scaled(size);
        let mut pos = point(x, baseline);
        for c in text.chars() {
            let mut glyph = font.scaled_glyph(c);
            glyph.position = pos;
            pos.x += font.h_advance(glyph.id);
            if let Some(shape) = face.outline_glyph(glyph) {
                let bounds = shape.px_bounds();
                shape.draw(|dx, dy, a| {
                    let x = bounds.min.x as usize + dx as usize;
                    let y = bounds.min.y as usize + dy as usize;
                    if x < WIDTH && y < HEIGHT {
                        let pixel = &mut pixels[y * WIDTH + x];
                        *pixel = core::array::from_fn(|i| {
                            (f32::from(pixel[i]) * (1.0 - a) + f32::from(ink[i]) * a) as u8
                        });
                    }
                });
            }
        }
    };
    label("WG-338", 23., 202., 62., [255, 109, 185]);
    label(
        concat!("Version ", env!("CARGO_PKG_VERSION")),
        26.,
        235.,
        19.,
        [198, 202, 201],
    );
    label("Loading rack…", 423., 235., 19., [198, 202, 201]);
    // The flat colors form long runs. Store dimensions, then (length, RGB)
    // so the first paint only has to fill spans of native screen pixels.
    let mut packed = Vec::new();
    for dimension in [WIDTH, HEIGHT] {
        packed.extend_from_slice(
            &u16::try_from(dimension)
                .expect("splash dimension")
                .to_le_bytes(),
        );
    }
    for run in pixels.chunk_by(|a, b| a == b) {
        for chunk in run.chunks(usize::from(u16::MAX)) {
            packed.extend_from_slice(
                &u16::try_from(chunk.len())
                    .expect("bounded run")
                    .to_le_bytes(),
            );
            packed.extend_from_slice(&chunk[0]);
        }
    }
    fs::write(out.join("splash.rle"), packed).expect("write splash artwork");
}
