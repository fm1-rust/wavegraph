// The build script appends one row per WGL outlet. Both directions of the
// mapping expand from that table, including each voice's preferred send key.
macro_rules! midi_wiring {
    ($( $voice:ident => [$primary:literal $(, $alias:literal)*] ),+ $(,)?) => {
        impl Voice {
            /// The voice triggered by this MIDI key in the kit's note patch.
            #[must_use]
            #[deny(unreachable_patterns)]
            pub const fn from_midi_note(note: u8) -> Option<Self> {
                match note {
                    $( $primary $(| $alias)* => Some(Self::$voice), )+
                    _ => None,
                }
            }

            /// Preferred MIDI key for transmitting a strike to an external kit.
            #[must_use]
            #[deny(unreachable_patterns)]
            pub const fn midi_note(self) -> u8 {
                match self { $( Self::$voice => $primary, )+ }
            }
        }
    }
}
