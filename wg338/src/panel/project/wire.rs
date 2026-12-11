//! Little-endian WG-338 project records. Counts are bounded before allocation.
use std::io;
use wavegraph::catalog::instrument::{self, Setting};
use wavegraph::{MidiMessage, Note, Step};
use wavegraph_303::{Message, Parameter};

pub(super) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid WG-338 project data")
}

// The project format stores switches in one byte and continuous values in four.
fn byte_setting(cc: u8) -> bool {
    cc == Parameter::Waveform.cc() || cc == Parameter::Muffler.cc()
}

#[derive(Default)]
pub(in crate::panel) struct Writer(pub Vec<u8>);
impl Writer {
    pub fn byte(&mut self, n: u8) {
        self.0.push(n);
    }
    pub fn flag(&mut self, b: bool) {
        self.byte(u8::from(b));
    }
    pub fn word(&mut self, n: u16) {
        self.0.extend(n.to_le_bytes());
    }
    pub fn int(&mut self, n: i16) {
        self.0.extend(n.to_le_bytes());
    }
    pub fn float(&mut self, n: f32) {
        self.0.extend(n.to_le_bytes());
    }
    pub fn grid(&mut self, steps: &[Step], slides: &[bool]) {
        self.byte(u8::try_from(steps.len()).expect("validated clip"));
        for (notes, &slide) in steps.iter().zip(slides) {
            self.byte(u8::try_from(notes.len()).expect("bounded notes") | (u8::from(slide) << 7));
            for note in notes {
                self.0.extend([note.number, note.velocity]);
            }
        }
    }
    pub fn bass(&mut self, message: Message) -> io::Result<()> {
        let setting = message.catalog_setting().ok_or_else(invalid)?;
        let cc = u8::try_from(setting.id).map_err(|_| invalid())?;
        self.byte(cc);
        if byte_setting(cc) {
            self.byte(instrument::byte(setting.value, u8::MAX).ok_or_else(invalid)?);
        } else {
            self.float(setting.value);
        }
        Ok(())
    }
}

pub(in crate::panel) struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn bytes(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let (value, tail) = self.0.split_at_checked(count).ok_or_else(invalid)?;
        self.0 = tail;
        Ok(value)
    }
    pub fn array<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        self.bytes(N)?.try_into().map_err(|_| invalid())
    }
    pub fn byte(&mut self) -> io::Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    pub fn flag(&mut self) -> io::Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid()),
        }
    }
    pub fn word(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    pub fn int(&mut self) -> io::Result<i16> {
        Ok(i16::from_le_bytes(self.array()?))
    }
    pub fn float(&mut self) -> io::Result<f32> {
        Ok(f32::from_le_bytes(self.array()?))
    }
    pub fn grid(&mut self) -> io::Result<(Vec<Step>, Vec<bool>)> {
        let count = self.byte()?;
        if !(16..=64).contains(&count) || !count.is_multiple_of(16) {
            return Err(invalid());
        }
        let mut steps = Vec::with_capacity(usize::from(count));
        let mut slides = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let header = self.byte()?;
            let mut notes = Step::new();
            for _ in 0..header & 0x7f {
                let [number, velocity] = self.array()?;
                notes
                    .push(Note { number, velocity })
                    .map_err(|_| invalid())?;
            }
            slides.push(header & 0x80 != 0);
            steps.push(notes);
        }
        Ok((steps, slides))
    }
    pub fn midi(&mut self) -> io::Result<MidiMessage> {
        MidiMessage::decode(self.array()?).ok_or_else(invalid)
    }
    pub fn bass(&mut self) -> io::Result<Message> {
        let cc = self.byte()?;
        let value = if byte_setting(cc) {
            f32::from(self.byte()?)
        } else {
            self.float()?
        };
        Message::from_catalog_setting(Setting {
            id: u16::from(cc),
            value,
        })
        .ok_or_else(invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph_303::{Muffler, Waveform};

    #[test]
    fn bass_records_keep_the_original_project_bytes() -> io::Result<()> {
        // These byte strings fix the historical tag, record width, and native units.
        let records: &[(Message, &[u8])] = &[
            (Message::CutoffHz(256.), &[74, 0, 0, 128, 67]),
            (Message::Resonance(0.5), &[71, 0, 0, 0, 63]),
            (Message::EnvOctaves(2.5), &[12, 0, 0, 32, 64]),
            (Message::DecaySeconds(0.25), &[75, 0, 0, 128, 62]),
            (Message::TuningSemitones(-1.5), &[104, 0, 0, 192, 191]),
            (Message::AttackSeconds(0.015625), &[73, 0, 0, 128, 60]),
            (Message::Accent(0.75), &[16, 0, 0, 64, 63]),
            (Message::Overdrive(0.125), &[17, 0, 0, 0, 62]),
            (Message::Waveform(Waveform::Sawtooth), &[70, 0]),
            (Message::Waveform(Waveform::Square), &[70, 1]),
            (Message::Muffler(Muffler::Off), &[18, 0]),
            (Message::Muffler(Muffler::One), &[18, 1]),
            (Message::Muffler(Muffler::Two), &[18, 2]),
        ];
        for &(message, bytes) in records {
            let mut out = Writer::default();
            out.bass(message)?;
            assert_eq!(out.0, bytes);
            let mut reader = Reader(bytes);
            assert_eq!(reader.bass()?, message);
            assert!(reader.0.is_empty());
            for n in 0..bytes.len() {
                assert!(Reader(&bytes[..n]).bass().is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_control_records() {
        for bytes in [
            &[70, 2][..],
            &[18, 3],
            &[71, 0, 0, 0, 64],    // Resonance above 1.
            &[74, 0, 0, 192, 127], // NaN cutoff.
            &[255, 0, 0, 0, 0],
        ] {
            assert_eq!(
                Reader(bytes)
                    .bass()
                    .expect_err("invalid bass record")
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        for message in [
            Message::Reset,
            Message::CutoffHz(f32::NAN),
            Message::Accent(2.),
        ] {
            let mut out = Writer::default();
            assert!(out.bass(message).is_err());
            assert!(out.0.is_empty());
        }
    }
}
