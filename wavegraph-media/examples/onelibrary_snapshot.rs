//! Write a portable OneLibrary catalog to stdout for an allocator-equipped device.
use cap_std::{ambient_authority, fs::Dir};
use std::{
    env,
    io::{self, Write},
};
use wavegraph_media::onelibrary::read_export;
fn main() -> io::Result<()> {
    let volume = env::args_os().nth(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected an exported volume directory",
        )
    })?;
    let root = Dir::open_ambient_dir(volume, ambient_authority())?;
    let key = env::var("WAVEGRAPH_ONELIBRARY_KEY").ok();
    let catalog = read_export(&root, key.as_deref())?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "volume has no OneLibrary database")
    })?;
    let snapshot = catalog.to_snapshot().map_err(io::Error::other)?;
    io::stdout().lock().write_all(&snapshot)
}
