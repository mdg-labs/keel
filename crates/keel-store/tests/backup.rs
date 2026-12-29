//! Reading a backup back: what [`BackupArchive::open`] refuses, and that a backup holds what
//! another process's compaction moved into a snapshot. Every test works in a temporary directory
//! it creates and removes.

mod common;

mod backup {
    use std::fmt::Write as _;
    use std::fs::{self, File};
    use std::io::{Read, Write as _};
    use std::path::{Path, PathBuf};

    use keel_domain::{
        AuthorContext, Client, FixedClock, Person, PersonId, PersonKind, SeededIdSource, Timestamp,
        WorkspaceRead,
    };
    use keel_store::{BackupArchive, BackupOptions, PeerPolicy, Store, StoreError, WorkspaceDoc};
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipArchive, ZipWriter};

    use crate::common::{TempDir, audit, id, meta};

    const ATTACHMENT: &str = "attachments/loose.txt";

    /// The name and content of every entry of an archive.
    type Entries = Vec<(String, Vec<u8>)>;

    fn open(dir: &Path, n: u32) -> Store {
        let author = AuthorContext::new(id::<PersonId>(0x10 + n), Client::Cli);
        Store::open(dir, &PeerPolicy::new(author)).unwrap().0
    }

    fn create(tmp: &TempDir) -> PathBuf {
        let dir = tmp.path("ws");
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock).unwrap();
        dir
    }

    fn add(store: &mut Store, n: u32) {
        let person = Person {
            id: id(0x1000 + n),
            kind: PersonKind::Human,
            display_name: format!("Person {n}"),
            email: None,
            audit: audit(),
            tombstone: None,
        };
        store
            .command(&meta(n), |doc: &mut WorkspaceDoc| doc.put_person(&person))
            .unwrap();
    }

    fn write_backup(store: &mut Store, dest: &Path) {
        let at = Timestamp::from_millis(1_770_000_000_000);
        store
            .write_backup(dest, at, BackupOptions::default())
            .unwrap();
    }

    /// A backup of a workspace with one attachment.
    fn backup(tmp: &TempDir) -> PathBuf {
        let dir = create(tmp);
        fs::write(dir.join(ATTACHMENT), b"loose").unwrap();
        let dest = tmp.path("home.keelbackup");
        write_backup(&mut open(&dir, 1), &dest);
        dest
    }

    fn entries(path: &Path) -> Entries {
        let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
        (0..zip.len())
            .map(|at| {
                let mut entry = zip.by_index(at).unwrap();
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                (entry.name().unwrap().into_owned(), bytes)
            })
            .collect()
    }

    /// An archive of these entries, sound as a zip file whatever they hold.
    fn archive(path: &Path, entries: &[(String, Vec<u8>)]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in entries {
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file(name.as_str(), options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    fn edit_manifest(entries: &mut [(String, Vec<u8>)], edit: impl FnOnce(&mut Value)) {
        let (_, bytes) = entries
            .iter_mut()
            .find(|(name, _)| name == "manifest.json")
            .unwrap();
        let mut manifest: Value = serde_json::from_slice(bytes).unwrap();
        edit(&mut manifest);
        *bytes = serde_json::to_vec(&manifest).unwrap();
    }

    fn refusal(path: &Path) -> String {
        match BackupArchive::open(path) {
            Err(StoreError::BadBackup { reason, .. }) => reason,
            other => panic!("not refused: {other:?}"),
        }
    }

    fn sha256(bytes: &[u8]) -> String {
        let mut hex = String::new();
        for byte in Sha256::digest(bytes) {
            write!(hex, "{byte:02x}").unwrap();
        }
        hex
    }

    #[test]
    fn a_whole_backup_opens_and_gives_back_its_entries() {
        let tmp = TempDir::new();
        let path = backup(&tmp);
        // The same entries written again by another zip writer are still the backup.
        let again = tmp.path("again.keelbackup");
        archive(&again, &entries(&path));

        let mut read = BackupArchive::open(&again).unwrap();

        let entry = &read.manifest().entries[2];
        assert_eq!((entry.path.as_str(), entry.size), (ATTACHMENT, 5));
        assert_eq!(entry.sha256.as_str(), sha256(b"loose"));
        let mut content = Vec::new();
        read.read_entry(ATTACHMENT, &mut content).unwrap();
        assert_eq!(content, b"loose");
        assert!(matches!(
            read.read_entry("manifest.json", &mut content),
            Err(StoreError::BadBackup { .. })
        ));
    }

    #[test]
    fn a_backup_that_is_not_whole_or_not_as_listed_is_refused() {
        let tmp = TempDir::new();
        let path = backup(&tmp);
        let whole = entries(&path);
        let damaged = tmp.path("damaged.keelbackup");
        let changed = |edit: &dyn Fn(&mut Entries)| {
            let mut entries = whole.clone();
            edit(&mut entries);
            archive(&damaged, &entries);
            refusal(&damaged)
        };

        for content in [&b"LOOSE"[..], &b"loose and more"[..], &b""[..]] {
            let why = changed(&|entries| {
                entries
                    .iter_mut()
                    .find(|(name, _)| name == ATTACHMENT)
                    .unwrap()
                    .1 = content.to_vec();
            });
            assert!(why.contains("differs from the manifest"), "{why}");
        }
        let why = changed(&|entries| entries.retain(|(name, _)| name != ATTACHMENT));
        assert!(why.contains("lacks some"), "{why}");
        let why = changed(&|entries| entries.push(("attachments/more".to_owned(), Vec::new())));
        assert!(why.contains("does not list"), "{why}");
        let why = changed(&|entries| entries.retain(|(name, _)| name != "manifest.json"));
        assert!(why.contains("manifest.json"), "{why}");
        let why = changed(&|entries| {
            edit_manifest(entries, |manifest| {
                manifest["entries"].as_array_mut().unwrap().remove(1);
            });
            entries.retain(|(name, _)| name != "doc/snapshot.bin");
        });
        assert!(why.contains("lists no doc/snapshot.bin"), "{why}");
        let why = changed(&|entries| {
            edit_manifest(entries, |manifest| manifest["extra"] = Value::Bool(true));
        });
        assert!(why.contains("unknown field"), "{why}");

        // A name that would be unpacked outside the attachments, listed with its true checksum.
        let why = changed(&|entries| {
            let name = "attachments/../workspace.json";
            entries
                .iter_mut()
                .find(|(entry, _)| entry == ATTACHMENT)
                .unwrap()
                .0 = name.to_owned();
            edit_manifest(entries, |manifest| {
                manifest["entries"][2]["path"] = Value::from(name);
            });
        });
        assert!(why.contains("a backup does not hold"), "{why}");

        let mut bytes = fs::read(&path).unwrap();
        bytes.truncate(bytes.len() / 2);
        fs::write(&damaged, bytes).unwrap();
        refusal(&damaged);
    }

    #[test]
    fn a_backup_with_two_entries_of_one_name_is_refused() {
        let tmp = TempDir::new();
        let path = backup(&tmp);
        let mut doubled = entries(&path);
        // A zip writer refuses a name it holds already, so the second entry is written under a
        // name of the same length that is then patched in the file. It goes before the listed
        // one, which is the one a reader by name then meets.
        let stand_in = "attachments/loose.txX";
        doubled.insert(0, (stand_in.to_owned(), b"other".to_vec()));
        archive(&path, &doubled);
        let mut bytes = fs::read(&path).unwrap();
        let found: Vec<usize> = bytes
            .windows(stand_in.len())
            .enumerate()
            .filter_map(|(at, window)| (window == stand_in.as_bytes()).then_some(at))
            .collect();
        assert_eq!(found.len(), 2, "the local header and the central directory");
        for at in found {
            bytes[at..at + ATTACHMENT.len()].copy_from_slice(ATTACHMENT.as_bytes());
        }
        fs::write(&path, bytes).unwrap();

        let why = refusal(&path);

        assert!(why.contains("two entries of one name"), "{why}");
    }

    #[test]
    fn a_backup_of_a_newer_format_is_refused_as_newer() {
        let tmp = TempDir::new();
        let path = backup(&tmp);
        let mut newer = entries(&path);
        edit_manifest(&mut newer, |manifest| {
            manifest["format_version"] = Value::from(2);
            manifest["something_new"] = Value::Bool(true);
        });
        archive(&path, &newer);

        let refused = BackupArchive::open(&path);

        assert!(
            matches!(
                refused,
                Err(StoreError::NewerBackup {
                    found: 2,
                    supported: 1
                })
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn a_backup_holds_what_a_compaction_elsewhere_moved_into_a_snapshot() {
        let tmp = TempDir::new();
        let dir = create(&tmp);
        // Another replica of the workspace, compacted: its snapshot is what a compaction of
        // another process leaves once the segments are gone.
        let other = tmp.path("other");
        fs::create_dir_all(other.join("doc")).unwrap();
        for file in ["workspace.json", "doc/snapshot-1.bin"] {
            fs::copy(dir.join(file), other.join(file)).unwrap();
        }
        let mut store = open(&dir, 1);
        let mut elsewhere = open(&other, 2);
        add(&mut elsewhere, 5);
        let compacted = elsewhere.compact().unwrap().snapshot;
        let name = format!("doc/snapshot-{compacted}.bin");
        fs::copy(other.join(&name), dir.join(&name)).unwrap();
        let dest = tmp.path("home.keelbackup");

        write_backup(&mut store, &dest);

        let mut snapshot = Vec::new();
        BackupArchive::open(&dest)
            .unwrap()
            .read_entry("doc/snapshot.bin", &mut snapshot)
            .unwrap();
        let held = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        assert_eq!(held.people().unwrap().len(), 1);
        assert_eq!(store.doc().people().unwrap().len(), 0);
    }
}
