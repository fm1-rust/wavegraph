//! Transfer boundaries, canonical wire values, and failure handling.
extern crate alloc;
use alloc::{sync::Arc, task::Wake};
use core::{
    future::{Future, poll_fn},
    pin::pin,
    sync::atomic::{AtomicUsize, Ordering},
    task::{Context, Poll, Waker},
};
use std::io::Read;
use wavegraph_rbox::anlz::{self, Error, Event, Section};

#[derive(Default)]
struct Wakes(AtomicUsize);
impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

fn run<F: Future>(future: F) -> F::Output {
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(wakes.clone());
    let mut f = pin!(future);
    loop {
        let before = wakes.0.load(Ordering::Relaxed);
        match f.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(result) => return result,
            Poll::Pending => assert!(wakes.0.load(Ordering::Relaxed) > before),
        }
    }
}

async fn suspend() {
    let mut first = true;
    poll_fn(|cx| {
        if core::mem::take(&mut first) {
            cx.waker().wake_by_ref();
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
}

fn encode(size: usize) -> Vec<u8> {
    let paths = [0, b'/', 0xd8, 0x3c, 0xdf, 0xb5];
    let beats = [
        anlz::beat_bytes(4, 12_800, 25),
        anlz::beat_bytes(1, 12_740, 496),
    ];
    let columns: Vec<_> = (0..=255u8).cycle().take(1031).collect();
    let mut payload = [
        paths.as_slice(),
        beats.as_flattened(),
        &[0x42, 0x3f],
        &columns,
        &[9, 8, 7],
        &[],
    ];
    let plan = [
        Section::Path(3),
        Section::beats(2),
        Section::Preview(2),
        Section::Detail(1031),
        Section::Other {
            tag: *b"TEST",
            header_extra: 1,
            bytes: 3,
        },
        Section::other(*b"ZERO", 0),
    ];
    let mut bytes = Vec::new();
    run(anlz::write(
        &mut vec![0; size],
        &plan,
        async |i, dst| {
            suspend().await;
            let n = dst.len().min(5);
            payload[i].read(&mut dst[..n])
        },
        async |data| {
            suspend().await;
            assert!(data.len() <= size);
            let n = data.len().min(17);
            bytes.extend_from_slice(&data[..n]);
            Ok(n)
        },
    ))
    .expect("write");
    bytes
}

#[test]
fn every_field_can_cross_a_refill_or_short_write() {
    let reference = encode(512);
    assert_eq!(&reference[..12], b"PMAI\0\0\0\x1c\0\0\x04\xac");
    // Ground the tag bytes independently of the reader.
    assert_eq!(
        &reference[28..52],
        b"PPTH\0\0\0\x10\0\0\0\x18\0\0\0\x08\0/\xd8\x3c\xdf\xb5\0\0"
    );
    assert_eq!(
        &reference[52..76],
        b"PQTZ\0\0\0\x18\0\0\0\x28\0\0\0\0\0\x08\0\0\0\0\0\x02"
    );
    for size in [1, 2, 3, 7, 8, 11, 17, 511, 512, 513] {
        assert_eq!(encode(size), reference);
        let mut file = reference.as_slice();
        let (mut path, mut grid, mut preview, mut detail, mut other) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut empty = 0;
        run(anlz::read(
            &mut vec![0; size],
            async |dst| {
                suspend().await;
                file.read(dst)
            },
            |event| match event {
                Event::PathUnit(u) => path.push(u),
                Event::BeatGrid { flags, count } => assert_eq!((flags, count), (0x0008_0000, 2)),
                Event::Beat {
                    beat_in_bar,
                    tempo_centi_bpm,
                    time_ms,
                } => grid.push((beat_in_bar, tempo_centi_bpm, time_ms)),
                Event::Preview(p) => preview.extend_from_slice(p),
                Event::Detail(p) => detail.extend_from_slice(p),
                Event::Other {
                    tag,
                    offset,
                    total: 3,
                    header_extra: 1,
                    data,
                } if tag == *b"TEST" => {
                    assert_eq!(offset as usize, other.len());
                    other.extend_from_slice(data);
                }
                Event::Other { tag, total: 0, .. } if tag == *b"ZERO" => empty += 1,
                _ => unreachable!("unexpected event"),
            },
        ))
        .expect("read");
        assert_eq!(path, [47, 0xd83c, 0xdfb5, 0]);
        assert_eq!(grid, [(4, 12800, 25), (1, 12740, 496)]);
        assert_eq!(preview, [0x42, 0x3f]);
        assert!(detail.into_iter().eq((0..=255u8).cycle().take(1031)));
        assert_eq!((other.as_slice(), empty), (&[9, 8, 7][..], 1));
    }
}

fn parse(mut data: &[u8]) -> Result<(), Error<()>> {
    run(anlz::read(
        &mut [0; 19],
        async |dst| Ok(data.read(dst).expect("slice read")),
        |_| {},
    ))
}

#[test]
fn rejects_truncated_fields_and_conflicting_extents() {
    let valid = encode(512);
    for n in 0..valid.len() {
        assert!(parse(&valid[..n]).is_err(), "prefix {n}");
    }
    for (offset, value) in [
        (4, 11u32),
        (8, 20),
        (36, u32::MAX),
        (32, 13),
        (40, 7),
        (72, u32::MAX),
    ] {
        let mut bad = valid.clone();
        bad[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        assert_eq!(parse(&bad), Err(Error::InvalidLength), "offset {offset}");
    }
    let mut bad_path = valid.clone();
    bad_path[51] = 1;
    assert_eq!(parse(&bad_path), Err(Error::InvalidPath));
    let mut padded = valid;
    padded.extend_from_slice(b"trailing sector padding");
    assert_eq!(parse(&padded), Ok(()));
}

#[test]
fn failures_propagate_without_spinning_or_trusting_counts() {
    assert_eq!(
        run(anlz::read(&mut [], async |_| Ok::<_, ()>(0), |_| {})),
        Err(Error::InvalidBuffer)
    );
    assert_eq!(
        run(anlz::read(&mut [0; 1], async |_| Ok::<_, ()>(2), |_| {})),
        Err(Error::InvalidBuffer)
    );
    assert_eq!(
        run(anlz::read(&mut [0; 1], async |_| Err(9), |_| {})),
        Err(Error::Read(9))
    );
    for section in [
        Section::Path(u32::MAX),
        Section::beats(u32::MAX),
        Section::other(*b"PMAI", 0),
    ] {
        assert_eq!(
            run(anlz::write(
                &mut [0; 4],
                &[section],
                async |_, _| unreachable!("invalid plan touched its source"),
                async |_| Ok::<_, ()>(0)
            )),
            Err(Error::InvalidLength)
        );
    }
    assert_eq!(
        run(anlz::write(
            &mut [0; 4],
            &[],
            async |_, _| Ok::<_, ()>(0),
            async |_| Ok(0)
        )),
        Err(Error::WriteZero)
    );
    assert_eq!(
        run(anlz::write(
            &mut [0; 4],
            &[],
            async |_, _| Ok(0),
            async |_| Err(7)
        )),
        Err(Error::Write(7))
    );
    assert_eq!(
        run(anlz::write(
            &mut [0; 128],
            &[Section::beats(1)],
            async |_, _| Ok::<_, ()>(0),
            async |s| Ok(s.len())
        )),
        Err(Error::UnexpectedEof)
    );
    assert_eq!(
        run(anlz::write(
            &mut [0; 128],
            &[Section::Path(1)],
            async |_, dst| {
                dst.fill(0);
                Ok::<_, ()>(dst.len())
            },
            async |s| Ok(s.len())
        )),
        Err(Error::InvalidPath)
    );
}

#[cfg(feature = "std")]
#[test]
fn blocking_adapters_accept_normal_files() -> std::io::Result<()> {
    let dir = std::env::temp_dir();
    let name = dir.join(format!(
        "wavegraph-rbox-{}-roundtrip.dat",
        std::process::id()
    ));
    let mut source = &[0xe1, 0xa3][..];
    let mut out = std::fs::File::create_new(&name)?;
    let test = (|| {
        anlz::write_to(&mut out, &[Section::Preview(2)], |_, dst| source.read(dst))?;
        drop(out);
        let mut seen = Vec::new();
        anlz::read_from(std::fs::File::open(&name)?, |e| {
            if let Event::Preview(run) = e {
                seen.extend_from_slice(run)
            }
        })?;
        assert_eq!(seen, [0xe1, 0xa3]);
        Ok(())
    })();
    std::fs::remove_file(name)?;
    test
}
