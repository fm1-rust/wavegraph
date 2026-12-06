//! Optional CPU-side instrument timings, sampled once per submitted window frame.

use core::time::Duration;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Timings {
    input_start: Option<Instant>,
    input_to_submit: Vec<Duration>,
    cpu: Vec<Duration>,
    acquire: Vec<Duration>,
}

impl Timings {
    pub(super) fn input(&mut self) {
        self.input_start.get_or_insert_with(Instant::now);
    }

    pub(super) fn frame(&mut self, start: Instant, submitted: Instant, acquire: Duration) {
        self.cpu.push(submitted.duration_since(start));
        self.acquire.push(acquire);
        if let Some(input) = self.input_start.take() {
            self.input_to_submit.push(submitted.duration_since(input));
        }
        if self.cpu.len() == 240 {
            self.report();
        }
    }

    fn report(&mut self) {
        if self.cpu.is_empty() {
            return;
        }
        eprintln!(
            "wg338 p99 over {} frames ({} with input): acquire {} ms, CPU draw/submit {} ms, first pending input/submit {} ms",
            self.cpu.len(),
            self.input_to_submit.len(),
            p99(&mut self.acquire),
            p99(&mut self.cpu),
            p99(&mut self.input_to_submit)
        );
    }
}

impl Drop for Timings {
    fn drop(&mut self) {
        self.report();
    }
}

fn p99(values: &mut Vec<Duration>) -> String {
    values.sort_unstable();
    // Nearest rank, with at most 240 samples in one reporting interval.
    let index = values
        .len()
        .saturating_sub(values.len() / 100)
        .saturating_sub(1);
    let result = values.get(index).map_or_else(
        || String::from("n/a"),
        |v| format!("{:.2}", v.as_secs_f64() * 1000.),
    );
    values.clear();
    result
}
