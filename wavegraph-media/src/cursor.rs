//! Cooperative, sequential reads of decoded PCM.
//!
//! # One idle turn per call
//!
//! ```rust
//! use core::num::NonZeroUsize;
//! use wavegraph_media::{
//!     cursor::{AnalysisCursor, DecoderBlocks, Frame, PcmStep},
//!     tempo::TempoDetector,
//! };
//!
//! // The host calls this once to set up a track. The returned closure is one
//! // idle turn. The decoder callback owns the file and codec state.
//! fn tempo_task<'a, E: 'a>(
//!     output: &'a mut [Frame],
//!     decode: impl FnMut(&mut [Frame]) -> Result<PcmStep<usize>, E> + 'a,
//!     hz: u32,
//! ) -> Option<impl FnMut() -> Result<(PcmStep<usize>, Option<u16>), E> + 'a> {
//!     let mut detector = TempoDetector::new(hz)?;
//!     let mut cursor = AnalysisCursor::new(DecoderBlocks::new(output, decode));
//!     let budget = NonZeroUsize::new(128)?;
//!     Some(move || {
//!         let step = cursor.step(&mut detector, budget)?;
//!         Ok((step, detector.estimate().map(|tempo| tempo.tenths())))
//!     })
//! }
//! ```

use crate::{Analyzer, FRAME_BYTES};
#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::{num::NonZeroUsize, ops::Range};

/// One interleaved stereo PCM16LE frame.
pub type Frame = [u8; FRAME_BYTES];

/// Outcome of one attempt to advance a PCM reader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcmStep<T> {
    /// New frames are available, or were consumed by an analyzer.
    Ready(T),
    /// The source needs I/O or another decode step. Yield to the host.
    Pending,
    /// End of input, including the final short block.
    End,
}

/// Sequential decoded blocks for one independent reader.
pub trait PcmSource {
    /// A storage or codec failure.
    type Error;

    /// The current block, empty if a refill is needed. Keep it valid until
    /// the next advance.
    fn block(&self) -> &[Frame];

    /// Attempt to produce one new block. An idle-task source can return
    /// `Pending` while playback has priority for the storage device.
    ///
    /// # Errors
    /// Propagates source-specific I/O or decode errors.
    fn advance(&mut self) -> Result<PcmStep<()>, Self::Error>;
}

/// With `alloc`, a fully decoded track can move directly into a cursor.
#[cfg(feature = "alloc")]
impl PcmSource for Vec<Frame> {
    type Error = core::convert::Infallible;

    fn block(&self) -> &[Frame] {
        self
    }

    fn advance(&mut self) -> Result<PcmStep<()>, Self::Error> {
        Ok(PcmStep::End)
    }
}

/// Supplies a decoder with one reusable, caller-owned PCM buffer.
/// The closure owns its file/codec position and reports the count written.
/// It may yield between I/O operations with [`PcmStep::Pending`].
#[derive(Debug)]
pub struct DecoderBlocks<'a, D> {
    buffer: &'a mut [Frame],
    valid: usize,
    decode: D,
}

impl<'a, D> DecoderBlocks<'a, D> {
    /// Give a decoder its output buffer. Size it for one codec block.
    ///
    /// # Panics
    /// Panics if the buffer is empty.
    pub fn new(buffer: &'a mut [Frame], decode: D) -> Self {
        assert!(!buffer.is_empty());
        Self {
            buffer,
            valid: 0,
            decode,
        }
    }
}

impl<E, D> PcmSource for DecoderBlocks<'_, D>
where
    D: FnMut(&mut [Frame]) -> Result<PcmStep<usize>, E>,
{
    type Error = E;

    fn block(&self) -> &[Frame] {
        &self.buffer[..self.valid]
    }

    /// # Panics
    /// Panics if the decoder reports more frames than fit in its output buffer.
    fn advance(&mut self) -> Result<PcmStep<()>, E> {
        match (self.decode)(self.buffer)? {
            PcmStep::Ready(n) => {
                assert!(n <= self.buffer.len());
                self.valid = n;
                Ok(PcmStep::Ready(()))
            }
            PcmStep::Pending => Ok(PcmStep::Pending),
            PcmStep::End => Ok(PcmStep::End),
        }
    }
}

/// A sequential analysis position. Unconsumed frames stay in the source's
/// current block across scheduling turns.
#[derive(Debug)]
pub struct AnalysisCursor<S> {
    source: S,
    unread: Range<usize>,
    finished: bool,
}

impl<S: PcmSource> AnalysisCursor<S> {
    /// Start at the beginning of a fresh source.
    pub fn new(source: S) -> Self {
        let unread = 0..source.block().len();
        Self {
            source,
            unread,
            finished: false,
        }
    }

    /// Feed at most `budget` frames, requesting at most one new block.
    /// Stop polling at `End`. Repeated polls at EOF are harmless.
    /// A decode step has its own cost in addition to this PCM frame budget.
    ///
    /// # Errors
    /// Propagates errors from the source without finalizing the analyzer.
    pub fn step(
        &mut self,
        pass: &mut dyn Analyzer,
        budget: NonZeroUsize,
    ) -> Result<PcmStep<usize>, S::Error> {
        if self.finished {
            return Ok(PcmStep::End);
        }
        if self.unread.is_empty() {
            match self.source.advance()? {
                PcmStep::Pending => return Ok(PcmStep::Pending),
                PcmStep::End => {
                    pass.finish();
                    self.finished = true;
                    return Ok(PcmStep::End);
                }
                PcmStep::Ready(()) => self.unread = 0..self.source.block().len(),
            }
        }
        let n = self.unread.len().min(budget.get());
        if n == 0 {
            return Ok(PcmStep::Pending);
        }
        let end = self.unread.start.saturating_add(n);
        pass.process(self.source.block()[self.unread.start..end].as_flattened());
        self.unread.start = end;
        Ok(PcmStep::Ready(n))
    }
}
