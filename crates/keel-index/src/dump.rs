//! A canonical dump of the index content, for tests that compare two indexes table by table.

use std::collections::BTreeMap;

use keel_domain::WorkspaceRead;

use crate::error::IndexError;
use crate::open::Index;
use crate::schema::TABLES;

/// Every table's rows, each row as its columns' SQL literals joined by `|`, sorted. A text that
/// holds a NUL byte is written as `T` and the hex of its bytes, because `quote()` ends it at the
/// first NUL. The `index_meta` row is left out: the version it records is the caller's encoding.
pub type Dump = BTreeMap<String, Vec<String>>;

impl Index {
    /// The content of every table, in a form that is equal for equal content.
    ///
    /// # Errors
    ///
    /// [`IndexError::Sqlite`] when the database cannot be read.
    #[doc(hidden)]
    pub fn canonical_dump(&self) -> Result<Dump, IndexError> {
        let mut dump = Dump::new();
        for table in TABLES {
            let mut columns = self
                .conn
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?;
            let names = columns
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let quoted = names
                .iter()
                .map(|name| literal(name))
                .collect::<Vec<_>>()
                .join(" || '|' || ");
            let mut select = self
                .conn
                .prepare(&format!("SELECT {quoted} FROM {table}"))?;
            let mut rows = select
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort();
            dump.insert(table.to_owned(), rows);
        }
        Ok(dump)
    }
}

/// The SQL expression that renders column `name` as a literal that keeps every byte.
fn literal(name: &str) -> String {
    format!(
        "CASE WHEN typeof(\"{name}\") = 'text' AND instr(CAST(\"{name}\" AS BLOB), x'00') > 0 \
         THEN 'T' || hex(\"{name}\") ELSE quote(\"{name}\") END"
    )
}

/// The dump of an index freshly rebuilt from `doc`, which is held in memory only.
///
/// # Errors
///
/// [`IndexError::Read`] when the document cannot be read, [`IndexError::Sqlite`] when the
/// database fails.
#[doc(hidden)]
pub fn dump_of_rebuild(doc: &dyn WorkspaceRead) -> Result<Dump, IndexError> {
    let mut index = Index::in_memory()?;
    index.rebuild_from(doc, &[])?;
    index.canonical_dump()
}
