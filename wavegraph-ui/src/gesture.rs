//! Pointer capture for instrument dials in logical faceplate coordinates.

/// The boundaries and native value changes of a captured control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture<V> {
    /// The pointer captured the dial at its current value.
    Begin,
    /// The performer changed the value.
    Change(V),
    /// The pointer was released normally.
    End,
    /// The host interrupted the gesture, for example on focus loss.
    Cancel,
}

/// One gesture event for the target captured on press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit<T, V> {
    /// Instrument instance and parameter, in the host's address space.
    pub target: T,
    /// Hosts decide how to apply, record, or undo each event.
    pub gesture: Gesture<V>,
}

/// Relative dial travel in logical faceplate coordinates.
#[derive(Clone, Copy, Debug)]
pub struct DialMotion {
    y: f32,
    position: f32,
}

impl DialMotion {
    /// Start at a sounding position within the 127-pixel sweep.
    #[must_use]
    pub fn new(position: f32, y: f32) -> Option<Self> {
        (y.is_finite() && (0.0..=127.0).contains(&position)).then_some(Self { y, position })
    }

    /// Move up to increase the value. Fine motion travels 0.12 intervals per pixel.
    pub fn move_to(&mut self, y: f32, fine: bool) -> Option<f32> {
        if !y.is_finite() {
            return None;
        }

        // Screen y grows down. Keep the physical pointer's latest y even at
        // an end stop so reversing direction moves the dial immediately.
        let next = (self.position + (self.y - y) * if fine { 0.12 } else { 1.0 }).clamp(0.0, 127.0);
        self.y = y;
        let previous = core::mem::replace(&mut self.position, next);
        (previous != next).then_some(next)
    }
}

/// A dial bound to a host target and an instrument's native scale.
#[derive(Clone, Copy, Debug)]
pub struct DialDrag<T, V> {
    target: T,
    motion: DialMotion,
    value_at: fn(f32) -> V,
}

impl<T: Copy, V> DialDrag<T, V> {
    /// Bind a target and its native scale at the displayed continuous position.
    #[must_use]
    pub fn begin(
        target: T,
        position: f32,
        y: f32,
        value_at: fn(f32) -> V,
    ) -> Option<(Self, Edit<T, V>)> {
        let drag = Self {
            target,
            motion: DialMotion::new(position, y)?,
            value_at,
        };
        let begin = drag.edit(Gesture::Begin);
        Some((drag, begin))
    }

    /// Move across the faceplate, retaining fractional travel between detents.
    /// Keep the previous capture when a host needs to retry a rejected change.
    pub fn move_to(&mut self, y: f32, fine: bool) -> Option<Edit<T, V>>
    where
        V: PartialEq,
    {
        let previous = self.motion.position;
        let next = self.motion.move_to(y, fine)?;
        let value = (self.value_at)(next);
        (value != (self.value_at)(previous)).then(|| self.edit(Gesture::Change(value)))
    }

    /// Report each new position on a continuous scale. The instrument converts
    /// the position once, even when its scale requires a table lookup.
    pub fn move_continuous(&mut self, y: f32, fine: bool) -> Option<Edit<T, V>> {
        let next = self.motion.move_to(y, fine)?;
        Some(self.edit(Gesture::Change((self.value_at)(next))))
    }

    /// Close the gesture on release.
    #[must_use]
    pub fn end(self) -> Edit<T, V> {
        self.edit(Gesture::End)
    }

    /// Close the gesture on interruption.
    #[must_use]
    pub fn cancel(self) -> Edit<T, V> {
        self.edit(Gesture::Cancel)
    }

    fn edit(&self, gesture: Gesture<V>) -> Edit<T, V> {
        Edit {
            target: self.target,
            gesture,
        }
    }
}
