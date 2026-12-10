use super::{Error, Event, Section, read, write};
use core::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use std::io::{self, Read, Write};

/// Read events from an open file or another blocking reader on the current thread.
///
/// # Errors
///
/// Returns I/O errors, unexpected EOF, or invalid ANLZ data.
pub fn read_from(mut input: impl Read, visit: impl FnMut(Event<'_>)) -> io::Result<()> {
    let mut buffer = [0; 4096];
    blocking(read(
        &mut buffer,
        async |dst| retry(|| input.read(dst)),
        visit,
    ))
}

/// Write a new file to any blocking writer. The source callback supplies the
/// encoded payload for each section by index, as in [`write()`].
///
/// ```no_run
/// use std::{fs::File, io::{self, Read}};
/// use wavegraph_rbox::anlz::{self, Event, Section};
///
/// # fn main() -> io::Result<()> {
/// let beat = anlz::beat_bytes(1, 12_800, 25);
/// let mut payload = beat.as_slice();
/// let file = File::create("grid.dat")?;
/// anlz::write_to(file, &[Section::beats(1)], |_, dst| payload.read(dst))?;
/// anlz::read_from(File::open("grid.dat")?, |event| {
///     if let Event::Beat { time_ms, .. } = event {
///         assert_eq!(time_ms, 25);
///     }
/// })
/// # }
/// ```
///
/// # Errors
///
/// Returns source, format, or destination errors, including flush errors.
pub fn write_to(
    mut output: impl Write,
    sections: &[Section],
    mut source: impl FnMut(usize, &mut [u8]) -> io::Result<usize>,
) -> io::Result<()> {
    let mut buffer = [0; 4096];
    blocking(write(
        &mut buffer,
        sections,
        async |i, dst| retry(|| source(i, dst)),
        async |part| retry(|| output.write(part)),
    ))?;
    output.flush()
}

fn retry(mut f: impl FnMut() -> io::Result<usize>) -> io::Result<usize> {
    loop {
        match f() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

fn blocking(future: impl Future<Output = Result<(), Error<io::Error>>>) -> io::Result<()> {
    // Only used with synchronous callbacks. Every await completes on this poll.
    let Poll::Ready(result) = pin!(future).poll(&mut Context::from_waker(Waker::noop())) else {
        unreachable!("blocking I/O callbacks never suspend")
    };
    result.map_err(|e| match e {
        Error::Read(e) | Error::Write(e) => e,
        Error::UnexpectedEof => io::ErrorKind::UnexpectedEof.into(),
        Error::WriteZero => io::ErrorKind::WriteZero.into(),
        other => io::Error::new(io::ErrorKind::InvalidData, other),
    })
}
