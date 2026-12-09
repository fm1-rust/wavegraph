use super::*;

#[test]
fn directory_contains_exactly_the_selected_slots() {
    assert_eq!(word(&IMAGE[4..]), Some(IMAGE.len()));
    let slots = Bank::ALL.len().saturating_mul(SLOTS);
    assert_eq!(word(&IMAGE[6..]), (slots > 0).then_some(6 + 2 * slots));
    assert!(Clip::read(IMAGE, slots).is_none());
    for &(bank, _) in Bank::ALL {
        for slot in 0..SLOTS {
            assert!(bank.clip(slot).is_some());
        }
        assert!(bank.clip(SLOTS).is_none());
    }
}

#[cfg(feature = "fm1-sync")]
#[test]
fn selected_clips_match_their_full_fm1_directory_entries() {
    for &(bank, name) in Bank::ALL {
        let index = FM1_BANKS
            .iter()
            .position(|&source| source == name)
            .expect("FM-1 bank");
        for slot in 0..SLOTS {
            let full = Clip::read(fm1::SEED, index * SLOTS + slot).expect("FM-1 slot");
            assert_eq!(bank.clip(slot), Some(full), "{name} slot {slot}");
        }
    }
}

#[test]
fn read_validates_record_boundaries_and_ignores_the_saved_tail() {
    let mut image = *b"WGS1\x15\0\x08\0\x01\x01\x02\x00\x3c\x09\x00\x3c\x70\x08\x08\x3c\x40tail";
    let clip = Clip::read(&image, 0).expect("one bar");
    assert_eq!(clip.pitches, &[60]);
    assert_eq!(clip.events[1].tick(), TICKS_PER_BAR);
    assert_eq!(clip.events[1].message(), MidiMessage::Off(60));
    assert!(Clip::read(&image, 1).is_none());
    assert!(Clip::read(&image[..20], 0).is_none());

    image[17] = 0x18; // Tick 129, beyond the loop boundary.
    assert!(Clip::read(&image, 0).is_none());
    image[17] = 0x0c; // Unsupported MIDI status.
    assert!(Clip::read(&image, 0).is_none());
    image[17] = 0x08;
    image[4] = 22; // First saved byte would spill into the event records.
    assert!(Clip::read(&image, 0).is_none());
}
