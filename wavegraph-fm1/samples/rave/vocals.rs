//! Prepare the CC0 vocal phrase and loop. Run with source and output directories.
//! Requires FFmpeg and sha256sum; this is an offline asset tool, not a build script.

use std::{
    env,
    error::Error,
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const RATE: u32 = 22_050;
const PEAK: f64 = 16_000.0;
const PITCH_WINDOW: usize = 1024;

#[derive(Clone, Copy)]
enum Cut {
    Phrase {
        end: f64,
        fade_in: f64,
        fade_out: f64,
        // Source times at the centers of the first settled vowel's pitch windows.
        body: [f64; 2],
    },
    Loop {
        span: f64,
        fade: f64,
    },
}

struct Take {
    file: &'static str,
    sha256: &'static str,
    name: &'static str,
    start: f64,
    cut: Cut,
    root: u8,
}

const TAKES: [Take; 2] = [
    Take {
        file: "SHV - E minor - 125 BPM - Ohh.wav",
        sha256: "2072851992a61c61dcfe37d4ac8a18b66124fed7129a7d50c621aa7f702add7e",
        name: "oh-ho",
        start: 0.20,
        cut: Cut::Phrase {
            end: 1.425,
            fade_in: 0.002,
            fade_out: 0.025,
            body: [0.390, 0.550],
        },
        root: 70,
    },
    Take {
        file: "SHV - Ab minor - 124 BPM - Ooh 1.wav",
        sha256: "9d10dad0c7d01040db54890a3e1b5eae42da01bffd610625612f7d9607a09a02",
        name: "diva-ooh",
        start: 1.45,
        cut: Cut::Loop {
            span: 0.50,
            fade: 0.04,
        },
        root: 73,
    },
];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        return Err("usage: vocals SOURCE_DIRECTORY OUTPUT_DIRECTORY".into());
    }
    let sources = Path::new(&args[1]);
    let output = Path::new(&args[2]);
    fs::create_dir_all(output)?;
    for take in &TAKES {
        prepare(take, sources, output)?;
    }
    Ok(())
}

fn prepare(take: &Take, sources: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let source = sources.join(take.file);
    let hash = Command::new("sha256sum").arg(&source).output()?;
    if !hash.status.success() || !String::from_utf8_lossy(&hash.stdout).starts_with(take.sha256) {
        return Err(format!("unexpected source checksum: {}", source.display()).into());
    }
    // Explicit stereo averaging avoids the default correlated downmix's +3 dB.
    let decoded = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(&source)
        .args([
            "-af",
            "pan=mono|c0=0.5*c0+0.5*c1,highpass=f=60,lowpass=f=9500",
            "-ar",
            "22050",
            "-f",
            "f32le",
            "-",
        ])
        .output()?;
    if !decoded.status.success() {
        return Err(String::from_utf8_lossy(&decoded.stderr).into_owned().into());
    }
    let input: Vec<f64> = decoded
        .stdout
        .chunks_exact(4)
        .map(|s| f64::from(f32::from_le_bytes(s.try_into().expect("float"))))
        .collect();
    let start = (take.start * f64::from(RATE)).round() as usize;
    let (pcm, end) = match take.cut {
        Cut::Phrase {
            end,
            fade_in,
            fade_out,
            ..
        } => {
            let end = (end * f64::from(RATE)).round() as usize;
            let fade_in = (fade_in * f64::from(RATE)).round() as usize;
            let fade_out = (fade_out * f64::from(RATE)).round() as usize;
            if start >= end || end > input.len() {
                return Err("invalid source phrase region".into());
            }
            let frames = end - start;
            // Normalize against the complete source, preserving the relative
            // level of the attack, first vowel, second gesture and natural tail.
            let dc = input.iter().sum::<f64>() / input.len() as f64;
            let input: Vec<f64> = input.iter().map(|&s| s - dc).collect();
            let peak = input.iter().copied().map(f64::abs).fold(0.0, f64::max);
            let gain = PEAK / peak;
            let pcm = input[start..end]
                .iter()
                .enumerate()
                .map(|(i, &s)| {
                    let attack = if i < fade_in {
                        0.5 - 0.5 * (std::f64::consts::PI * i as f64 / (fade_in - 1) as f64).cos()
                    } else {
                        1.0
                    };
                    let release = if i >= frames - fade_out {
                        0.5 - 0.5
                            * (std::f64::consts::PI * (frames - 1 - i) as f64
                                / (fade_out - 1) as f64)
                                .cos()
                    } else {
                        1.0
                    };
                    (s * gain * attack * release).round() as i16
                })
                .collect();
            (pcm, end)
        }
        Cut::Loop { span, fade } => {
            let requested = (span * f64::from(RATE)).round() as usize;
            let fade = (fade * f64::from(RATE)).round() as usize;
            // Match the complete overlap within about one vocal period of the
            // requested length, avoiding phase cancellation at the join.
            let radius = (RATE / 300) as usize;
            let frames = (requested - radius..=requested + radius)
                .min_by(|&a, &b| {
                    overlap_error(&input, start, a, fade)
                        .total_cmp(&overlap_error(&input, start, b, fade))
                })
                .expect("nonempty search");
            if start + frames + fade > input.len() {
                return Err("source is shorter than its loop region".into());
            }
            let mut samples = input[start + fade..start + frames].to_vec();
            for i in 0..fade {
                let weight =
                    0.5 - 0.5 * (std::f64::consts::PI * i as f64 / (fade - 1) as f64).cos();
                samples
                    .push(input[start + frames + i] * (1.0 - weight) + input[start + i] * weight);
            }
            // Rotate only the loop: its wrap becomes an untouched pair of
            // adjacent source samples, with the overlap inside the recording.
            let dc = samples.iter().sum::<f64>() / frames as f64;
            samples.iter_mut().for_each(|s| *s -= dc);
            let peak = samples.iter().copied().map(f64::abs).fold(0.0, f64::max);
            let pcm: Vec<i16> = samples
                .iter()
                .map(|&s| (s * PEAK / peak).round() as i16)
                .collect();
            (pcm, start + frames + fade)
        }
    };
    let frames = pcm.len();
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let wav = ffmpeg_pipe(
        &bytes,
        &[
            "-f",
            "s16le",
            "-ar",
            "22050",
            "-ac",
            "1",
            "-i",
            "pipe:0",
            "-c:a",
            "adpcm_ima_wav",
            "-block_size",
            "64",
            "-bitexact",
            "-f",
            "wav",
            "pipe:1",
        ],
    )?;
    let data = wave_data(&wav)?;
    if data.len() != frames.div_ceil(121) * 64 {
        return Err("unexpected IMA block count".into());
    }
    fs::write(output.join(format!("{}.ima", take.name)), data)?;
    let decoded = ffmpeg_pipe(&wav, &["-i", "pipe:0", "-f", "s16le", "pipe:1"])?;
    let pcm: Vec<i16> = decoded
        .chunks_exact(2)
        .take(frames)
        .map(|b| i16::from_le_bytes(b.try_into().expect("PCM16")))
        .collect();
    if pcm.len() != frames {
        return Err("truncated IMA decode".into());
    }
    // Calibrate after lossy encoding. The stored rate corrects the source's
    // small tuning offset; MIDI keys then follow actual pitch, not the pack key.
    let measured = match take.cut {
        Cut::Phrase { body, .. } => {
            // Tune to the first settled vowel rather than averaging the phrase's
            // melodic run. Playback retains every bend and vowel transition.
            let first = (body[0] * f64::from(RATE)) as usize - start - PITCH_WINDOW / 2;
            let last = (body[1] * f64::from(RATE)) as usize - start - PITCH_WINDOW / 2;
            fundamental(&pcm, (first..=last).step_by(128))?
        }
        Cut::Loop { .. } => {
            // Include windows across the circular loop's join in calibration.
            let mut periodic = pcm.clone();
            periodic.extend(
                pcm.iter()
                    .copied()
                    .cycle()
                    .take(PITCH_WINDOW + (RATE / 100) as usize),
            );
            fundamental(&periodic, (0..frames).step_by(128))?
        }
    };
    let target = 440.0 * 2.0_f64.powf((f64::from(take.root) - 69.0) / 12.0);
    let hz = (f64::from(RATE) * target / measured).round() as u32;
    let tuning = 1200.0 * (measured * f64::from(hz) / f64::from(RATE) / target).log2();
    write_wave(&output.join(format!("{}.wav", take.name)), &pcm, hz)?;
    let rms = (pcm.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / frames as f64).sqrt();
    let jump = (i32::from(pcm[0]) - i32::from(pcm[frames - 1])).unsigned_abs();
    println!(
        "{}: {frames} frames, {} bytes, rate {hz}, root {}, {:.3} s; \
        measured {measured:.3} Hz, tuning {tuning:.2} cents, RMS {rms:.1}, wrap delta {jump}",
        take.name,
        data.len(),
        take.root,
        frames as f64 / f64::from(hz)
    );
    println!(
        "  crop {:.9}..{:.9} s",
        start as f64 / f64::from(RATE),
        end as f64 / f64::from(RATE)
    );
    match take.cut {
        Cut::Phrase {
            fade_in, fade_out, ..
        } => println!(
            "  whole phrase; start/end fades {:.3}/{:.3} ms; no rotation or circular overlap",
            1000.0 * (fade_in * f64::from(RATE)).round() / f64::from(RATE),
            1000.0 * (fade_out * f64::from(RATE)).round() / f64::from(RATE)
        ),
        Cut::Loop { fade, .. } => println!(
            "  circular crossfade {:.3} ms",
            1000.0 * (fade * f64::from(RATE)).round() / f64::from(RATE)
        ),
    }
    Ok(())
}

fn overlap_error(input: &[f64], start: usize, frames: usize, fade: usize) -> f64 {
    let mut difference = 0.0;
    let mut energy = 0.0;
    for i in 0..fade {
        let a = input[start + i];
        let b = input[start + frames + i];
        difference += (a - b).powi(2);
        energy += a * a + b * b;
    }
    difference / energy.max(1e-15)
}

fn ffmpeg_pipe(input: &[u8], args: &[&str]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("no FFmpeg stdin")?
        .write_all(input)?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(output.stdout)
}

fn wave_data(wav: &[u8]) -> Result<&[u8], Box<dyn Error>> {
    if wav.get(..4) != Some(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        return Err("FFmpeg did not return RIFF/WAVE".into());
    }
    let mut at = 12;
    while at + 8 <= wav.len() {
        let len = u32::from_le_bytes(wav[at + 4..at + 8].try_into()?) as usize;
        if &wav[at..at + 4] == b"data" {
            return Ok(&wav[at + 8..(at + 8 + len).min(wav.len())]);
        }
        at += 8 + len + (len & 1);
    }
    Err("missing WAVE data".into())
}

fn fundamental(
    samples: &[i16],
    offsets: impl Iterator<Item = usize>,
) -> Result<f64, Box<dyn Error>> {
    // YIN cumulative mean-normalized difference; interpolate the first reliable
    // minimum so bright overtones are not mistaken for the fundamental.
    let window = PITCH_WINDOW;
    // Both independently measured source fundamentals are below 600 Hz. Keep
    // the strong second harmonic of the first take outside the search range.
    let min_lag = (RATE / 700) as usize;
    let max_lag = (RATE / 100) as usize;
    let mut pitches = Vec::new();
    for offset in offsets {
        let mut difference = vec![0.0; max_lag + 1];
        let mut sum = 0.0;
        for lag in 1..=max_lag {
            let d = (0..window)
                .map(|i| {
                    (f64::from(samples[offset + i]) - f64::from(samples[offset + i + lag])).powi(2)
                })
                .sum::<f64>();
            sum += d;
            difference[lag] = d * lag as f64 / sum.max(1e-15);
        }
        let Some(mut lag) = (min_lag..max_lag).find(|&l| difference[l] < 0.15) else {
            continue;
        };
        while lag + 1 < max_lag && difference[lag + 1] < difference[lag] {
            lag += 1;
        }
        let [left, center, right] = [difference[lag - 1], difference[lag], difference[lag + 1]];
        let shift = (left - right) / (2.0 * (left - 2.0 * center + right));
        pitches.push(f64::from(RATE) / (lag as f64 + shift));
    }
    pitches.sort_by(f64::total_cmp);
    pitches
        .get(pitches.len() / 2)
        .copied()
        .ok_or_else(|| "no stable sung pitch".into())
}

fn write_wave(path: &Path, samples: &[i16], rate: u32) -> Result<(), Box<dyn Error>> {
    let len = u32::try_from(samples.len() * 2)?;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((len + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(len.to_le_bytes());
    wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    fs::write(path, wav)?;
    Ok(())
}
