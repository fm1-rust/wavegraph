//! Instrument-owned sound presets.

/// A sound a host can present in a preset picker.
pub trait Preset {
    /// Short label suitable for an instrument panel.
    fn name(&self) -> &str;
    /// Describe the sound in a browser or help view.
    fn description(&self) -> &str;
}

/// Browse and recall the sounds supplied by an instrument.
///
/// The instrument chooses its preset type and display order. Cloning a selection
/// ends the host's borrow of the bank before recall. A factory bank can use a
/// small enum as its selection.
pub trait PresetBank {
    /// A preset accepted by this instrument.
    type Preset: Preset + Clone;
    /// Available sounds in display order. An empty slice is valid.
    fn presets(&self) -> &[Self::Preset];
    /// Recall the sound, including when reselecting it after live edits.
    fn load_preset(&mut self, preset: Self::Preset);
}
