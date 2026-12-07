//! Play the first WG-338 rack with the published WaveGraph host.
#![forbid(unsafe_code)]

use std::{env, io};
use wavegraph::{Host, OutputMode, RACK_3389};

const HELP: &str = "WG-338 factory rack
  wg338 --play      Play two 303s, an 808 and a 909 at 122 BPM. Press Enter to stop.
  wg338 --patch     Write the editable WaveGraph patch to standard output.
  wg338 --version   Print the installed version.";

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next().unwrap_or_else(|| "--help".into());
    if args.next().is_some() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, HELP));
    }
    match command.to_str() {
        Some("--play") => {
            let host = Host::start(RACK_3389, 122, OutputMode::Device)?;
            eprintln!("Playing WG-338 at 122 BPM. Press Enter to stop.");
            io::stdin().read_line(&mut String::new())?;
            host.shutdown()?;
        }
        Some("--patch") => print!("{RACK_3389}"),
        Some("--version" | "-V") => println!("WG-338 {}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => println!("{HELP}"),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, HELP)),
    }
    Ok(())
}
