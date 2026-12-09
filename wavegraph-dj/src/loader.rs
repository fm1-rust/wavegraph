//! Both decks can share the same file load and its analysis results.
use crate::analysis::{Analysis, AnalysisPool};
use alloc::sync::Arc;
use std::{io, path::PathBuf};
use wavegraph_core::component::ComponentStore;
use wavegraph_media::{self as media, waveform::Waveform};

pub(crate) struct Load {
    pub(crate) media: Arc<media::Load>,
    analysis: Option<Arc<Analysis>>,
}

impl Load {
    /// Get the component for this load's clip, not the analysis task.
    pub(crate) fn waveform(&self) -> Option<&Arc<Waveform>> {
        self.analysis.as_ref()?.get(self.media.clip().as_ref())
    }

    pub(crate) fn start(path: PathBuf, pool: Option<&AnalysisPool>) -> io::Result<Arc<Self>> {
        let wake = pool.cloned();
        let media = media::Load::open_with_notify(path, move || {
            if let Some(pool) = &wake {
                pool.wake();
            }
        })?;
        let analysis = pool.map(|pool| pool.track(media.clip().clone()));
        Ok(Arc::new(Self { media, analysis }))
    }
}
