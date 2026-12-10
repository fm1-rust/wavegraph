//! Both decks can share the same file load and its analysis results.
use crate::analysis::{Analysis, AnalysisPool, DetectedKey, DetectedTempo};
use crate::artwork::Artwork;
use crate::hot_cues::{CueLoad, CueStore};
use alloc::sync::Arc;
use gpui::{App, Entity};
use std::io;
use wavegraph_core::component::ComponentStore;
use wavegraph_media::{self as media, waveform::Waveform};

pub(crate) struct Load {
    pub(crate) media: Arc<media::Load>,
    pub(crate) artwork: Entity<Artwork>,
    pub(crate) cues: Option<CueLoad>,
    analysis: Option<Arc<Analysis>>,
}

impl Load {
    /// Get the component for this load's clip, not the analysis task.
    pub(crate) fn waveform(&self) -> Option<&Arc<Waveform>> {
        self.analysis.as_ref()?.get(self.media.clip().as_ref())
    }

    pub(crate) fn tempo(&self) -> Option<&Arc<DetectedTempo>> {
        self.analysis.as_ref()?.get(self.media.clip().as_ref())
    }

    pub(crate) fn key(&self) -> Option<&Arc<DetectedKey>> {
        self.analysis.as_ref()?.get(self.media.clip().as_ref())
    }

    pub(crate) fn start(
        source: media::TrackSource,
        files: Option<media::analysis_files::AnalysisFiles>,
        store: Option<&CueStore>,
        pool: Option<&AnalysisPool>,
        cx: &mut App,
    ) -> io::Result<Arc<Self>> {
        let wake = pool.cloned();
        let (send, artwork) = Artwork::channel(cx);
        let mut send = Some(send);
        let cues =
            store.map(|s| {
                s.open(files.clone().unwrap_or_else(|| {
                    media::analysis_files::AnalysisFiles::adjacent(source.clone())
                }))
            });
        let media = media::Load::start(source, true, move |event| match event {
            media::LoadEvent::Metadata(metadata) => {
                if let Some(send) = send.take() {
                    let _ = send.send(metadata.cover_art);
                }
            }
            media::LoadEvent::PageReady | media::LoadEvent::Finished => {
                if let Some(pool) = &wake {
                    pool.wake();
                }
            }
            _ => {}
        })?;
        let analysis = pool.map(|pool| pool.track_file(&media, files));
        Ok(Arc::new(Self {
            media,
            cues,
            analysis,
            artwork,
        }))
    }
}
