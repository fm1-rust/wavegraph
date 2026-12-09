//! Each load owns a clip revision. Either deck can keep that revision alive.
use alloc::sync::{Arc, Weak};
use std::{io, path::PathBuf, sync::OnceLock, thread};

use crate::{
    analysis::{Analysis, AnalysisPool},
    audio::Clip,
    media::{self, Track},
};

pub(crate) struct Load {
    pub(crate) clip: Arc<Clip>,
    pub(crate) analysis: Option<Arc<Analysis>>,
    header: OnceLock<(Track, Option<usize>)>,
    error: OnceLock<String>,
}

impl Load {
    fn new(clip: Arc<Clip>, pool: Option<&AnalysisPool>) -> Arc<Self> {
        Arc::new(Self {
            analysis: pool.map(|pool| pool.track(clip.clone())),
            clip,
            header: OnceLock::new(),
            error: OnceLock::new(),
        })
    }

    pub(crate) fn start(path: PathBuf, pool: Option<&AnalysisPool>) -> io::Result<Arc<Self>> {
        let (clip, retired) = Clip::streaming();
        let load = Self::new(Arc::new(clip), pool);
        let owner = Arc::downgrade(&load);
        let pool = pool.cloned();
        thread::Builder::new()
            .name("wavegraph-dj decode".into())
            .spawn(move || {
                decode(path, owner, pool);
                // Reclaim the PCM here, even when the last deck releases a long
                // recording during playback. The idle decoder holds no clip.
                retired.wait();
            })?;
        Ok(load)
    }

    pub(crate) fn ready(&self) -> Option<&Track> {
        if self.clip.available_frames() == 0 {
            return None;
        }
        self.header.get().map(|(track, _)| track)
    }

    pub(crate) fn estimated_frames(&self) -> Option<usize> {
        self.header.get().and_then(|(_, frames)| *frames)
    }

    pub(crate) fn frames(&self) -> usize {
        if self.clip.is_complete() {
            self.clip.available_frames()
        } else {
            self.estimated_frames()
                .unwrap_or(0)
                .max(self.clip.available_frames())
        }
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.get().map(String::as_str)
    }
}

fn decode(path: PathBuf, owner: Weak<Load>, pool: Option<AnalysisPool>) {
    if owner.strong_count() == 0 {
        return;
    }
    let result = media::open_track(&path).and_then(|(track, mut reader)| {
        publish(
            &owner,
            pool.as_ref(),
            track,
            reader.estimated_frames(),
            || reader.next_chunk(),
        )
    });
    if let Some(load) = owner.upgrade() {
        match result {
            Err(error) => {
                let _ = load.error.set(error.to_string());
            }
            Ok(()) if load.clip.available_frames() == 0 => {
                let _ = load.error.set("track contains no audio frames".into());
            }
            Ok(()) => {}
        }
        load.clip.finish();
        if let Some(pool) = &pool {
            pool.wake();
        }
    }
}

// Hold the owner only while publishing. Replacing a deck can cancel a decode
// between any two chunks, including while a blocking file read is in flight.
fn publish(
    owner: &Weak<Load>,
    pool: Option<&AnalysisPool>,
    track: Track,
    estimate: Option<usize>,
    mut next: impl FnMut() -> Result<Option<Vec<u8>>, symphonia::core::errors::Error>,
) -> Result<(), symphonia::core::errors::Error> {
    if let Some(load) = owner.upgrade() {
        let _ = load.header.set((track, estimate));
    }
    while owner.strong_count() != 0 {
        let Some(page) = next()? else { break };
        let Some(load) = owner.upgrade() else { break };
        load.clip.append(page);
        if let Some(pool) = pool {
            pool.wake();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::CHUNK_FRAMES;
    use core::time::Duration;
    use std::sync::mpsc;

    #[test]
    fn first_page_is_ready_while_the_rest_of_the_file_is_still_unread() {
        let load = Load::new(Arc::default(), None);
        let owner = Arc::downgrade(&load);
        let (waiting, ready) = mpsc::channel();
        let (resume, gate) = mpsc::channel();
        let track = Track {
            path: PathBuf::from("set.mp3"),
            title: "Set".into(),
            artist: String::new(),
            album: String::new(),
        };
        let worker = thread::spawn(move || {
            let mut pages = [vec![7; CHUNK_FRAMES * 4], vec![11; 4]].into_iter();
            publish(&owner, None, track, Some(100_000), || {
                if pages.len() == 1 {
                    waiting.send(()).expect("signal");
                    gate.recv_timeout(Duration::from_secs(5)).expect("resume");
                }
                Ok(pages.next())
            })
            .expect("decode");
            owner.upgrade().expect("deck").clip.finish();
        });
        ready
            .recv_timeout(Duration::from_secs(5))
            .expect("waiting on second read");
        assert_eq!(load.ready().expect("playable").title, "Set");
        assert_eq!(load.clip.chunk(0).expect("PCM")[0], 7);
        assert_eq!(load.frames(), 100_000);
        assert!(!load.clip.is_complete());
        resume.send(()).expect("resume");
        worker.join().expect("decode worker");
        assert_eq!(load.frames(), CHUNK_FRAMES + 1);
    }
}
