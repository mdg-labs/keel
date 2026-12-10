use std::path::PathBuf;

use keel_domain::{FilterError, ReadError};

/// Why an index operation failed.
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    /// SQLite refused a statement for a reason that is not a damaged file (a busy or read-only
    /// database, a full disk, ...).
    #[error("the index database failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A file operation on the index file or one of its sidecars failed.
    #[error("cannot {action} {}: {source}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    /// The document could not be read, so nothing was written to the index.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The query is beyond the limits of the filter (see `keel_domain::filter`). Nothing was
    /// read.
    #[error(transparent)]
    Query(#[from] FilterError),
}
