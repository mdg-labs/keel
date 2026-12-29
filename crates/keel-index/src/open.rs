//! Opening the index file: creating it, and replacing one that is missing, damaged or outdated.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode, OptionalExtension};

use crate::error::IndexError;
use crate::fts;
use crate::schema::{self, INDEX_SCHEMA_VERSION, TABLES};

/// Why an index has to be rebuilt before it answers queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebuildReason {
    /// There was no index file (or an empty one); a new one was created.
    Missing,
    /// The file is not a usable SQLite database of this index. It was moved aside and a new one
    /// created.
    Corrupt,
    /// The file was written with another [`INDEX_SCHEMA_VERSION`]. It was discarded and a new one
    /// created.
    SchemaVersion,
    /// The index has the current schema but no rebuild ever completed on it.
    Incomplete,
}

/// The name of this build's index file in a workspace folder. Every [`INDEX_SCHEMA_VERSION`]
/// has a file of its own, so that builds of different versions that have one workspace open
/// never replace each other's.
#[must_use]
pub fn index_file_name() -> String {
    file_name_of(INDEX_SCHEMA_VERSION)
}

fn file_name_of(version: u32) -> String {
    format!("index-v{version}.sqlite")
}

/// The name of the index file of the builds that did not name it by its schema version.
const UNVERSIONED_FILE_NAME: &str = "index.sqlite";

fn superseded_file_names() -> impl Iterator<Item = String> {
    std::iter::once(UNVERSIONED_FILE_NAME.to_owned())
        .chain((1..INDEX_SCHEMA_VERSION).map(file_name_of))
}

/// Whether the workspace folder `dir` holds an index file of an earlier schema version. A file
/// that cannot be looked for counts as not there.
#[must_use]
pub fn has_superseded_indexes(dir: &Path) -> bool {
    superseded_file_names().any(|name| dir.join(name).exists())
}

/// Removes the index files of earlier schema versions from the workspace folder `dir`, with
/// their `-wal` and `-shm` sidecars. The file of this version and of later ones, and damaged
/// files that were moved aside, stay. The caller makes sure that no other process has the
/// workspace open for writing: such a process may hold one of these files.
///
/// # Errors
///
/// [`IndexError::Io`] when a file cannot be removed; on Windows that includes one a process
/// holds open. The files after it are left for a later call.
pub fn remove_superseded_indexes(dir: &Path) -> Result<(), IndexError> {
    for name in superseded_file_names() {
        let path = dir.join(name);
        remove_sidecars(&path)?;
        remove_if_present(&path)?;
    }
    Ok(())
}

/// What [`Index::open`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexState {
    /// The index reflects the document version the caller passed.
    Fresh,
    /// The index has to be rebuilt, in full, before it answers queries.
    NeedsRebuild(RebuildReason),
    /// The index is intact but reflects another document version: the one carried here. The
    /// caller catches it up or rebuilds it.
    Behind(Vec<u8>),
}

/// The SQLite index of one workspace.
#[derive(Debug)]
pub struct Index {
    pub(crate) conn: Connection,
}

/// What looking at an existing file turned up.
enum Inspection {
    /// A database without any table: a file `SQLite` created and nothing was written to.
    Empty(Connection),
    /// Not a database, damaged, or not this index.
    Corrupt,
    /// The index of another schema version.
    OtherSchema,
    /// The current schema, with the document version it records (if a rebuild completed).
    Current(Connection, Option<Vec<u8>>),
}

impl Index {
    /// Opens the index at `path`, creating it when there is none.
    ///
    /// `doc_version` is the version of the document the caller is about to query against, in
    /// whatever encoding it uses when it passes the version to [`Index::rebuild_from`]. The index
    /// compares it byte for byte with the version it recorded.
    ///
    /// A file that is missing, empty, not a database, damaged, not this index, without a table
    /// of the current schema, or of another schema version is replaced by a new empty index and
    /// reported as [`IndexState::NeedsRebuild`]; the index never answers from such a file. Only
    /// a damaged file is kept: it is moved to `<name>.corrupt` (its `-wal` and `-shm` sidecars
    /// to `<name>-wal.corrupt` and `<name>-shm.corrupt`), replacing an earlier one, and nothing
    /// else in the directory is touched.
    ///
    /// # Errors
    ///
    /// [`IndexError::Io`] when a damaged file cannot be moved aside or an outdated one removed
    /// (the file is then still where it was), [`IndexError::Sqlite`] when `SQLite` fails for a
    /// reason other than damage (a locked or read-only database, a full disk, an unwritable
    /// directory).
    pub fn open(path: &Path, doc_version: &[u8]) -> Result<(Self, IndexState), IndexError> {
        let exists = path
            .try_exists()
            .map_err(|source| io("look for", path, source))?;
        if !exists {
            // A leftover write-ahead log without its database would be replayed into the new one.
            remove_sidecars(path)?;
            return Ok((
                Self::create(path)?,
                IndexState::NeedsRebuild(RebuildReason::Missing),
            ));
        }
        match inspect(path)? {
            Inspection::Empty(conn) => {
                Self::init(&conn)?;
                Ok((
                    Self { conn },
                    IndexState::NeedsRebuild(RebuildReason::Missing),
                ))
            }
            Inspection::Corrupt => {
                move_aside(path)?;
                Ok((
                    Self::create(path)?,
                    IndexState::NeedsRebuild(RebuildReason::Corrupt),
                ))
            }
            Inspection::OtherSchema => {
                remove_with_sidecars(path)?;
                Ok((
                    Self::create(path)?,
                    IndexState::NeedsRebuild(RebuildReason::SchemaVersion),
                ))
            }
            Inspection::Current(conn, recorded) => {
                let state = match recorded {
                    None => IndexState::NeedsRebuild(RebuildReason::Incomplete),
                    Some(recorded) if recorded == doc_version => IndexState::Fresh,
                    Some(recorded) => IndexState::Behind(recorded),
                };
                Ok((Self { conn }, state))
            }
        }
    }

    /// The document version the last completed rebuild recorded, or `None` before one completed.
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read.
    pub fn doc_version(&self) -> Result<Option<Vec<u8>>, IndexError> {
        Ok(self.conn.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?)
    }

    /// Whether the index holds a history row of a commit without readable metadata, whose author
    /// and client the document's `peers` map names. A change to that map can change such rows.
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read.
    pub fn has_unattributed_history(&self) -> Result<bool, IndexError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM history WHERE attribution <> 'commit')",
            [],
            |row| row.get(0),
        )?)
    }

    /// An index in memory, complete and empty, for comparing a rebuild with the file's content.
    pub(crate) fn in_memory() -> Result<Self, IndexError> {
        let conn = Connection::open_in_memory()?;
        Self::init(&conn)?;
        Ok(Self { conn })
    }

    fn create(path: &Path) -> Result<Self, IndexError> {
        let conn = connect(path)?;
        Self::init(&conn)?;
        Ok(Self { conn })
    }

    /// Creates the schema and the `index_meta` row in one transaction, so a crash leaves either
    /// an empty database or a complete empty index.
    fn init(conn: &Connection) -> Result<(), IndexError> {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(schema::CREATE)?;
        tx.execute_batch(fts::CREATE)?;
        tx.execute(
            "INSERT INTO index_meta (id, index_schema_version, doc_version) VALUES (1, ?1, NULL)",
            [INDEX_SCHEMA_VERSION],
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn io(action: &'static str, path: &Path, source: std::io::Error) -> IndexError {
    IndexError::Io {
        action,
        path: path.to_owned(),
        source,
    }
}

/// Opens a connection in write-ahead mode.
fn connect(path: &Path) -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // The reply of `journal_mode` is a row; the index is derived data, so a commit need not
    // wait for the disk on every transaction.
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(conn)
}

/// Whether an error says the file is damaged or is not this index, rather than that `SQLite`
/// could not do its work. An error of the generic kind comes from a statement that does not fit
/// the file's tables, which on a file that passed the integrity check means another schema.
fn is_damage(err: &rusqlite::Error) -> bool {
    use rusqlite::Error::{
        FromSqlConversionFailure, InvalidColumnIndex, InvalidColumnName, InvalidColumnType,
        SqliteFailure,
    };
    match err {
        SqliteFailure(failure, _) => matches!(
            failure.code,
            ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt | ErrorCode::Unknown
        ),
        FromSqlConversionFailure(..)
        | InvalidColumnIndex(_)
        | InvalidColumnName(_)
        | InvalidColumnType(..) => true,
        _ => false,
    }
}

fn inspect(path: &Path) -> Result<Inspection, IndexError> {
    match probe(path) {
        Ok(inspection) => Ok(inspection),
        Err(err) if is_damage(&err) => Ok(Inspection::Corrupt),
        Err(err) => Err(err.into()),
    }
}

fn probe(path: &Path) -> Result<Inspection, rusqlite::Error> {
    let conn = connect(path)?;
    let check: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if check != "ok" {
        return Ok(Inspection::Corrupt);
    }
    let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
    if tables == 0 {
        return Ok(Inspection::Empty(conn));
    }
    let has_meta: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'index_meta'",
        [],
        |row| row.get(0),
    )?;
    if has_meta == 0 {
        return Ok(Inspection::Corrupt);
    }
    let meta: Option<(i64, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT index_schema_version, doc_version FROM index_meta WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match meta {
        None => Inspection::Corrupt,
        Some((version, _)) if version != i64::from(INDEX_SCHEMA_VERSION) => Inspection::OtherSchema,
        Some(_) if !has_every_table(&conn)? => Inspection::Corrupt,
        Some((_, recorded)) => Inspection::Current(conn, recorded),
    })
}

/// Whether the file holds every table the current schema creates.
fn has_every_table(conn: &Connection) -> Result<bool, rusqlite::Error> {
    let mut held =
        conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?;
    for table in TABLES {
        if !held.exists([table])? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The path of a sidecar of the database file: `<file>-wal` or `<file>-shm`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

const SIDECARS: [&str; 2] = ["-wal", "-shm"];

fn remove_if_present(path: &Path) -> Result<(), IndexError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io("remove", path, err)),
    }
}

fn remove_sidecars(path: &Path) -> Result<(), IndexError> {
    for suffix in SIDECARS {
        remove_if_present(&with_suffix(path, suffix))?;
    }
    Ok(())
}

/// Removes the database file and its sidecars. The sidecars go first, so a failure part way
/// leaves the main file, which the next open inspects again.
fn remove_with_sidecars(path: &Path) -> Result<(), IndexError> {
    remove_sidecars(path)?;
    std::fs::remove_file(path).map_err(|err| io("remove", path, err))
}

/// Moves the database file and its sidecars to `<name>.corrupt` and so on. The database file
/// moves last, so that a failure leaves it in place and the next open inspects it again.
fn move_aside(path: &Path) -> Result<(), IndexError> {
    for suffix in SIDECARS {
        let from = with_suffix(path, suffix);
        let to = with_suffix(&from, ".corrupt");
        match std::fs::rename(&from, &to) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(io("move aside", &from, err)),
        }
    }
    std::fs::rename(path, with_suffix(path, ".corrupt")).map_err(|err| io("move aside", path, err))
}
