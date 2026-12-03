//! Run WaveGraph text patches on the desktop.
#![forbid(unsafe_code)]

extern crate alloc;

#[cfg(target_os = "macos")]
mod audio;
mod effects;
mod engine;
#[cfg(unix)]
mod host;
mod nodes;
#[cfg(unix)]
mod rpc;
mod sequencer;
mod voices;

use clap::Parser;
use std::{fs, io, path::PathBuf, process::ExitCode};

/// Play a WaveGraph text patch. With no file, play the included 3389 rack.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Patch source (.wg).
    patch: Option<PathBuf>,
    /// Clock tempo in beats per minute.
    #[arg(long, default_value_t = 122, value_parser = clap::value_parser!(u16).range(30..=300))]
    tempo: u16,
    /// Listen for wr clients on this Unix socket.
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Run the DSP at playback speed with a clocked null output.
    #[arg(long)]
    headless: bool,
    /// Compile the graph and bind all native processors, then exit.
    #[arg(long, conflicts_with_all = ["headless", "socket"])]
    check: bool,
    /// List CoreAudio output devices, then exit.
    #[arg(long, conflicts_with_all = ["patch", "headless", "check", "socket"])]
    list_outputs: bool,
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("wavegraph: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> io::Result<()> {
    if args.list_outputs {
        #[cfg(target_os = "macos")]
        return audio::devices();
        #[cfg(not(target_os = "macos"))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "CoreAudio requires macOS",
        ));
    }

    let path = args.patch.as_deref();
    let label = path.map_or_else(|| "3389.wg".into(), |p| p.display().to_string());
    let file_error = |e: io::Error| io::Error::new(e.kind(), format!("{label}: {e}"));
    let source = match path {
        Some(path) => fs::read_to_string(path).map_err(file_error)?,
        None => include_str!("../patches/3389.wg").into(),
    };
    let patch = engine::compile(&source).map_err(file_error)?;
    if args.check {
        return engine::with_renderer(patch, args.tempo, |_, graph| {
            println!(
                "{label}: {} native nodes, stereo buses {:?}",
                graph.nodes.len(),
                graph.outputs
            );
            Ok(())
        })
        .map_err(file_error);
    }

    #[cfg(unix)]
    {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(host::run(
                patch,
                args.tempo,
                args.headless,
                args.socket.as_deref(),
            ))
    }
    #[cfg(not(unix))]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "live playback requires a Unix host",
    ))
}
