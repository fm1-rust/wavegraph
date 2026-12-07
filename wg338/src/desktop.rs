//! Register a standalone Linux binary with the user's application launcher.
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const ENTRY: &str = include_str!("../assets/icon/org.wavegraph.wg338.desktop");

pub(super) fn install() -> io::Result<()> {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|home| home.is_absolute())
                .map(|home| home.join(".local/share"))
        })
        .ok_or_else(|| io::Error::other("set XDG_DATA_HOME or HOME to install the launcher"))?;
    let exec = exec_value(&env::current_exe()?)?;
    // GLib checks the command exists before expanding %% in its arguments.
    let entry = ENTRY.replace("Exec=wg338\n", &format!("Exec=env {exec}\n"));
    write_asset(
        &data.join("icons/hicolor/scalable/apps/org.wavegraph.wg338.svg"),
        include_bytes!("../assets/icon/wg338.svg"),
    )?;
    let launcher = data.join("applications/org.wavegraph.wg338.desktop");
    write_asset(&launcher, entry.as_bytes())?;
    println!("Installed {}", launcher.display());
    Ok(())
}

// The desktop entry reader unescapes string values before parsing Exec arguments.
fn exec_value(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::other("the launcher requires a UTF-8 executable path"))?;
    if path.contains('=') || path.chars().any(char::is_control) {
        return Err(io::Error::other(
            "the executable path cannot be used in a desktop entry",
        ));
    }
    let mut quoted = String::from("\"");
    for ch in path.chars() {
        match ch {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                quoted.push_str(r"\\");
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

fn write_asset(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("asset directory"))?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temporary)?;
    let result = file
        .write_all(bytes)
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
