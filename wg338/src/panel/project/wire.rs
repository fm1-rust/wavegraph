//! Little-endian WG-338 project records. Counts are bounded before allocation.
use std::io;
use wavegraph::{MidiMessage, Note, Step};
use wavegraph_303::{Message, Muffler, Parameter, Waveform};

pub(super) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid WG-338 project data")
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
        let parameter = Parameter::from_message(message).ok_or_else(invalid)?;
        self.byte(parameter.cc());
        match message {
            Message::Waveform(w) => self.flag(w == Waveform::Square),
            Message::Muffler(m) => self.byte(match m {
                Muffler::Off => 0,
                Muffler::One => 1,
                Muffler::Two => 2,
            }),
            Message::CutoffHz(v)
            | Message::Resonance(v)
            | Message::EnvOctaves(v)
            | Message::DecaySeconds(v)
            | Message::TuningSemitones(v)
            | Message::AttackSeconds(v)
            | Message::Accent(v)
            | Message::Overdrive(v) => self.float(v),
            _ => return Err(invalid()),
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
        let parameter = Parameter::from_cc(self.byte()?).ok_or_else(invalid)?;
        Ok(match parameter {
            Parameter::Waveform => Message::Waveform(if self.flag()? {
                Waveform::Square
            } else {
                Waveform::Sawtooth
            }),
            Parameter::Muffler => Message::Muffler(match self.byte()? {
                0 => Muffler::Off,
                1 => Muffler::One,
                2 => Muffler::Two,
                _ => return Err(invalid()),
            }),
            Parameter::Cutoff => Message::CutoffHz(self.float()?),
            Parameter::Resonance => Message::Resonance(self.float()?),
            Parameter::EnvMod => Message::EnvOctaves(self.float()?),
            Parameter::Decay => Message::DecaySeconds(self.float()?),
            Parameter::Tuning => Message::TuningSemitones(self.float()?),
            Parameter::Attack => Message::AttackSeconds(self.float()?),
            Parameter::Accent => Message::Accent(self.float()?),
            Parameter::Overdrive => Message::Overdrive(self.float()?),
        })
    }
}
