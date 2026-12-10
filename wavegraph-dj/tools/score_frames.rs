//! Score displayed-frame hold times for the benchmark in ../PERFORMANCE.md.

#![forbid(unsafe_code)]

use std::{env, error::Error, io, process::ExitCode};

const SAMPLE: u16 = 1_800;
const WINDOW: usize = 60;
const MIN_FRAMES: usize = 1_782;
const MIN_PER_WINDOW: u16 = 57;
const MAX_HOLD: u16 = 2;

#[derive(Debug)]
struct Score {
    frames: usize,
    worst_window: u16,
    p95: u16,
    p99: u16,
    longest: u16,
}

impl Score {
    fn passes(&self) -> bool {
        self.frames >= MIN_FRAMES && self.worst_window >= MIN_PER_WINDOW && self.longest <= MAX_HOLD
    }
}

fn score(input: &str) -> Result<Score, &'static str> {
    let mut fresh = [0u16; SAMPLE as usize];
    let mut holds = Vec::new();
    let mut elapsed = 0;
    for word in input.split_whitespace() {
        let hold: u16 = word.parse().map_err(|_| "expected whole refresh counts")?;
        if hold == 0 || hold > SAMPLE - elapsed {
            return Err("holds must be positive and fit in 1,800 refreshes");
        }
        fresh[usize::from(elapsed)] = 1;
        elapsed += hold;
        holds.push(hold);
    }
    if elapsed != SAMPLE {
        return Err("expected a complete 1,800-refresh sample");
    }

    let worst_window = fresh
        .windows(WINDOW)
        .map(|window| window.iter().sum())
        .min()
        .expect("sample contains a full window");
    holds.sort_unstable();
    let frames = holds.len();
    let percentile = |p: usize| holds[(frames * p).div_ceil(100) - 1];
    Ok(Score {
        frames,
        worst_window,
        p95: percentile(95),
        p99: percentile(99),
        longest: holds[frames - 1],
    })
}

fn run() -> Result<bool, Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let hz: f64 = args
        .next()
        .ok_or("usage: score-frames HZ < run.holds")?
        .parse()?;
    if args.next().is_some() || !(59.9..=60.1).contains(&hz) {
        return Err("supply the measured refresh rate of a fixed nominal 60 Hz display".into());
    }
    let result = score(&io::read_to_string(io::stdin())?)?;
    let passed = result.passes();
    let ms = |hold| 1_000.0 * f64::from(hold) / hz;
    println!(
        "{} | {}/{} fresh ({:.2} FPS) | worst rolling 60: {} | missed: {} | p95/p99/max: {:.2}/{:.2}/{:.2} ms",
        if passed { "PASS" } else { "FAIL" },
        result.frames,
        SAMPLE,
        result.frames as f64 * hz / f64::from(SAMPLE),
        result.worst_window,
        usize::from(SAMPLE) - result.frames,
        ms(result.p95),
        ms(result.p99),
        ms(result.longest),
    );
    Ok(passed)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Slot zero starts a newly displayed frame. Each missed slot extends its predecessor.
    fn sample(missed: &[usize]) -> Score {
        let mut holds = Vec::<u16>::new();
        for slot in 0..usize::from(SAMPLE) {
            if missed.contains(&slot) {
                *holds.last_mut().unwrap() += 1;
            } else {
                holds.push(1);
            }
        }
        let input = holds
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        score(&input).unwrap()
    }

    #[test]
    fn one_new_frame_per_refresh() {
        let result = sample(&[]);
        assert!(result.passes());
        assert_eq!((result.frames, result.worst_window), (1_800, 60));
        assert_eq!((result.p95, result.p99, result.longest), (1, 1, 1));
    }

    #[test]
    fn sustained_floor_counts_scattered_misses() {
        let misses: Vec<_> = (0..19).map(|i| 45 + i * 90).collect();
        assert!(sample(&misses[..18]).passes());
        let result = sample(&misses);
        assert_eq!(
            (result.frames, result.worst_window, result.longest),
            (1_781, 59, 2)
        );
        assert!(!result.passes());
    }

    #[test]
    fn rolling_window_catches_a_burst_across_a_second_boundary() {
        assert!(sample(&[56, 58, 60]).passes());
        let result = sample(&[56, 58, 60, 62]);
        assert_eq!(
            (result.frames, result.worst_window, result.longest),
            (1_796, 56, 2)
        );
        assert!(!result.passes());
    }

    #[test]
    fn a_single_freeze_fails_even_at_the_end() {
        let result = sample(&[1_798, 1_799]);
        assert_eq!((result.frames, result.worst_window), (1_798, 58));
        assert_eq!((result.p95, result.p99, result.longest), (1, 1, 3));
        assert!(!result.passes());
    }

    #[test]
    fn percentiles_count_displayed_frames() {
        let misses: Vec<_> = (1..usize::from(SAMPLE)).step_by(50).collect();
        let result = sample(&misses);
        assert_eq!((result.p95, result.p99, result.longest), (1, 2, 2));
        assert!(!score("1800").unwrap().passes());
    }

    #[test]
    fn rejects_invalid_or_incomplete_traces() {
        for trace in ["", "0 1800", "-1", "1.5", "1799", "1801", "1800 1"] {
            assert!(score(trace).is_err(), "{trace:?}");
        }
    }
}
