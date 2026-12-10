//! Print the predominant Camelot key of each MP3, or `-` for an unknown key.
use core::num::NonZeroUsize;
use std::{env, io, path::Path, process::ExitCode, thread};
use wavegraph_media::{
    CHUNK_FRAMES, Load,
    cursor::PcmStep,
    key::{Key, KeyDetector},
};

fn detect(path: &Path) -> io::Result<Option<Key>> {
    let reader = thread::current();
    let load = Load::open_with_notify(path, move || reader.unpark())?;
    let mut cursor = load.clip().cursor();
    let mut key = KeyDetector::default();
    const PAGE: NonZeroUsize = NonZeroUsize::new(CHUNK_FRAMES).expect("nonempty page");
    loop {
        match cursor
            .step(&mut key, PAGE)
            .unwrap_or_else(|never| match never {})
        {
            PcmStep::Ready(_) => (),
            PcmStep::Pending => thread::park(),
            PcmStep::End => break,
        }
    }
    if let Some(error) = load.error() {
        return Err(io::Error::other(error));
    }
    Ok(key.estimate())
}

fn main() -> ExitCode {
    let mut result = ExitCode::SUCCESS;
    let mut paths = env::args_os().skip(1).peekable();
    if paths.peek().is_none() {
        eprintln!("usage: detect_key TRACK.mp3 ...");
        return ExitCode::FAILURE;
    }
    for name in paths {
        let path = Path::new(&name);
        match detect(path) {
            Ok(key) => println!("{}\t{}", key.map_or("-", Key::camelot), path.display()),
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                result = ExitCode::FAILURE;
            }
        }
    }
    result
}
