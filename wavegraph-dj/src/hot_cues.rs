//! A live bank is shared by both decks. The audio worker handles pad gestures
//! in transport order. One file worker serializes opens and edits across loads.
use alloc::sync::{Arc, Weak};
use core::sync::atomic::{AtomicU64, Ordering};
use std::{
    io,
    sync::{Mutex, OnceLock, mpsc},
    thread,
};
use wavegraph_media::{
    SAMPLE_RATE,
    analysis_files::{AnalysisFiles, HotCueFile, HotCues},
};

pub(crate) type CueLoad = Arc<OnceLock<Result<Arc<Bank>, String>>>;
type Wake = async_channel::Sender<()>;
const OCCUPIED: u64 = 1 << 32;
const REVISION: u64 = OCCUPIED << 1;

fn encode(ms: Option<u32>) -> u64 {
    ms.map_or(0, |ms| OCCUPIED | u64::from(ms))
}
fn decode(value: u64) -> Option<u32> {
    (value & OCCUPIED != 0)
        .then(|| u32::try_from(value & u64::from(u32::MAX)).expect("masked milliseconds"))
}
fn to_ms(frame: usize) -> Option<u32> {
    let rate = u64::from(SAMPLE_RATE);
    let ms = (frame as u64)
        .checked_mul(1000)?
        .checked_add(rate / 2)?
        .checked_div(rate)?;
    u32::try_from(ms).ok()
}
fn to_frame(ms: u32) -> Option<usize> {
    let samples = u64::from(ms).checked_mul(u64::from(SAMPLE_RATE))?;
    usize::try_from(samples.checked_add(500)? / 1000).ok()
}

pub(crate) struct Bank {
    file: HotCueFile,
    slots: [AtomicU64; 8],
    saved: Mutex<Saved>,
    jobs: mpsc::Sender<Job>,
    wake: Wake,
}

struct Saved {
    points: HotCues,
    error: Option<(u8, String)>,
}

impl Bank {
    pub(crate) fn frames(&self) -> [Option<usize>; 8] {
        self.slots
            .each_ref()
            .map(|s| decode(s.load(Ordering::Acquire)).and_then(to_frame))
    }
    pub(crate) fn error(&self) -> Option<String> {
        self.saved
            .lock()
            .expect("cue status")
            .error
            .as_ref()
            .map(|(_, text)| text.clone())
    }

    /// Called by the audio worker at the next command boundary. Only recalling
    /// an occupied slot moves the transport. Frame zero is a valid cue.
    pub(crate) fn press(
        self: &Arc<Self>,
        slot: u8,
        clear: bool,
        frame: Option<usize>,
    ) -> Option<usize> {
        let cell = self.slots.get(usize::from(slot))?;
        let old = cell.load(Ordering::Acquire);
        let previous = decode(old);
        let point = match (clear, previous) {
            (false, Some(ms)) => return to_frame(ms),
            (true, None) => return None,
            (true, Some(_)) => None,
            (false, None) => Some(to_ms(frame?)?),
        };
        // A failed older save can only revert its own revision, even after set/clear/set.
        let value = (old & !(REVISION - 1)).wrapping_add(REVISION) | encode(point);
        cell.store(value, Ordering::Release);
        if let Err(error) = self.jobs.send(Job::Save {
            bank: self.clone(),
            slot,
            value,
        }) {
            tracing::error!(slot, %error, "could not queue hot cue save");
            // A newer edit may already own the slot.
            let _ = cell.compare_exchange(value, old, Ordering::AcqRel, Ordering::Acquire);
        }
        let _ = self.wake.try_send(());
        None
    }
}

enum Job {
    Open(AnalysisFiles, CueLoad),
    Save {
        bank: Arc<Bank>,
        slot: u8,
        value: u64,
    },
    Flush(mpsc::Sender<()>),
    Stop,
}

pub(crate) struct CueStore {
    jobs: mpsc::Sender<Job>,
    worker: Option<thread::JoinHandle<()>>,
}

impl CueStore {
    pub(crate) fn new() -> io::Result<(Self, async_channel::Receiver<()>)> {
        let (jobs, receive) = mpsc::channel();
        let send = jobs.clone();
        let (wake, changes) = async_channel::bounded(1);
        let worker = thread::Builder::new()
            .name("wavegraph-dj hot cues".into())
            .spawn(move || {
                let mut banks: Vec<Weak<Bank>> = Vec::new();
                while let Ok(job) = receive.recv() {
                    match job {
                        Job::Open(files, result) => {
                            banks.retain(|b| b.strong_count() != 0);
                            let bank = files
                                .open_hot_cues()
                                .map(|(file, points)| {
                                    if let Some(active) = banks
                                        .iter()
                                        .filter_map(Weak::upgrade)
                                        .find(|b| b.file.shares_cues_with(&file))
                                    {
                                        return active;
                                    }
                                    let bank = Arc::new(Bank {
                                        file,
                                        slots: points.map(|p| AtomicU64::new(encode(p))),
                                        saved: Mutex::new(Saved {
                                            points,
                                            error: None,
                                        }),
                                        jobs: send.clone(),
                                        wake: wake.clone(),
                                    });
                                    banks.push(Arc::downgrade(&bank));
                                    bank
                                })
                                .map_err(|error| {
                                    tracing::error!(%error, "could not read hot cues");
                                    format!("Couldn’t read hot cues: {error}")
                                });
                            let _ = result.set(bank);
                        }
                        Job::Save { bank, slot, value } => {
                            let index = usize::from(slot);
                            let previous = bank.saved.lock().expect("cue status").points[index];
                            let point = decode(value);
                            let result = bank.file.set(slot, previous, point);
                            let mut saved = bank.saved.lock().expect("cue status");
                            if let Err(error) = result {
                                let cell = &bank.slots[index];
                                let restored = (value & !(REVISION - 1)) | encode(previous);
                                let _ = cell.compare_exchange(
                                    value,
                                    restored,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                );
                                let label = char::from(b'A'.saturating_add(slot));
                                let message = format!("Couldn’t save hot cue {label}: {error}");
                                tracing::error!(pad = %label, %error, "could not save hot cue");
                                saved.error = Some((slot, message));
                            } else {
                                saved.points[index] = point;
                                if saved.error.as_ref().is_some_and(|(s, _)| *s == slot) {
                                    saved.error = None;
                                }
                            }
                        }
                        Job::Flush(done) => {
                            let _ = done.send(());
                        }
                        Job::Stop => break,
                    }
                    let _ = wake.try_send(());
                }
            })?;
        Ok((
            Self {
                jobs,
                worker: Some(worker),
            },
            changes,
        ))
    }

    pub(crate) fn open(&self, files: AnalysisFiles) -> CueLoad {
        let result = Arc::new(OnceLock::new());
        if let Err(error) = self.jobs.send(Job::Open(files, result.clone())) {
            tracing::error!(%error, "could not queue hot cue load");
            let _ = result.set(Err("Hot cue storage unavailable".into()));
        }
        result
    }

    pub(crate) fn flush(&self) {
        let (done, wait) = mpsc::channel();
        if self.jobs.send(Job::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}
impl Drop for CueStore {
    fn drop(&mut self) {
        // An edit immediately followed by Quit still reaches disk.
        let _ = self.jobs.send(Job::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recalling_and_setting_a_cue_preserves_its_native_millisecond() {
        for ms in [0, 1, 2, 25, 32_025, 64_026, 3_600_001] {
            assert_eq!(to_frame(ms).and_then(to_ms), Some(ms));
        }
    }
}
