// WaveGraph updated the crate paths in these upstream tests.
/// Expands to a unique module with a variety of tests for the given sample newtype.
///
/// Tests include basic operations and over/underflow checks.
macro_rules! test_type {
    ($T:ident, $mod_name:ident) => {
        mod $mod_name {
            #[test]
            fn ops() {
                use wavegraph_sample::types::$mod_name::$T;
                assert_eq!(
                    $T::new(8).unwrap() + $T::new(12).unwrap(),
                    $T::new(20).unwrap()
                );
                assert_eq!(
                    $T::new(12).unwrap() - $T::new(4).unwrap(),
                    $T::new(8).unwrap()
                );
                assert_eq!(
                    $T::new(2).unwrap() * $T::new(2).unwrap(),
                    $T::new(4).unwrap()
                );
                assert_eq!(
                    $T::new(3).unwrap() * $T::new(3).unwrap(),
                    $T::new(9).unwrap()
                );
                assert_eq!(
                    $T::new(5).unwrap() * $T::new(10).unwrap(),
                    $T::new(50).unwrap()
                );
                assert_eq!(
                    $T::new(16).unwrap() / $T::new(8).unwrap(),
                    $T::new(2).unwrap()
                );
                assert_eq!(
                    $T::new(8).unwrap() % $T::new(3).unwrap(),
                    $T::new(2).unwrap()
                );
            }

            #[cfg(debug_assertions)]
            #[test]
            #[should_panic]
            fn add_panic_debug() {
                use wavegraph_sample::types::$mod_name::{self, $T};
                let _ = $mod_name::MAX + $T::new(1).unwrap();
            }

            #[cfg(debug_assertions)]
            #[test]
            #[should_panic]
            fn sub_panic_debug() {
                use wavegraph_sample::types::$mod_name::{self, $T};
                let _ = $mod_name::MIN - $T::new(1).unwrap();
            }

            #[cfg(debug_assertions)]
            #[test]
            #[should_panic]
            fn mul_panic_debug() {
                use wavegraph_sample::types::$mod_name::{self, $T};
                let _ = $mod_name::MAX * $T::new(2).unwrap();
            }

            #[cfg(not(debug_assertions))]
            #[test]
            fn release_wrapping() {
                use wavegraph_sample::types::$mod_name::{self, $T};
                assert_eq!($mod_name::MIN - $T::new(1).unwrap(), $mod_name::MAX);
                assert_eq!($mod_name::MAX + $T::new(1).unwrap(), $mod_name::MIN);
            }
        }
    };
}

test_type!(I11, i11);
test_type!(U11, u11);
test_type!(I20, i20);
test_type!(U20, u20);
test_type!(I24, i24);
test_type!(U24, u24);
test_type!(I48, i48);
test_type!(U48, u48);

#[test]
fn i24_slice_borrows_the_original_words() {
    use wavegraph_sample::types::i24::{EQUILIBRIUM, I24, MAX, MIN};

    let samples = [EQUILIBRIUM, MIN, I24::from(-1), EQUILIBRIUM, MAX];
    let plane = &samples[1..];
    let words = I24::as_i32_slice(plane);
    assert_eq!(words.as_ptr(), plane.as_ptr().cast::<i32>());
    assert_eq!(words, &[-8_388_608, -1, 0, 8_388_607]);
    assert!(I24::as_i32_slice(&samples[..0]).is_empty());
}

#[test]
fn floating_pcm_matches_truncation_and_clipping() {
    use wavegraph_sample::types::i24::{I24, MAX, MIN};

    for sample in [
        f32::NEG_INFINITY,
        f32::MIN,
        -8_388_609.0,
        -8_388_608.0,
        -8_388_607.5,
        -32_769.0,
        -32_768.0,
        -32_767.5,
        -1.75,
        -0.0,
        f32::from_bits(1),
        0.75,
        1.75,
        32_767.0,
        32_767.5,
        32_768.0,
        8_388_607.0,
        8_388_607.5,
        8_388_608.0,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
        -f32::NAN,
    ] {
        assert_eq!(wavegraph_sample::pcm16_from_f32(sample), sample as i16);
        assert_eq!(
            I24::from_pcm_f32(sample).inner(),
            (sample as i32).clamp(MIN.inner(), MAX.inner())
        );
    }
}
