//! A transfer borrows the existing flash writer's work buffer. The mounted
//! factory clips and last committed edits stay readable until a successful save.
use wavegraph_remote::bank::{CHUNK, Failure, Record, fingerprint};

#[derive(Clone, Copy, Default)]
pub enum Import {
    #[default]
    Idle,
    Request(u32),
    Saving(u32),
    Finished(u32, Result<(), Failure>),
}

impl Import {
    pub(crate) fn busy(self) -> bool {
        matches!(self, Self::Request(_) | Self::Saving(_))
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) enum Transfer {
    #[default]
    Idle,
    Reading {
        id: u32,
        len: u16,
    },
    Writing {
        id: u32,
        len: u16,
        next: u16,
        checksum: u32,
    },
    Ready {
        id: u32,
        len: u16,
    },
}

impl Transfer {
    pub(super) fn open(&mut self, id: u32, seed: u32, tail: &[u8]) -> Record<'static> {
        let len = u16::try_from(tail.len()).expect("flash bank fits a u16");
        *self = Self::Reading { id, len };
        Record::Info {
            seed,
            len,
            checksum: fingerprint(tail),
        }
    }

    #[inline(never)]
    pub(super) fn handle<'a>(
        &mut self,
        id: u32,
        record: Record<'_>,
        tail: &'a mut [u8],
        import: &mut Import,
    ) -> Record<'a> {
        use Record as R;
        if record == R::Poll {
            return match *import {
                Import::Finished(n, result) if n == id => {
                    result.map_or_else(R::Error, |()| R::Done)
                }
                Import::Request(n) | Import::Saving(n) if n == id => R::Pending,
                _ => R::Error(Failure::Stale),
            };
        }
        if import.busy() {
            return R::Error(Failure::Busy);
        }
        match (*self, record) {
            (Self::Reading { id: n, len }, R::Get(offset)) if n == id && offset < len => {
                let start = usize::from(offset);
                R::Data {
                    offset,
                    bytes: &tail[start..start.saturating_add(CHUNK).min(usize::from(len))],
                }
            }
            (Self::Reading { id: n, .. }, R::Put { len, checksum }) if n == id => {
                if usize::from(len) > tail.len() {
                    return R::Error(Failure::Invalid);
                }
                *self = Self::Writing {
                    id,
                    len,
                    checksum,
                    next: 0,
                };
                R::Ack(0)
            }
            (
                Self::Writing {
                    id: n,
                    len,
                    next,
                    checksum,
                },
                R::Data { offset, bytes },
            ) if n == id => {
                let end = usize::from(next).saturating_add(bytes.len());
                if next != offset || bytes.is_empty() || end > usize::from(len) {
                    return R::Error(Failure::Invalid);
                }
                tail[usize::from(next)..end].copy_from_slice(bytes);
                let next = u16::try_from(end).expect("bounded by declared length");
                *self = Self::Writing {
                    id,
                    len,
                    checksum,
                    next,
                };
                R::Ack(next)
            }
            (
                Self::Writing {
                    id: n,
                    len,
                    next,
                    checksum,
                },
                R::Commit,
            ) if n == id => {
                if len != next || checksum != fingerprint(&tail[..usize::from(len)]) {
                    return R::Error(Failure::Invalid);
                }
                let Some((_, steps)) =
                    wavegraph_patterns::bank::read_song(&tail[..usize::from(len)])
                else {
                    return R::Error(Failure::Invalid);
                };
                if super::index_bars(steps, None).is_none() {
                    return R::Error(Failure::Invalid);
                }
                *self = Self::Ready { id, len };
                *import = Import::Request(id);
                R::Pending
            }
            _ => R::Error(Failure::Stale),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_and_bad_uploads_never_request_flash() {
        let mut tail = [0; 96];
        let mut import = Import::Idle;
        let mut t = Transfer::Idle;
        let open = t.open(1, 123, &[]);
        assert!(matches!(open, Record::Info { len: 0, .. }));
        let too_long = Record::Put {
            len: 97,
            checksum: 0,
        };
        assert_eq!(
            t.handle(1, too_long, &mut tail, &mut import),
            Record::Error(Failure::Invalid)
        );
        assert!(!import.busy());
        let bytes = b"\x10\x02\x01\x00\x81\x24\x60";
        let put = Record::Put {
            len: 7,
            checksum: fingerprint(bytes),
        };
        assert_eq!(t.handle(1, put, &mut tail, &mut import), Record::Ack(0));
        assert_eq!(
            t.handle(
                1,
                Record::Data {
                    offset: 0,
                    bytes: &bytes[..3]
                },
                &mut tail,
                &mut import
            ),
            Record::Ack(3)
        );
        assert_eq!(
            t.handle(1, Record::Commit, &mut tail, &mut import),
            Record::Error(Failure::Invalid)
        );
        t.open(2, 123, &[]);
        assert_eq!(
            t.handle(
                1,
                Record::Data {
                    offset: 3,
                    bytes: &bytes[3..]
                },
                &mut tail,
                &mut import
            ),
            Record::Error(Failure::Stale)
        );
        assert!(!import.busy());
        assert_eq!(t.handle(2, put, &mut tail, &mut import), Record::Ack(0));
        t.handle(2, Record::Data { offset: 0, bytes }, &mut tail, &mut import);
        tail[0] ^= 1;
        assert_eq!(
            t.handle(2, Record::Commit, &mut tail, &mut import),
            Record::Error(Failure::Invalid)
        );
        tail[0] ^= 1;
        assert_eq!(
            t.handle(2, Record::Commit, &mut tail, &mut import),
            Record::Pending
        );
        assert!(matches!(import, Import::Request(2)));
        assert!(matches!(t, Transfer::Ready { id: 2, len: 7 }));
        import = Import::Saving(2);
        assert_eq!(
            t.handle(2, Record::Poll, &mut tail, &mut import),
            Record::Pending
        );
        import = Import::Finished(2, Ok(()));
        assert_eq!(
            t.handle(2, Record::Poll, &mut tail, &mut import),
            Record::Done
        );
    }
    #[test]
    fn native_validation_precedes_commit_even_with_a_matching_checksum() {
        let mut tail = [0xff; 64];
        let mut t = Transfer::Idle;
        let mut import = Import::Idle;
        t.open(1, 0, &[]);
        t.handle(
            1,
            Record::Put {
                len: 2,
                checksum: fingerprint(&[0, 0]),
            },
            &mut tail,
            &mut import,
        );
        t.handle(
            1,
            Record::Data {
                offset: 0,
                bytes: &[0, 0],
            },
            &mut tail,
            &mut import,
        );
        assert_eq!(
            t.handle(1, Record::Commit, &mut tail, &mut import),
            Record::Error(Failure::Invalid)
        );
        assert!(!import.busy());
    }
}
