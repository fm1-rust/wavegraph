//! Bar-quantized scene launching, performance recording, and arrangement replay.
//!
//! A scene is a host-owned snapshot. The player does not know how many tracks
//! it contains or how those tracks bind to instruments. Hosts apply a returned
//! scene at the same downbeat as their clip players and publish [`Progress`]
//! with the accepted audio block. Cumulative acknowledgments survive dropped
//! display updates without losing a launch or a completed take.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Launch nibbles are bounded by four scenes and 32 bars."
)]

/// Number of scene memories in a performance.
pub const SCENES: usize = 4;
/// Maximum length of the compact performance take.
pub const MAX_BARS: u8 = 32;

/// Inclusive, one-based transport locators, independent of the recorded take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoopBars {
    first: u8,
    last: u8,
}

impl LoopBars {
    /// Play every recorded bar, following changes to the take's length.
    pub const WHOLE: Self = Self {
        first: 1,
        last: MAX_BARS,
    };

    /// Both locators must name valid bars. A single-bar loop is valid.
    #[must_use]
    pub const fn new(first: u8, last: u8) -> Option<Self> {
        if first > 0 && first <= last && last <= MAX_BARS {
            Some(Self { first, last })
        } else {
            None
        }
    }

    /// Clamp the locators to an existing take. An empty take leaves the
    /// full range available so a musician can set up a loop before recording.
    #[must_use]
    pub fn bounds(self, bars: u8) -> (u8, u8) {
        let limit = if bars == 0 { MAX_BARS } else { bars };
        (self.first.min(limit), self.last.min(limit))
    }
}

/// Host-owned scene snapshot, independent of the DSP graph's node identities.
///
/// Implementations may use packed lane selections, fixed arrays, or handles
/// into host-owned immutable storage. Copying a snapshot must not allocate.
pub trait Scene: Copy + Default + Eq {
    /// Initial scene memories for this host.
    const INITIAL: [Self; SCENES];
}

/// A take records scene launches on audible downbeats, with an opening snapshot.
///
/// Each launch occupies one nibble: 0 through 3 selects a scene; 15 holds the
/// previous state. The opening snapshot permits an arbitrary combination of
/// clips, including one that does not match any stored scene.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Take<S> {
    /// Rack state at the first recorded downbeat.
    pub initial: S,
    /// Number of recorded bars, at most [`MAX_BARS`].
    pub bars: u8,
    launches: [u8; 16],
}

impl<S: Scene> Take<S> {
    /// Empty take with the host's first initial scene.
    pub const EMPTY: Self = Self::new(S::INITIAL[0]);

    /// Construct an empty take with an explicit opening snapshot.
    pub const fn new(initial: S) -> Self {
        Self {
            initial,
            bars: 0,
            launches: [0xff; 16],
        }
    }

    /// Scene launched at `bar`, or `None` for a held or out-of-range bar.
    pub fn launch(&self, bar: u8) -> Option<u8> {
        if bar >= self.bars {
            return None;
        }
        let pair = self.launches.get(usize::from(bar / 2))?;
        let scene = (pair >> ((bar & 1) * 4)) & 15;
        (scene < 4).then_some(scene)
    }

    /// Replace a bar's launch. Invalid bars and scene indices are ignored.
    pub fn set_launch(&mut self, bar: u8, scene: Option<u8>) {
        if bar >= self.bars || scene.is_some_and(|id| id >= 4) {
            return;
        }
        let Some(pair) = self.launches.get_mut(usize::from(bar / 2)) else {
            return;
        };
        let shift = (bar & 1) * 4;
        *pair = (*pair & !(15 << shift)) | (scene.unwrap_or(15) << shift);
    }

    /// Resize a nonempty take to 1 through [`MAX_BARS`] bars.
    /// Removed launches are cleared; extending a take adds held bars.
    pub fn resize(&mut self, bars: u8) {
        if self.bars == 0 {
            return;
        }
        let next = bars.clamp(1, MAX_BARS);
        for bar in next..self.bars {
            self.set_launch(bar, None);
        }
        self.bars = next;
    }

    /// Encode only the packed launch nibbles, leaving snapshot encoding to the host.
    /// Returns the written length, or `None` for a short buffer or invalid length.
    pub fn encode_launches(&self, out: &mut [u8]) -> Option<usize> {
        if self.bars > MAX_BARS {
            return None;
        }
        let len = usize::from(self.bars.div_ceil(2));
        out.get_mut(..len)?.copy_from_slice(&self.launches[..len]);
        Some(len)
    }

    /// Decode packed launch nibbles with an independently decoded snapshot.
    /// Rejects invalid scene indices, extra bytes, and launches past the final bar.
    pub fn from_launches(initial: S, bars: u8, bytes: &[u8]) -> Option<Self> {
        if bars > MAX_BARS || bytes.len() != usize::from(bars.div_ceil(2)) {
            return None;
        }
        for (i, byte) in bytes.iter().enumerate() {
            for (half, id) in [byte & 15, byte >> 4].into_iter().enumerate() {
                if id != 15 && (id >= 4 || i * 2 + half >= usize::from(bars)) {
                    return None;
                }
            }
        }
        let mut take = Self::new(initial);
        take.bars = bars;
        take.launches[..bytes.len()].copy_from_slice(bytes);
        Some(take)
    }
}

/// Scene memories and a compact performance take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Song<S> {
    /// Snapshots recalled by the four scene buttons.
    pub scenes: [S; SCENES],
    /// Recorded arrangement.
    pub take: Take<S>,
}

impl<S: Scene> Song<S> {
    /// Host initial scenes with an empty take.
    pub const INITIAL: Self = Self::new(S::INITIAL, S::INITIAL[0]);

    /// Construct scene memories with an empty take.
    pub const fn new(scenes: [S; SCENES], initial: S) -> Self {
        Self {
            scenes,
            take: Take::new(initial),
        }
    }
}

/// Control-side performance state, suitable for copying into an audio snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Jam<S> {
    /// Stored scene memories and most recently acknowledged take.
    pub song: Song<S>,
    /// Replay the arrangement rather than only manual launches.
    pub locked: bool,
    /// Recording intention; the player begins at an audible downbeat.
    pub recording: bool,
    request: u16,
    scene: u8,
    request_run: u32,
    request_locked: bool,
    record_id: u16,
    record_run: u32,
    awaiting_take: bool,
    applied: u16,
    saved_take: u16,
}

impl<S: Scene> Jam<S> {
    /// Host initial scenes, stopped recording, and free playback.
    pub const INITIAL: Self = Self::new(Song::INITIAL);

    /// Construct control state for a supplied song.
    pub const fn new(song: Song<S>) -> Self {
        Self {
            song,
            locked: false,
            recording: false,
            request: 0,
            scene: 0,
            request_run: 0,
            request_locked: false,
            record_id: 0,
            record_run: 0,
            awaiting_take: false,
            applied: 0,
            saved_take: 0,
        }
    }

    /// Queue a scene for the next downbeat and return its snapshot.
    ///
    /// `run` is a transport generation: odd values are playing and every stop
    /// or start increments the generation. While stopped, the host may apply
    /// the returned snapshot immediately. Replaces any earlier pending launch.
    pub fn launch(&mut self, id: u8, run: u32) -> Option<S> {
        let &scene = self.song.scenes.get(usize::from(id))?;
        self.scene = id;
        self.request = self.request.wrapping_add(1);
        self.request_run = run;
        self.request_locked = self.locked;
        Some(scene)
    }

    /// Scene awaiting an audio-side acknowledgment.
    pub fn pending(&self, progress: Progress<S>) -> Option<u8> {
        (self.request != progress.request).then_some(self.scene)
    }

    /// Toggle the recording intention, unless arrangement playback is locked.
    /// Start the transport before calling when arming from a stopped host.
    pub fn record(&mut self, run: u32) {
        self.set_recording(!self.recording, run);
    }

    /// Set the recording intention. Repeated identical intentions are ignored.
    pub fn set_recording(&mut self, recording: bool, run: u32) {
        if self.locked || self.recording == recording {
            return;
        }
        self.recording = recording;
        self.record_id = self.record_id.wrapping_add(1);
        self.record_run = run;
        self.awaiting_take = true;
    }

    /// Enable arrangement playback only when a nonempty take is acknowledged.
    pub fn lock(&mut self, locked: bool) {
        self.locked = locked && self.song.take.bars != 0 && !self.awaiting_take;
    }

    /// Acknowledge cumulative feedback from an accepted audio block.
    pub fn follow(&mut self, p: Progress<S>) -> Feedback<S> {
        let scene = if self.applied != p.revision {
            self.applied = p.revision;
            Some(p.scene)
        } else {
            None
        };
        let mut take_changed = false;
        if self.saved_take != p.take_revision {
            self.saved_take = p.take_revision;
            if let Some(take) = p.take
                && take != self.song.take
            {
                self.song.take = take;
                take_changed = true;
            }
        }
        if p.finished && p.record_id == self.record_id {
            self.recording = false;
            self.awaiting_take = false;
        }
        Feedback {
            scene,
            take_changed,
        }
    }

    /// Whether a persistent save can include the latest completed take.
    pub fn can_save(&self, p: Progress<S>) -> bool {
        !self.awaiting_take
            || (p.finished && p.record_id == self.record_id && self.saved_take == p.take_revision)
    }
}

/// Changes acknowledged by [`Jam::follow`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Feedback<S> {
    /// Newly applied scene; update the host's visible selections if present.
    pub scene: Option<S>,
    /// The acknowledged take changed and should be marked for persistence.
    pub take_changed: bool,
}

/// Cumulative audio-side feedback for the control-side [`Jam`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Progress<S> {
    /// Scene matching the current audible rack, if any.
    pub active: Option<u8>,
    /// Current zero-based bar of the recorded take.
    pub take_bar: u8,
    /// Arrangement playback is currently active.
    pub playing_take: bool,
    /// At least one recording downbeat has occurred.
    pub recording: bool,
    /// Recording reached [`MAX_BARS`].
    pub full: bool,
    request: u16,
    revision: u16,
    scene: S,
    record_id: u16,
    finished: bool,
    take_revision: u16,
    take: Option<Take<S>>,
}

impl<S: Copy> Progress<S> {
    /// Cumulative scene launch revision, including repeated launches of one scene.
    /// Compare for equality with the previously accepted block's revision.
    #[must_use]
    pub fn scene_revision(self) -> u16 {
        self.revision
    }

    /// Last scene applied by the player.
    pub fn scene(self) -> S {
        self.scene
    }

    /// Latest recording snapshot, including partial recordings.
    pub fn take(self) -> Option<Take<S>> {
        self.take
    }
}

/// Audio-side scene arbitration, recording, and arrangement replay.
#[derive(Clone, Copy, Debug, Default)]
pub struct Player<S> {
    /// Feedback to publish with accepted audio.
    pub progress: Progress<S>,
    armed: bool,
}

impl<S: Scene> Player<S> {
    /// Reconcile control intentions before rendering a block.
    ///
    /// `run` uses the generation convention of [`Jam::launch`]. `restart`
    /// denotes an observed transport edge, including a stop/start pair between
    /// blocks. Pausing without a transport edge preserves the current take.
    pub fn setup(&mut self, jam: &Jam<S>, run: u32, restart: bool) {
        let playing = run & 1 != 0;
        let p = &mut self.progress;
        if restart || !jam.locked {
            p.playing_take = false;
        }
        if restart && (p.recording || self.armed) {
            p.recording = false;
            self.armed = false;
            p.finished = true;
        }
        if p.record_id != jam.record_id {
            p.record_id = jam.record_id;
            self.armed = jam.recording && playing && jam.record_run == run;
            p.recording = false;
            p.finished = !self.armed;
            p.full = false;
        }
        // A launch queued while stopped may be followed by PLAY in the same
        // control update. A launch queued in an earlier run is cancelled.
        if p.request != jam.request
            && jam.request_run != run
            && !(jam.request_run & 1 == 0 && jam.request_run.wrapping_add(1) == run)
        {
            p.request = jam.request;
        }
        if jam.request_locked != jam.locked {
            p.request = jam.request;
        }
        if !playing && p.request != jam.request {
            self.apply(jam.song.scenes[usize::from(jam.scene)], Some(jam.scene));
            self.progress.request = jam.request;
        }
    }

    /// Audio-side scene that still overrides control-side selections.
    pub fn override_scene(&self, jam: &Jam<S>) -> Option<S> {
        (self.progress.revision != jam.applied || self.progress.playing_take)
            .then_some(self.progress.scene)
    }

    /// Clear the scene indicator when independent track edits change the rack.
    pub fn verify_active(&mut self, jam: &Jam<S>, scene: S) {
        if let Some(id) = self.progress.active
            && jam.song.scenes[usize::from(id)] != scene
        {
            self.progress.active = None;
        }
    }

    fn apply(&mut self, scene: S, active: Option<u8>) {
        self.progress.scene = scene;
        self.progress.active = active;
        self.progress.revision = self.progress.revision.wrapping_add(1);
    }

    /// Apply the next audible downbeat and return any scene that must launch.
    /// The closure captures current track selections only when recording needs it.
    pub fn downbeat(&mut self, jam: &Jam<S>, current: impl FnOnce() -> S) -> Option<S> {
        self.downbeat_in(jam, LoopBars::WHOLE, current)
    }

    /// Apply a downbeat within the playback range. On a jump to a held bar,
    /// recall the last recorded launch there. Locators never trim a recording.
    pub fn downbeat_in(
        &mut self,
        jam: &Jam<S>,
        region: LoopBars,
        current: impl FnOnce() -> S,
    ) -> Option<S> {
        let manual = (self.progress.request != jam.request).then_some(jam.scene);
        self.progress.request = jam.request;
        let mut launch = manual;
        let mut opening = None;
        if jam.locked && jam.song.take.bars != 0 {
            let take = &jam.song.take;
            let (first, last) = region.bounds(take.bars);
            let start = first - 1;
            let prev = self.progress.take_bar;
            let entering = !self.progress.playing_take || prev < start || prev >= last - 1;
            let bar = if entering { start } else { prev + 1 };
            self.progress.take_bar = bar;
            self.progress.playing_take = true;
            launch = manual.or_else(|| take.launch(bar));
            if entering && launch.is_none() {
                launch = (0..bar).rev().find_map(|i| take.launch(i));
            }
            if entering && launch.is_none() {
                let active = jam
                    .song
                    .scenes
                    .iter()
                    .position(|s| s == &take.initial)
                    .and_then(|i| u8::try_from(i).ok());
                opening = Some((take.initial, active));
            }
        }
        let change = launch
            .map(|id| (jam.song.scenes[usize::from(id)], Some(id)))
            .or(opening);
        if let Some((scene, active)) = change {
            self.apply(scene, active);
        }
        if self.armed {
            self.armed = false;
            self.progress.recording = true;
            self.progress.take = Some(Take::new(self.override_scene(jam).unwrap_or_else(current)));
        }
        let p = &mut self.progress;
        if p.recording
            && let Some(take) = &mut p.take
        {
            if take.bars == MAX_BARS {
                p.full = true;
                p.finished = true;
                p.recording = false;
                return change.map(|(scene, _)| scene);
            }
            p.take_bar = take.bars;
            take.bars = take.bars.saturating_add(1);
            take.set_launch(p.take_bar, manual);
            p.take_revision = p.take_revision.wrapping_add(1);
        }
        change.map(|(scene, _)| scene)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Six tracks deliberately exercises a scene larger than the FM-1 rack.
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    struct Rack([u16; 6]);

    impl Scene for Rack {
        const INITIAL: [Self; SCENES] =
            [Self([10; 6]), Self([20; 6]), Self([30; 6]), Self([40; 6])];
    }

    #[test]
    fn latest_launch_wins_and_feedback_survives_missed_blocks() {
        let mut jam = Jam::<Rack>::INITIAL;
        let mut player = Player::default();
        jam.launch(1, 1);
        player.setup(&jam, 1, true);
        jam.launch(2, 1);
        player.setup(&jam, 1, false);
        assert_eq!(jam.pending(player.progress), Some(2));
        assert_eq!(player.downbeat(&jam, Rack::default), Some(Rack([30; 6])));
        for _ in 0..5 {
            player.setup(&jam, 1, false);
        }
        assert_eq!(jam.pending(player.progress), None);
        assert_eq!(player.override_scene(&jam), Some(Rack([30; 6])));
        assert_eq!(jam.follow(player.progress).scene, Some(Rack([30; 6])));
        assert_eq!(jam.follow(player.progress).scene, None);
        assert_eq!(player.override_scene(&jam), None);
        player.verify_active(&jam, Rack([99; 6]));
        assert_eq!(player.progress.active, None);
    }

    #[test]
    fn loop_locators_restore_holds_and_follow_edits_on_downbeats() {
        let mut jam = Jam::<Rack>::INITIAL;
        jam.song.take.initial = Rack([55; 6]);
        jam.song.take.bars = 6;
        jam.song.take.set_launch(1, Some(1));
        jam.song.take.set_launch(4, Some(2));
        jam.lock(true);
        let original = jam.song.take;
        let mut player = Player::default();
        player.setup(&jam, 1, true);
        let region = LoopBars::new(3, 5).expect("three-bar loop");
        for (bar, scene) in [(2, Some(1)), (3, None), (4, Some(2)), (2, Some(1))] {
            assert_eq!(
                player.downbeat_in(&jam, region, Rack::default),
                scene.map(|id| Rack::INITIAL[id])
            );
            assert_eq!(player.progress.take_bar, bar);
        }
        let single = LoopBars::new(6, 6).expect("single-bar loop");
        jam.launch(3, 1);
        assert_eq!(
            player.downbeat_in(&jam, single, Rack::default),
            Some(Rack::INITIAL[3])
        );
        assert_eq!(
            player.downbeat_in(&jam, single, Rack::default),
            Some(Rack::INITIAL[2])
        );
        assert_eq!(player.progress.take_bar, 5);
        assert_eq!(
            player.downbeat_in(
                &jam,
                LoopBars::new(1, 1).expect("opening bar"),
                Rack::default
            ),
            Some(original.initial)
        );
        assert_eq!(jam.song.take, original);
        assert_eq!(single.bounds(2), (2, 2));
        assert_eq!(LoopBars::WHOLE.bounds(0), (1, MAX_BARS));
        for pair in [(0, 1), (3, 2), (1, MAX_BARS + 1)] {
            assert!(LoopBars::new(pair.0, pair.1).is_none());
        }
    }

    #[test]
    fn stopped_launch_survives_start_but_not_a_later_transport_run() {
        let mut jam = Jam::<Rack>::INITIAL;
        let mut player = Player::default();
        jam.launch(2, 0);
        player.setup(&jam, 1, true);
        assert_eq!(player.downbeat(&jam, Rack::default), Some(Rack([30; 6])));
        jam.launch(3, 1);
        player.setup(&jam, 3, true); // stop and start occurred between audio blocks
        assert_eq!(jam.pending(player.progress), None);
        assert_eq!(player.downbeat(&jam, Rack::default), None);
        jam.launch(1, 4);
        player.setup(&jam, 4, true);
        assert_eq!(player.progress.scene(), Rack([20; 6]));
        assert_eq!(jam.pending(player.progress), None);
    }

    #[test]
    fn record_audible_launches_and_restore_arbitrary_opening_on_wrap() {
        let mut jam = Jam::<Rack>::INITIAL;
        let mut player = Player::default();
        let opening = Rack([1, 2, 3, 4, 5, 6]);
        jam.record(1);
        player.setup(&jam, 1, true);
        assert!(!jam.can_save(player.progress));
        player.downbeat(&jam, || opening);
        player.downbeat(&jam, || opening);
        jam.launch(1, 1);
        jam.launch(3, 1);
        player.setup(&jam, 1, false);
        player.downbeat(&jam, || opening);
        jam.record(1);
        player.setup(&jam, 1, false);
        assert!(jam.follow(player.progress).take_changed);
        assert!(jam.can_save(player.progress));
        assert!(!jam.recording);
        assert_eq!(jam.song.take.initial, opening);
        assert_eq!(jam.song.take.bars, 3);
        assert_eq!(
            (
                jam.song.take.launch(0),
                jam.song.take.launch(1),
                jam.song.take.launch(2)
            ),
            (None, None, Some(3)),
        );
        jam.lock(true);
        player.setup(&jam, 3, true);
        for expected in [opening, opening, Rack([40; 6]), opening] {
            player.downbeat(&jam, || opening);
            assert_eq!(player.progress.scene(), expected);
            assert!(player.progress.playing_take);
        }
    }

    #[test]
    fn live_override_wins_then_rejoins_at_the_next_recorded_launch() {
        let mut jam = Jam::<Rack>::INITIAL;
        jam.song.take.bars = 4;
        jam.song.take.set_launch(1, Some(1));
        jam.song.take.set_launch(3, Some(2));
        jam.launch(3, 1); // queued while free, then invalidated by locking
        jam.lock(true);
        let mut player = Player::default();
        player.setup(&jam, 1, true);
        player.downbeat(&jam, Rack::default);
        assert_eq!(player.progress.active, Some(0));
        jam.launch(3, 1);
        player.setup(&jam, 1, false);
        for expected in [3, 3, 2, 0] {
            player.downbeat(&jam, Rack::default);
            assert_eq!(player.progress.active, Some(expected));
        }
        assert_eq!(jam.song.take.launch(1), Some(1));
    }

    #[test]
    fn bounded_recording_finishes_and_late_feedback_cannot_end_a_new_take() {
        let mut jam = Jam::<Rack>::INITIAL;
        let mut player = Player::default();
        jam.record(1);
        player.setup(&jam, 1, true);
        for _ in 0..=MAX_BARS {
            player.downbeat(&jam, Rack::default);
        }
        let old = player.progress;
        assert!(old.full);
        assert!(!old.recording);
        jam.follow(old);
        assert_eq!(jam.song.take.bars, MAX_BARS);
        jam.record(1);
        jam.follow(old);
        assert!(jam.recording);
        assert!(!jam.can_save(old));
        player.setup(&jam, 1, false);
        player.setup(&jam, 2, true); // stop before the armed take's first downbeat
        jam.follow(player.progress);
        assert!(!jam.recording);
        assert_eq!(jam.song.take.bars, MAX_BARS);
        assert!(jam.can_save(player.progress));
    }

    #[test]
    fn launch_encoding_rejects_invalid_nibbles_and_preserves_compact_bytes() {
        let initial = Rack([3; 6]);
        let mut take = Take::new(initial);
        take.bars = 3;
        take.set_launch(0, Some(1));
        take.set_launch(2, Some(3));
        let mut bytes = [0; 16];
        let n = take.encode_launches(&mut bytes).expect("sufficient buffer");
        assert_eq!(&bytes[..n], &[0xf1, 0xf3]);
        assert_eq!(Take::from_launches(initial, 3, &bytes[..n]), Some(take));
        assert_eq!(Take::from_launches(initial, 3, &[0xf1, 0x03]), None);
        assert_eq!(Take::from_launches(initial, 3, &[0xf1, 0xf4]), None);
        assert_eq!(Take::from_launches(initial, 3, &[0xf1]), None);
        assert_eq!(Take::from_launches(initial, 33, &[0xff; 16]), None);
        assert_eq!(take.encode_launches(&mut [0; 1]), None);
        take.resize(1);
        take.resize(3);
        assert_eq!(take.launch(2), None);
    }
}
