// The build script and the reader must agree on the order of every feature subset.
macro_rules! banks {
    ($($bank:ident => $feature:literal),+ $(,)?) => {
        /// An instrument bank selected by its Cargo feature.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Bank {
            $(
                #[cfg(feature = $feature)]
                #[doc = concat!("The `", $feature, "` factory bank.")]
                $bank,
            )+
        }

        impl Bank {
            /// Enabled banks and their MIDI directory names, in compiled directory order.
            pub const ALL: &'static [(Self, &'static str)] = &[
                $(#[cfg(feature = $feature)] (Self::$bank, $feature),)+
            ];
        }

        /// Names of all ten banks in the FM-1's persistent WGS1 directory order.
        pub const FM1_BANKS: &[&str] = &[$($feature),+];
    };
}

banks! {
    Mono => "mono",
    Organ => "organ",
    Tb303Low => "tb303-low",
    Tr909 => "tr909",
    Tr808 => "tr808",
    Supersaw => "supersaw",
    Wavetable => "wavetable",
    Tb303High => "tb303-high",
    Sampler => "sampler",
    HouseM7 => "house-m7",
}
