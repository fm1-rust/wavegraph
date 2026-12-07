//! Panel feedback for an explicit save of the sequence bank.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SaveStatus {
    #[default]
    Clean,
    Changed,
    StopFirst,
    Saving,
    Saved,
    Failed,
    Full,
    Unavailable,
}

impl SaveStatus {
    pub(crate) fn request(&mut self, playing: bool) -> bool {
        match *self {
            Self::Saving | Self::Unavailable => false,
            Self::Clean | Self::Saved => {
                *self = Self::Saved;
                false
            }
            _ if playing => {
                *self = Self::StopFirst;
                false
            }
            _ => {
                *self = Self::Saving;
                true
            }
        }
    }

    pub(crate) fn changed(&mut self) {
        if *self != Self::Unavailable {
            *self = Self::Changed;
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Clean => "",
            Self::Changed => "* UNSAVED           ",
            Self::StopFirst => "STOP TO SAVE        ",
            Self::Saving => "SAVING              ",
            Self::Saved => "SAVED               ",
            Self::Failed => "SAVE FAILED         ",
            Self::Full => "BANK FULL           ",
            Self::Unavailable => "FLASH UNAVAILABLE   ",
        }
    }
}

#[cfg(target_os = "none")]
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Muting,
    Muted,
    Done(SaveStatus, super::song::Song, Option<u32>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_stopped_sequences_request_flash() {
        let mut state = SaveStatus::Clean;
        assert!(!state.request(false));
        state.changed();
        assert!(!state.request(true));
        assert_eq!(state, SaveStatus::StopFirst);
        assert!(state.request(false));
        assert!(!state.request(false));
        assert_eq!(SaveStatus::Full.label().trim_end(), "BANK FULL");
        state = SaveStatus::Failed;
        assert!(state.request(false));
        state = SaveStatus::Saved;
        assert!(!state.request(false));
    }
}
