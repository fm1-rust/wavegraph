//! Read a stable SQLCipher export without giving SQLite an ambient path into the library.
use super::{MAX_INDEX_BYTES, MAX_ROWS, OneLibrary, Playlist, Recording};
use crate::source::{in_directory, open_regular};
use alloc::collections::BTreeMap;
use cap_std::fs::Dir;
use core::time::Duration;
use rusqlite::{
    Connection, OpenFlags,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
};
use std::{
    fs::{File, Metadata},
    io::{self, Read},
    path::Path,
    time::{Instant, SystemTime},
};
const DB: &str = "exportLibrary.db";
const WAL: &str = "exportLibrary.db-wal";
const JOURNAL: &str = "exportLibrary.db-journal";
const MAX_DB: u64 = 512 * 1024 * 1024;

fn optional(dir: &Dir, leaf: &str) -> io::Result<Option<File>> {
    match open_regular(dir, leaf.as_ref()) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
fn stamp(meta: &Metadata) -> io::Result<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt as _;
    Ok(Stamp {
        modified: meta.modified()?,
        len: meta.len(),
        #[cfg(unix)]
        identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
    })
}

fn file_stamp(file: Option<&File>) -> io::Result<Option<Stamp>> {
    file.map(|f| stamp(&f.metadata()?)).transpose()
}
fn snapshot(dir: &Dir, temp: &Path, mut main: File) -> io::Result<()> {
    let mut wal = optional(dir, WAL)?;
    let before = [file_stamp(Some(&main))?, file_stamp(wal.as_ref())?];
    let len = before
        .iter()
        .flatten()
        .try_fold(0u64, |sum, s| sum.checked_add(s.len))
        .filter(|&n| n <= MAX_DB);
    if len.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "device database exceeds snapshot limit",
        ));
    }
    let no_journal = || -> io::Result<bool> {
        Ok(file_stamp(optional(dir, JOURNAL)?.as_ref())?.is_none_or(|s| s.len == 0))
    };
    if !no_journal()? {
        return Err(io::Error::other(
            "device database has an active rollback journal",
        ));
    }
    for (name, file, stat) in [
        (DB, Some(&mut main), before[0].as_ref()),
        (WAL, wal.as_mut(), before[1].as_ref()),
    ] {
        if let (Some(file), Some(stat)) = (file, stat) {
            let mut dest = File::create_new(temp.join(name))?;
            if io::copy(&mut file.take(stat.len.saturating_add(1)), &mut dest)? != stat.len {
                return Err(io::Error::other("device database changed while copying"));
            }
        }
    }
    if [
        file_stamp(optional(dir, DB)?.as_ref())?,
        file_stamp(optional(dir, WAL)?.as_ref())?,
    ] != before
        || !no_journal()?
    {
        return Err(io::Error::other("device database changed while copying"));
    }
    Ok(())
}

/// Read PIONEER/rekordbox/exportLibrary.db from an explicitly opened volume.
/// Pass the device database passphrase for encrypted exports. A plaintext export
/// accepts None. SQLite and its WAL run in a private temporary directory.
/// Returns None if this volume has no OneLibrary database.
/// # Errors
/// Reports an unreadable or changing export, wrong key, unsupported schema or invalid catalog.
pub fn read_export(root: &Dir, passphrase: Option<&str>) -> io::Result<Option<OneLibrary>> {
    let result = in_directory(root, Path::new("PIONEER/rekordbox"), |dir| {
        let Some(main) = optional(dir, DB)? else {
            return Ok(None);
        };
        let tmp = tempfile::tempdir()?;
        snapshot(dir, tmp.path(), main)?;
        let path = tmp.path().join(DB);
        let mut header = [0; 16];
        File::open(&path)?.read_exact(&mut header)?;
        let key = if &header == b"SQLite format 3\0" {
            None
        } else {
            Some(passphrase.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "encrypted OneLibrary requires a database passphrase",
                )
            })?)
        };
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(io::Error::other)?;
        if let Some(key) = key {
            conn.pragma_update(None, "key", key)
                .map_err(io::Error::other)?;
        }
        read_tables(&conn).map(Some)
    });
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other,
    }
}

fn read_tables(db: &Connection) -> io::Result<OneLibrary> {
    let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")
        .map_err(invalid)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024)
        .map_err(invalid)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
        .map_err(invalid)?;
    // Views and virtual tables from untrusted media must not become executable schema.
    let ordinary = |name: &str| -> io::Result<bool> {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_list WHERE schema='main' AND name=?1 AND type='table')",
            [name],
            |r| r.get(0),
        ).map_err(invalid)
    };
    for name in ["content", "artist", "album", "playlist", "playlist_content"] {
        if !ordinary(name)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing OneLibrary table",
            ));
        }
    }
    let has_keys = ordinary("key")?
        && db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('content') WHERE name='key_id')
            AND (SELECT count(*) FROM pragma_table_info('key') WHERE name IN ('key_id','name'))=2",
                [],
                |r| r.get::<_, bool>(0),
            )
            .map_err(invalid)?;
    let start = Instant::now();
    db.progress_handler(
        10_000,
        Some(move || start.elapsed() > Duration::from_secs(30)),
    )
    .map_err(invalid)?;
    db.authorizer(Some(|action: AuthContext<'_>| {
        if action.accessor.is_none()
            && matches!(
                action.action,
                AuthAction::Select
                    | AuthAction::Read {
                        table_name: "content"
                            | "artist"
                            | "album"
                            | "key"
                            | "playlist"
                            | "playlist_content",
                        ..
                    }
            )
        {
            Authorization::Allow
        } else {
            Authorization::Deny
        }
    }))
    .map_err(invalid)?;

    let mut text_budget = MAX_INDEX_BYTES;
    let mut tracks = Vec::new();
    let key_name = if has_keys {
        "(SELECT k.name FROM \"key\" AS k WHERE k.key_id=c.key_id)"
    } else {
        "NULL"
    };
    let mut query = db
        .prepare(&format!(
            "SELECT c.content_id,c.path,c.title,a.name,b.name,c.bpmx100,c.analysisDataFilePath,{key_name}
        FROM content AS c LEFT JOIN artist AS a ON a.artist_id=c.artist_id_artist
        LEFT JOIN album AS b ON b.album_id=c.album_id ORDER BY c.content_id"
        ))
        .map_err(invalid)?;
    let mut rows = query.query([]).map_err(invalid)?;
    while let Some(row) = rows.next().map_err(invalid)? {
        if tracks.len() >= MAX_ROWS {
            return Err(limit());
        }
        let string = |i| -> io::Result<String> {
            Ok(row
                .get::<_, Option<String>>(i)
                .map_err(invalid)?
                .unwrap_or_default())
        };
        let analysis = row
            .get::<_, Option<String>>(6)
            .map_err(invalid)?
            .filter(|p| !p.is_empty());
        let track = Recording {
            id: row.get(0).map_err(invalid)?,
            path: string(1)?,
            title: string(2)?,
            artist: string(3)?,
            album: string(4)?,
            bpm_centi: row
                .get::<_, Option<i64>>(5)
                .ok()
                .flatten()
                .and_then(|v| v.try_into().ok()),
            key_name: row.get(7).map_err(invalid)?,
            analysis_path: analysis,
        };
        for n in [
            track.path.len(),
            track.title.len(),
            track.artist.len(),
            track.album.len(),
            track.key_name.as_ref().map_or(0, String::len),
            track.analysis_path.as_ref().map_or(0, String::len),
        ] {
            text_budget = text_budget.checked_sub(n).ok_or_else(limit)?;
        }
        tracks.push(track);
    }
    let mut playlists = BTreeMap::new();
    let mut query = db
        .prepare("SELECT playlist_id,playlist_id_parent,sequenceNo,name,attribute FROM playlist")
        .map_err(invalid)?;
    let mut rows = query.query([]).map_err(invalid)?;
    while let Some(r) = rows.next().map_err(invalid)? {
        if playlists.len() >= MAX_ROWS {
            return Err(limit());
        }
        let p = Playlist {
            id: r.get(0).map_err(invalid)?,
            parent: r.get(1).map_err(invalid)?,
            sequence: r.get(2).map_err(invalid)?,
            name: r.get(3).map_err(invalid)?,
            attribute: r.get(4).map_err(invalid)?,
            tracks: Vec::new(),
        };
        text_budget = text_budget.checked_sub(p.name.len()).ok_or_else(limit)?;
        if playlists.insert(p.id, p).is_some() {
            return Err(invalid_catalog());
        }
    }
    let mut remaining = MAX_ROWS;
    let mut query = db
        .prepare(
            "SELECT playlist_id,content_id FROM playlist_content ORDER BY playlist_id,sequenceNo",
        )
        .map_err(invalid)?;
    let mut rows = query.query([]).map_err(invalid)?;
    while let Some(r) = rows.next().map_err(invalid)? {
        remaining = remaining.checked_sub(1).ok_or_else(limit)?;
        playlists
            .get_mut(&r.get::<_, i64>(0).map_err(invalid)?)
            .ok_or_else(invalid_catalog)?
            .tracks
            .push(r.get(1).map_err(invalid)?);
    }
    OneLibrary::from_rows(tracks, playlists.into_values().collect()).map_err(|_| invalid_catalog())
}
fn limit() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "OneLibrary catalog exceeds import limit",
    )
}
fn invalid_catalog() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, super::InvalidCatalog)
}
