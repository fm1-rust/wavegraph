//! UTF-8 paths carried by a rekordbox export.
use core::fmt;

/// A validated slash-separated path relative to a media root.
/// This is a catalog name. Opening it requires a storage handle.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ExportPath<'a>(&'a str);

impl<'a> ExportPath<'a> {
    /// Read a device path. A single leading slash denotes the device root.
    /// # Errors
    /// Rejects traversal, platform prefixes, special device names and ambiguous components.
    pub fn parse(path: &'a str) -> Result<Self, InvalidExportPath> {
        let relative = path.strip_prefix('/').unwrap_or(path);
        if relative.len() > 4096 || !relative.split('/').all(normal) {
            return Err(InvalidExportPath);
        }
        Ok(Self(relative))
    }

    /// Relative UTF-8 name suitable for comparison with an indexed recording.
    #[must_use]
    pub const fn as_str(self) -> &'a str {
        self.0
    }
}

fn normal(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        || part.chars().any(char::is_control)
    {
        return false;
    }
    let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        return false;
    }
    let Some(prefix) = stem.get(..3) else {
        return true;
    };
    !(["COM", "LPT"]
        .iter()
        .any(|name| prefix.eq_ignore_ascii_case(name))
        && matches!(
            &stem[3..],
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        ))
}

/// An export supplied a filename which cannot be represented safely across hosts.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct InvalidExportPath;
impl fmt::Display for InvalidExportPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid device-relative path")
    }
}
impl core::error::Error for InvalidExportPath {}
