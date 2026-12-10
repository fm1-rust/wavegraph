//! Round-trip a beat grid and a 1,024-column waveform on an FM-1 storage task.
//! The fixed array stands in for a file. Replace its two callbacks with SD I/O.
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]
#![allow(missing_docs, reason = "RTICX generates public task types.")]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
#[fm1_rticx::app(dispatchers = [SOFT0])]
mod app {
    use core::{
        convert::Infallible,
        sync::atomic::{AtomicU32, Ordering},
    };
    use fm1_rticx::rticx::asynchronous::yield_now::yield_now;
    use wavegraph_rbox::anlz::{self, Event, Section};
    static VERIFIED: AtomicU32 = AtomicU32::new(0);

    #[shared]
    struct Shared {}
    #[init]
    fn init() -> (Shared, TaskInits) {
        (Shared {}, TaskInits {})
    }
    #[post_init]
    fn start() {
        Storage::spawn(()).expect("one storage task");
    }

    #[async_task(priority = 1, init = generated)]
    struct Storage;
    impl RticAsyncTask for Storage {
        type SpawnInput = ();
        async fn exec(&mut self, (): ()) {
            let mut sector = [0; 512];
            let mut file = [0; 1116];
            let beats = [
                anlz::beat_bytes(1, 12_800, 25),
                anlz::beat_bytes(2, 12_800, 494),
            ];
            let mut grid = beats.as_flattened();
            let mut written = 0usize;
            anlz::write(
                &mut sector,
                &[Section::beats(2), Section::Detail(1024)],
                async |i, dst| {
                    if i == 0 {
                        let n = dst.len().min(grid.len());
                        let (head, tail) = grid.split_at(n);
                        dst[..n].copy_from_slice(head);
                        grid = tail;
                        Ok(n)
                    } else {
                        dst.fill(0x37);
                        Ok(dst.len())
                    }
                },
                async |src| {
                    yield_now().await;
                    let end = written.saturating_add(src.len());
                    file[written..end].copy_from_slice(src);
                    written = end;
                    Ok::<_, Infallible>(src.len())
                },
            )
            .await
            .expect("write ANLZ");
            let mut input = &file[..written];
            let mut timestamps = [0; 2];
            let mut nbeats = 0usize;
            let mut columns = 0usize;
            anlz::read(
                &mut sector,
                async |dst| {
                    yield_now().await;
                    let n = dst.len().min(input.len());
                    let (head, tail) = input.split_at(n);
                    dst[..n].copy_from_slice(head);
                    input = tail;
                    Ok::<_, Infallible>(n)
                },
                |event| match event {
                    Event::Beat { time_ms, .. } => {
                        timestamps[nbeats] = time_ms;
                        nbeats = nbeats.saturating_add(1);
                    }
                    Event::Detail(run) => {
                        assert!(run.iter().all(|&column| column == 0x37));
                        columns = columns.saturating_add(run.len());
                    }
                    _ => (),
                },
            )
            .await
            .expect("read ANLZ");
            assert_eq!((nbeats, timestamps, columns), (2, [25, 494], 1024));
            core::hint::black_box(&VERIFIED).store(u32::from_be_bytes(*b"ANLZ"), Ordering::Release);
        }
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fm1_rticx::bsp::enter_download_mode()
}
