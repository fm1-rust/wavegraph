//! Mounted storage, sidecar ownership and device catalog interoperability.
use core::{cell::Cell, convert::Infallible, num::NonZeroU64};
use wavegraph_media::{ExportPath, Library, Storage};

#[test]
fn card_selection_uses_only_the_current_mount() {
    struct Card<'a> {
        sectors: &'a [(&'a str, u32)],
        opens: &'a Cell<u32>,
    }
    impl Storage for Card<'_> {
        type Entry<'a>
            = (&'a str, u32)
        where
            Self: 'a;
        type Metadata<'a>
            = &'a str
        where
            Self: 'a;
        type Source = u32;
        type Error = Infallible;
        fn entry(&self, index: u32) -> Result<Option<(&str, u32)>, Infallible> {
            Ok(self.sectors.get(index as usize).copied())
        }
        fn metadata(&self, index: u32) -> Result<Option<&str>, Infallible> {
            Ok(self.entry(index)?.map(|(name, _)| name))
        }
        fn source(&self, index: u32) -> Result<Option<u32>, Infallible> {
            self.opens.set(self.opens.get().saturating_add(1));
            Ok(self.entry(index)?.map(|(_, s)| s))
        }
    }
    let gen1 = NonZeroU64::MIN;
    let gen2 = gen1.checked_add(1).expect("second mount");
    let opens = Cell::new(0);
    let lib = Library::mount(
        Card {
            sectors: &[("Intro", 720)],
            opens: &opens,
        },
        gen2,
    );
    assert_eq!(lib.metadata(0), Ok(Some("Intro")));
    assert_eq!(lib.entry(1), Ok(None));
    assert_eq!(lib.select(gen1, 0), Ok(None));
    assert_eq!(opens.get(), 0);
    assert_eq!(lib.select(gen2, 0), Ok(Some(720)));
}

#[test]
fn device_paths_preserve_unicode_and_reject_ambiguous_components() {
    assert_eq!(
        ExportPath::parse("/Contents/雪/sét.aif")
            .expect("UTF-8 path")
            .as_str(),
        "Contents/雪/sét.aif"
    );
    for path in [
        "/",
        "../outside",
        "//server/share",
        "dir//file",
        "C:/music",
        "a\\b",
        "Contents/../song",
        "./file",
        "x:stream",
        "COM1.wav",
        "a/NUL",
        "a.\u{20}",
        "outside\0file",
    ] {
        assert!(ExportPath::parse(path).is_err(), "{path:?}");
    }
}

#[cfg(feature = "onelibrary")]
#[test]
fn firmware_mounts_a_host_snapshot_and_reads_ordered_playlist_metadata()
-> Result<(), Box<dyn core::error::Error>> {
    use wavegraph_media::onelibrary::{OneLibrary, Playlist, Recording};
    let row = |id, path: &str| Recording {
        id,
        path: path.into(),
        title: String::new(),
        artist: "Artist".into(),
        album: String::new(),
        bpm_centi: None,
        analysis_path: None,
    };
    let index = OneLibrary::from_rows(
        vec![row(5, "/Contents/B.aif"), row(2, "/Contents/A.flac")],
        vec![Playlist {
            id: 3,
            parent: 0,
            sequence: 1,
            name: "Set".into(),
            attribute: 0,
            tracks: vec![5, 2, 5],
        }],
    )?;
    let bytes = index.to_snapshot()?;
    let read = OneLibrary::from_snapshot(&bytes)?;
    assert_eq!(index, read);
    assert_eq!(read.playlists()[0].tracks, [5, 2, 5]);
    let mount = read.mount(NonZeroU64::MIN, |path: ExportPath<'_>| {
        Ok::<_, Infallible>(path.as_str().to_owned())
    });
    let tags = mount.metadata(0)?.expect("indexed recording");
    assert_eq!(
        (
            &*tags.track.title,
            &*tags.track.artist,
            tags.title_from_filename
        ),
        ("A", "Artist", true)
    );
    assert_eq!(
        mount.select(mount.generation(), 1)?.as_deref(),
        Some("Contents/B.aif")
    );
    assert!(OneLibrary::from_rows(vec![row(2, "/../outside")], vec![]).is_err());
    assert!(OneLibrary::from_rows(vec![row(2, "a"), row(2, "b")], vec![]).is_err());
    assert!(OneLibrary::from_snapshot(&bytes[..bytes.len() - 1]).is_err());
    Ok(())
}

#[cfg(all(feature = "rbox", feature = "wav", any(unix, windows)))]
mod directory {
    use std::{
        fs,
        io::{self, Read},
        path::{Path, PathBuf},
    };
    use wavegraph_media::{
        SongLibrary,
        analysis_files::{AnalysisKind, source_stamp},
        anlz::{self, Event, Section},
        waveform::DETAIL_FRAMES,
    };
    const AUDIO: &[u8] = include_bytes!("fixtures/tone.wav");
    const PRIMARY: &str = "PIONEER/USBANLZ/P001/00000001/ANLZ0000.DAT";
    const OTHER: &str = "PIONEER/USBANLZ/P002/00000002/ANLZ0000.DAT";
    fn write(root: &Path, path: &str, data: &[u8]) -> io::Result<PathBuf> {
        let dest = root.join(path);
        fs::create_dir_all(dest.parent().expect("fixture directory"))?;
        fs::write(&dest, data)?;
        Ok(dest)
    }
    fn analysis(root: &Path, path: &str, audio: &str, tempo: &[u16]) -> io::Result<()> {
        let units: Vec<_> = audio.encode_utf16().collect();
        let name: Vec<_> = units.iter().flat_map(|c| c.to_be_bytes()).collect();
        let beats: Vec<_> = tempo
            .iter()
            .zip((1u16..=4).cycle())
            .zip((123u32..).step_by(470))
            .flat_map(|((&tempo, beat), ms)| anlz::beat_bytes(beat, tempo, ms))
            .collect();
        let mut data = [name.as_slice(), beats.as_slice(), &[5, 9, 17][..]];
        let mut bytes = Vec::new();
        anlz::write_to(
            &mut bytes,
            &[
                Section::Path(u32::try_from(units.len()).map_err(io::Error::other)?),
                Section::beats(u32::try_from(tempo.len()).map_err(io::Error::other)?),
                Section::Preview(3),
            ],
            |i, buf| data[i].read(buf),
        )?;
        write(root, path, &bytes)?;
        Ok(())
    }
    #[test]
    fn discovers_grid_by_full_export_path_and_keeps_variable_beats() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        write(root, "A/same.wav", AUDIO)?;
        write(root, "B/same.wav", AUDIO)?;
        analysis(root, PRIMARY, "/B/same.wav", &[12800, 12800])?;
        analysis(root, OTHER, "/A/same.wav", &[10000, 10200])?;
        analysis(
            root,
            &OTHER.replace(".DAT", ".EXT"),
            "/../A/same.wav",
            &[18000],
        )?;
        let lib = SongLibrary::open(root)?.with_analysis_files();
        for entry in lib.entries() {
            let analysis = entry
                .analysis_files()
                .expect("analysis component")
                .rekordbox()
                .expect("matched ANLZ set");
            let mut bpms = vec![];
            assert!(analysis.read(AnalysisKind::Dat, |e| {
                if let Event::Beat {
                    tempo_centi_bpm, ..
                } = e
                {
                    bpms.push(tempo_centi_bpm)
                }
            })?);
            if entry.track().path.starts_with("A") {
                assert_eq!(bpms, [10000, 10200]);
                assert!(analysis.constant_bpm().is_none());
                assert!(!analysis.read(AnalysisKind::Ext, |_| {})?);
            } else {
                assert_eq!(bpms, [12800, 12800]);
                assert_eq!(
                    analysis.constant_bpm().expect("constant beat grid").get(),
                    1280
                );
            }
        }
        Ok(())
    }
    #[test]
    fn sidecars_belong_to_their_recording_and_directory() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        for (n, peak) in [("left", 123), ("right", 912)] {
            let root = tmp.path().join(n);
            write(&root, "set/song.wav", AUDIO)?;
            let lib = SongLibrary::open(&root)?.with_analysis_files();
            let entry = &lib.entries()[0];
            let files = entry.analysis_files().expect("analysis component");
            let stamp = source_stamp(&entry.source().open()?.metadata()?).expect("source stamp");
            files.write(stamp, DETAIL_FRAMES, 1200, Some(7), &[(-10, peak)])?;
            let read = files.read(stamp).expect("published sidecar");
            assert_eq!(
                read.waveform
                    .read(0..DETAIL_FRAMES, DETAIL_FRAMES)
                    .expect("waveform detail")
                    .peaks,
                [(-10, peak)]
            );
        }
        assert_ne!(
            fs::read(tmp.path().join("left/set/song.wav.wg-anlz"))?,
            fs::read(tmp.path().join("right/set/song.wav.wg-anlz"))?
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let root = tmp.path().join("left");
            let lib = SongLibrary::open(&root)?.with_analysis_files();
            let entry = &lib.entries()[0];
            let files = entry.analysis_files().expect("analysis component");
            let stamp = source_stamp(&entry.source().open()?.metadata()?).expect("source stamp");
            let victim = tmp.path().join("right/set/song.wav.wg-anlz");
            let original = fs::read(&victim)?;
            fs::remove_file(root.join("set/song.wav.wg-anlz"))?;
            symlink(&victim, root.join("set/song.wav.wg-anlz"))?;
            assert!(files.read(stamp).is_none());
            files.write(stamp, 1, 1200, None, &[(0, 1)])?;
            fs::rename(root.join("set"), root.join("old"))?;
            symlink(tmp.path().join("right/set"), root.join("set"))?;
            assert!(files.write(stamp, 1, 1200, None, &[(0, 1)]).is_err());
            assert_eq!(fs::read(victim)?, original);
        }
        Ok(())
    }
    #[cfg(feature = "onelibrary-db")]
    #[test]
    fn sqlcipher_and_wal_define_membership_tags_and_the_exact_companion()
    -> Result<(), Box<dyn core::error::Error>> {
        use cap_std::{ambient_authority, fs::Dir};
        use rusqlite::Connection;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let path = "Contents/B.wav";
        write(root, path, AUDIO)?;
        write(root, "other.wav", AUDIO)?;
        analysis(root, PRIMARY, &format!("/{path}"), &[12800])?;
        analysis(root, OTHER, &format!("/{path}"), &[9000])?;
        let dbdir = root.join("PIONEER/rekordbox");
        fs::create_dir_all(&dbdir)?;
        let dbpath = dbdir.join("exportLibrary.db");
        let db = Connection::open(&dbpath)?;
        let key = "this test's passphrase";
        db.pragma_update(None, "key", key)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            CREATE TABLE artist(artist_id INTEGER PRIMARY KEY,name TEXT);
            CREATE TABLE album(album_id INTEGER PRIMARY KEY,name TEXT);
            CREATE TABLE content(content_id INTEGER PRIMARY KEY,path TEXT,title TEXT,artist_id_artist INTEGER,album_id INTEGER,bpmx100 INTEGER,analysisDataFilePath TEXT);
            CREATE TABLE playlist(playlist_id INTEGER PRIMARY KEY,playlist_id_parent INTEGER,sequenceNo INTEGER,name TEXT,attribute INTEGER);
            CREATE TABLE playlist_content(playlist_id INTEGER,content_id INTEGER,sequenceNo INTEGER);
            INSERT INTO artist VALUES(2,'USB artist'); INSERT INTO album VALUES(3,'USB album');
            INSERT INTO playlist VALUES(9,0,1,'USB playlist',0);")?;
        db.execute(
            "INSERT INTO content VALUES (7,?1,'Catalog title',2,3,12800,?2)",
            [path, OTHER],
        )?;
        db.execute("INSERT INTO playlist_content VALUES (9,7,1)", [])?;
        let orig = fs::read(&dbpath)?;
        let wal = fs::read(dbdir.join("exportLibrary.db-wal"))?;
        assert!(!orig.starts_with(b"SQLite format 3"));
        assert!(!wal.is_empty());
        let dir = || Dir::open_ambient_dir(root, ambient_authority());
        let lib = SongLibrary::from_dir_with_key(dir()?, Some(key))?.with_analysis_files();
        assert_eq!(lib.notice(), None);
        assert_eq!(lib.entries().len(), 1);
        assert_eq!(
            lib.onelibrary().expect("imported database").playlists()[0].tracks,
            [7]
        );
        let m = lib.metadata(0)?.expect("catalog recording");
        assert_eq!(
            (&*m.track.title, &*m.track.artist, &*m.track.album),
            ("Catalog title", "USB artist", "USB album")
        );
        let e = &lib.entries()[0];
        assert_eq!(
            e.source().read_metadata(false)?.track.title,
            "Catalog title"
        );
        assert_eq!(
            e.analysis_files()
                .expect("analysis component")
                .rekordbox()
                .expect("matched ANLZ set")
                .constant_bpm()
                .expect("constant beat grid")
                .get(),
            900
        );
        analysis(root, OTHER, "/other.wav", &[9000])?;
        let mismatched = SongLibrary::from_dir_with_key(dir()?, Some(key))?.with_analysis_files();
        assert_eq!(
            mismatched
                .analysis(0)?
                .and_then(|a| a.bpm_tenths())
                .map(core::num::NonZeroU16::get),
            Some(1280)
        );
        assert!(
            mismatched.entries()[0]
                .analysis_files()
                .expect("analysis component")
                .rekordbox()
                .is_none()
        );
        let fallback = SongLibrary::from_dir_with_key(dir()?, Some("incorrect"))?;
        assert!(fallback.notice().is_some());
        assert_eq!(fallback.entries().len(), 2);
        assert_eq!(fs::read(&dbpath)?, orig);
        assert_eq!(fs::read(dbdir.join("exportLibrary.db-wal"))?, wal);
        db.execute_batch("DELETE FROM playlist_content; DELETE FROM content;")?;
        let empty = SongLibrary::from_dir_with_key(dir()?, Some(key))?;
        assert!(empty.onelibrary().is_some());
        assert!(empty.entries().is_empty());
        Ok(())
    }
}
