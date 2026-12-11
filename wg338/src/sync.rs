//! Device discovery, SysEx and flash polling run on a Tokio blocking worker.
mod native;
use core::time::Duration;
pub(crate) use native::Bank;
pub(crate) use native::host_scene;
use std::{
    io, thread,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use wavegraph_patterns::factory;
use wavegraph_remote::{
    Transport, UsbTransport,
    bank::{self, CHUNK, Failure, Record},
    protocol::{self, MAX_FRAME, MAX_PAYLOAD},
};

const TIMEOUT: Duration = Duration::from_secs(2);
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Send,
    Receive,
}
pub(crate) enum Outcome {
    Sent,
    Unchanged,
    Received(Bank),
}
pub(crate) enum Job {
    Send(Bank, bool),
    Receive,
}

fn port_name() -> Option<String> {
    std::env::var("WG338_FM1_PORT").ok()
}

/// Keep enumeration off the audio runtime's control thread. The stopped rack
/// only needs a window event when an FM-1 appears or disappears.
pub(super) async fn watch_connection(mut notify: impl FnMut(bool) -> bool) {
    let mut connected = false;
    loop {
        let Ok(present) =
            tokio::task::spawn_blocking(|| UsbTransport::is_present(port_name().as_deref())).await
        else {
            return;
        };
        if present != connected {
            connected = present;
            if !notify(present) {
                return;
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

pub(crate) fn run(job: Job, progress: impl FnMut(u8)) -> io::Result<Outcome> {
    let name = port_name();
    let mut midi = UsbTransport::connect(name.as_deref(), TIMEOUT).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            io::Error::new(
                e.kind(),
                "FM-1 not found. Connect it over USB and try again",
            )
        } else {
            io::Error::new(e.kind(), format!("Could not open the FM-1 MIDI port ({e})"))
        }
    })?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let id = time.subsec_nanos() ^ std::process::id().rotate_left(16);
    transfer(&mut midi, id, job, progress)
}

struct Session<'a, T> {
    midi: &'a mut T,
    id: u32,
    scratch: [u8; MAX_PAYLOAD],
}
impl<T: Transport> Session<'_, T> {
    fn exchange(&mut self, record: Record<'_>) -> io::Result<Record<'_>> {
        let mut frame = [0; MAX_FRAME];
        let len = bank::encode(self.id, record, &mut frame).map_err(io::Error::other)?;
        self.midi.send(&frame[..len])?;
        let started = Instant::now();
        loop {
            let wait = TIMEOUT.saturating_sub(started.elapsed());
            if wait.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let bytes = self.midi.receive(wait)?;
            if protocol::request_id(&bytes) != Ok(self.id) {
                continue;
            }
            if !bank::is_bank(&bytes) {
                return Err(match protocol::decode(&bytes, &mut self.scratch) {
                    Ok((_, protocol::Message::Error(protocol::ErrorCode::Busy))) => {
                        io::Error::other("The FM-1 MIDI port is busy. Try again")
                    }
                    _ => io::Error::other("The connected firmware does not support FM-1 bank sync"),
                });
            }
            let (_, reply) = bank::decode(&bytes, &mut self.scratch)
                .map_err(|_| io::Error::other("FM-1 returned an incompatible bank reply"))?;
            if let Record::Error(why) = reply {
                return Err(io::Error::other(match why {
                    Failure::Busy => "Stop the FM-1 and save its local edits before sending",
                    Failure::Stale => "The FM-1 bank changed. Start the transfer again",
                    Failure::Invalid if matches!(record, Record::Put { .. }) => {
                        "Bank full. The FM-1 has no room for these edits."
                    }
                    Failure::Invalid => "The FM-1 rejected the bank size, contents or checksum",
                    Failure::Storage => "FM-1 sequence storage is unavailable or the save failed",
                }));
            }
            return Ok(reply);
        }
    }
}

fn transfer(
    midi: &mut impl Transport,
    id: u32,
    job: Job,
    mut progress: impl FnMut(u8),
) -> io::Result<Outcome> {
    let mut session = Session {
        midi,
        id,
        scratch: [0; MAX_PAYLOAD],
    };
    let Record::Info {
        seed,
        len,
        checksum,
    } = session.exchange(Record::Open).map_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            io::Error::new(
                e.kind(),
                "FM-1 did not answer. Install firmware with bank sync support",
            )
        } else {
            e
        }
    })?
    else {
        return Err(native::invalid());
    };
    let previous = matches!(job, Job::Receive) && seed == factory::EIGHT_SLOT_FINGERPRINT;
    if seed != factory::FINGERPRINT && !previous {
        return Err(io::Error::other(
            "The FM-1 and WG-338 use different factory banks",
        ));
    }
    let length = usize::from(len);
    let mut data = Vec::with_capacity(length);
    let read_share = if matches!(job, Job::Receive) { 100 } else { 40 };
    while data.len() < length {
        let at = u16::try_from(data.len()).map_err(|_| native::invalid())?;
        let Record::Data { offset, bytes } = session.exchange(Record::Get(at))? else {
            return Err(native::invalid());
        };
        if offset != at || data.len().saturating_add(bytes.len()) > length {
            return Err(native::invalid());
        }
        data.extend(bytes);
        progress(percent(data.len(), length, read_share));
    }
    if bank::fingerprint(&data) != checksum {
        return Err(native::invalid());
    }
    let mut image = Bank::decode(&data).ok_or_else(native::invalid)?;
    let Job::Send(local, received_take) = job else {
        return Ok(Outcome::Received(image));
    };
    image.merge(&local, received_take);
    let upload = image.encode()?;
    if upload == data {
        return Ok(Outcome::Unchanged);
    }
    let len = u16::try_from(upload.len())
        .map_err(|_| io::Error::other("Bank exceeds the MIDI transfer's 16-bit length limit"))?;
    if session.exchange(Record::Put {
        len,
        checksum: bank::fingerprint(&upload),
    })? != Record::Ack(0)
    {
        return Err(native::invalid());
    }
    let mut offset = 0u16;
    for bytes in upload.chunks(CHUNK) {
        let next =
            offset.saturating_add(u16::try_from(bytes.len()).map_err(|_| native::invalid())?);
        if session.exchange(Record::Data { offset, bytes })? != Record::Ack(next) {
            return Err(native::invalid());
        }
        offset = next;
        progress(40u8.saturating_add(percent(usize::from(next), upload.len(), 55)));
    }
    let started = Instant::now();
    let mut request = Record::Commit;
    loop {
        match session.exchange(request).map_err(|e| {
            if matches!(
                e.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::TimedOut
            ) {
                io::Error::new(e.kind(), "Save unconfirmed. Receive from the FM-1 to check")
            } else {
                e
            }
        })? {
            Record::Done => return Ok(Outcome::Sent),
            Record::Pending if started.elapsed() < Duration::from_secs(6) => {
                thread::sleep(Duration::from_millis(20));
                request = Record::Poll;
            }
            Record::Pending => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Save unconfirmed. Receive from the FM-1 to check",
                ));
            }
            _ => return Err(native::invalid()),
        }
    }
}
fn percent(done: usize, total: usize, scale: u8) -> u8 {
    u8::try_from(
        done.saturating_mul(usize::from(scale))
            .checked_div(total)
            .unwrap_or(0),
    )
    .unwrap_or(scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Port {
        flash: Vec<u8>,
        staged: Vec<u8>,
        reply: Vec<u8>,
        checksum: u32,
        seed: u32,
        corrupt: bool,
        fail_commit: bool,
        capacity: u16,
        writes: usize,
    }
    impl Default for Port {
        fn default() -> Self {
            Self {
                flash: Vec::new(),
                staged: Vec::new(),
                reply: Vec::new(),
                checksum: 0,
                seed: factory::FINGERPRINT,
                corrupt: false,
                fail_commit: false,
                capacity: u16::MAX,
                writes: 0,
            }
        }
    }
    impl Transport for Port {
        fn send(&mut self, frame: &[u8]) -> io::Result<()> {
            let mut scratch = [0; MAX_PAYLOAD];
            let (id, req) = bank::decode(frame, &mut scratch).map_err(io::Error::other)?;
            let reply = match req {
                Record::Open => Record::Info {
                    seed: self.seed,
                    len: u16::try_from(self.flash.len()).map_err(io::Error::other)?,
                    checksum: bank::fingerprint(&self.flash) ^ u32::from(self.corrupt),
                },
                Record::Get(offset) => {
                    let start = usize::from(offset);
                    Record::Data {
                        offset,
                        bytes: &self.flash
                            [start..start.saturating_add(CHUNK).min(self.flash.len())],
                    }
                }
                Record::Put { len, .. } if len > self.capacity => Record::Error(Failure::Invalid),
                Record::Put { checksum, .. } => {
                    self.writes = self.writes.saturating_add(1);
                    self.staged.clear();
                    self.checksum = checksum;
                    Record::Ack(0)
                }
                Record::Data { offset, bytes } => {
                    assert_eq!(usize::from(offset), self.staged.len());
                    self.staged.extend(bytes);
                    Record::Ack(u16::try_from(self.staged.len()).map_err(io::Error::other)?)
                }
                Record::Commit => {
                    assert_eq!(self.checksum, bank::fingerprint(&self.staged));
                    Record::Pending
                }
                Record::Poll if self.fail_commit => Record::Error(Failure::Storage),
                Record::Poll => {
                    self.flash.clone_from(&self.staged);
                    Record::Done
                }
                _ => return Err(native::invalid()),
            };
            self.reply.resize(MAX_FRAME, 0);
            let len = bank::encode(id, reply, &mut self.reply).map_err(io::Error::other)?;
            self.reply.truncate(len);
            Ok(())
        }
        fn receive(&mut self, _: Duration) -> io::Result<Vec<u8>> {
            Ok(core::mem::take(&mut self.reply))
        }
    }

    #[test]
    fn multichunk_receive_edit_send_waits_for_flash_ack() -> io::Result<()> {
        let mut port = Port::default();
        let mut data = Vec::new();
        for slot in 0..16 {
            let key = wavegraph_patterns::bank::bar_key(slot, 0).expect("valid slot");
            data.extend((0x8200 | u16::from(key)).to_le_bytes());
            for _ in 0..16 {
                data.extend([42, 0xe3]);
            }
        }
        port.flash = data.clone();
        let Outcome::Received(mut image) = transfer(&mut port, 12, Job::Receive, |_| {})? else {
            return Err(native::invalid());
        };
        assert_eq!(image.encode()?, data);
        assert!(matches!(
            transfer(&mut port, 13, Job::Send(image.clone(), true), |_| {})?,
            Outcome::Unchanged
        ));
        assert_eq!(port.writes, 0);
        image.song.scenes[2] =
            wavegraph_patterns::bank::Scene::new([15, 8, 9, 7], [false, false, false, true])
                .expect("valid scene");
        let expected = image.encode()?;
        port.fail_commit = true;
        assert!(transfer(&mut port, 14, Job::Send(image.clone(), true), |_| {}).is_err());
        assert_eq!(port.flash, data);
        port.fail_commit = false;
        assert!(matches!(
            transfer(&mut port, 15, Job::Send(image, true), |_| {})?,
            Outcome::Sent
        ));
        assert_eq!(port.flash, expected);
        Ok(())
    }
    #[test]
    fn device_capacity_is_checked_before_uploading_edits() -> io::Result<()> {
        let bytes = [0x10, 2, 1, 0, 0x81, 45, 100];
        let edits = Bank::decode(&bytes).ok_or_else(native::invalid)?;
        let size = u16::try_from(bytes.len()).map_err(io::Error::other)?;
        let mut port = Port {
            capacity: size.saturating_sub(1),
            ..Port::default()
        };
        let error = transfer(&mut port, 14, Job::Send(edits.clone(), true), |_| {})
            .err()
            .ok_or_else(native::invalid)?;
        assert_eq!(
            error.to_string(),
            "Bank full. The FM-1 has no room for these edits."
        );
        assert_eq!(port.writes, 0);
        assert!(port.staged.is_empty() && port.flash.is_empty());
        port.capacity = size;
        assert!(matches!(
            transfer(&mut port, 15, Job::Send(edits, true), |_| {})?,
            Outcome::Sent
        ));
        assert_eq!(port.flash, bytes);
        Ok(())
    }

    #[test]
    fn receive_eight_slot_edits_before_upgrading_firmware() -> io::Result<()> {
        let mut port = Port {
            seed: factory::EIGHT_SLOT_FINGERPRINT,
            flash: vec![0x80, 0x02, 1, 0, 0x81, 42, 99],
            ..Port::default()
        };
        let Outcome::Received(old) = transfer(&mut port, 16, Job::Receive, |_| {})? else {
            return Err(native::invalid());
        };
        assert_eq!(old.encode()?, port.flash);
        assert!(transfer(&mut port, 17, Job::Send(old, true), |_| {}).is_err());
        assert_eq!(port.writes, 0);
        Ok(())
    }

    #[test]
    fn incompatible_factory_and_damaged_read_never_start_a_write() {
        let mut port = Port::default();
        port.seed ^= 1;
        assert!(transfer(&mut port, 10, Job::Send(Bank::default(), false), |_| {}).is_err());
        port.seed ^= 1;
        port.corrupt = true;
        assert!(transfer(&mut port, 11, Job::Send(Bank::default(), false), |_| {}).is_err());
        assert_eq!(port.writes, 0);
    }
}
