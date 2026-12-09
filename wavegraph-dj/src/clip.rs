//! Append-only, normalized stereo PCM shared by the decoder, decks and analysis.
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{OnceLock, mpsc};

/// Number of normalized stereo frames per chunk, except for the final tail.
pub(crate) const CHUNK_FRAMES: usize = 2048;
pub(super) const FRAME_BYTES: usize = 4;

type Slots = Box<[OnceLock<Vec<u8>>]>;
type Directory = [OnceLock<Slots>; usize::BITS as usize];
fn empty_directory() -> Directory {
    [const { OnceLock::new() }; usize::BITS as usize]
}

/// The decoder drops its own clip references, then waits here to release the
/// PCM when the last deck, view, or analysis reader has finished with it.
pub(crate) struct Retirement(mpsc::Receiver<Directory>);

impl Retirement {
    pub(crate) fn wait(self) {
        drop(self.0.recv());
    }
}

/// Groups of 1, 2, 4, … chunk slots grow on the decoder thread. Neither the
/// index nor published PCM moves when later chunks arrive. Readers use plain
/// borrows and never take locks or wait for an unpublished slot.
pub(crate) struct Clip {
    groups: Directory,
    available: AtomicUsize,
    complete: AtomicBool,
    retirement: Option<mpsc::SyncSender<Directory>>,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            groups: empty_directory(),
            available: AtomicUsize::new(0),
            complete: AtomicBool::new(false),
            retirement: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Extent {
    pub(super) frames: usize,
    pub(super) complete: bool,
}

impl Clip {
    pub(crate) fn streaming() -> (Self, Retirement) {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut clip = Self::default();
        clip.retirement = Some(sender);
        (clip, Retirement(receiver))
    }

    /// Append once on the single decoder thread. A short chunk ends the PCM;
    /// finally call `finish` on EOF or an error to release any waiting decks.
    pub(crate) fn append(&self, pcm: Vec<u8>) {
        assert!(!self.is_complete());
        let frames = pcm.len() / FRAME_BYTES;
        assert!((1..=CHUNK_FRAMES).contains(&frames) && pcm.len().is_multiple_of(FRAME_BYTES));
        let first = self.available_frames();
        assert!(first.is_multiple_of(CHUNK_FRAMES), "PCM after final tail");
        let (group, slot) = Self::address(first / CHUNK_FRAMES).expect("addressable PCM");
        let slots = self.groups[group]
            .get_or_init(|| (0..1_usize << group).map(|_| OnceLock::new()).collect());
        assert!(slots[slot].set(pcm).is_ok(), "chunk already published");
        self.available.store(
            first.checked_add(frames).expect("addressable PCM"),
            Ordering::Release,
        );
    }

    pub(crate) fn finish(&self) {
        self.complete.store(true, Ordering::Release);
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }

    pub(crate) fn available_frames(&self) -> usize {
        self.available.load(Ordering::Acquire)
    }

    pub(super) fn extent(&self) -> Extent {
        // Observe completion first so a completed snapshot includes its tail.
        let complete = self.is_complete();
        Extent {
            frames: self.available_frames(),
            complete,
        }
    }

    fn address(index: usize) -> Option<(usize, usize)> {
        let one_based = index.checked_add(1)?;
        let group = one_based.ilog2() as usize;
        Some((group, one_based ^ (1_usize << group)))
    }

    pub(crate) fn chunk(&self, index: usize) -> Option<&[u8]> {
        let (group, slot) = Self::address(index)?;
        Some(self.groups[group].get()?[slot].get()?.as_slice())
    }

    /// Borrow contiguous PCM directly. Only an unaligned render that straddles
    /// a chunk boundary needs the voice's fixed-size scratch buffer.
    pub(super) fn window<'a>(
        &'a self,
        frame: usize,
        frames: usize,
        scratch: &'a mut [u8],
    ) -> &'a [u8] {
        if frames == 0 {
            return &[];
        }
        let index = frame / CHUNK_FRAMES;
        let offset = (frame % CHUNK_FRAMES).saturating_mul(FRAME_BYTES);
        let bytes = frames.saturating_mul(FRAME_BYTES);
        let first = &self.chunk(index).expect("published PCM")[offset..];
        if let Some(window) = first.get(..bytes) {
            return window;
        }
        let window = &mut scratch[..bytes];
        let (prefix, suffix) = window.split_at_mut(first.len());
        prefix.copy_from_slice(first);
        let next = self
            .chunk(index.saturating_add(1))
            .expect("published next chunk");
        suffix.copy_from_slice(&next[..suffix.len()]);
        window
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        if let Some(sender) = &self.retirement {
            // This clip is the channel's sole producer and sends exactly once.
            // Releasing thousands of Vec allocations happens on its decoder.
            let groups = core::mem::replace(&mut self.groups, empty_directory());
            let _ = sender.try_send(groups);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::sync::Arc;

    #[test]
    fn later_groups_preserve_published_slices_and_retire_after_the_last_reader() {
        let (clip, retirement) = Clip::streaming();
        let producer = Arc::new(clip);
        let consumer = producer.clone();
        producer.append(vec![7; CHUNK_FRAMES * FRAME_BYTES]);
        let first = consumer.chunk(0).expect("first chunk");
        for value in 1..10 {
            producer.append(vec![value; CHUNK_FRAMES * FRAME_BYTES]);
        }
        producer.append(vec![11; FRAME_BYTES]);
        producer.finish();
        drop(producer);

        assert_eq!(first[0], 7);
        assert!(consumer.chunk(9).is_some_and(|data| data[0] == 9));
        assert_eq!(consumer.chunk(10), Some([11; FRAME_BYTES].as_slice()));
        assert!(consumer.chunk(11).is_none());
        assert_eq!(consumer.available_frames(), 10 * CHUNK_FRAMES + 1);
        assert!(matches!(
            retirement.0.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        drop(consumer);
        let directory = retirement
            .0
            .try_recv()
            .expect("directory handed to decoder");
        assert_eq!(
            directory[0].get().expect("first group")[0]
                .get()
                .expect("PCM")[0],
            7
        );
    }
}
