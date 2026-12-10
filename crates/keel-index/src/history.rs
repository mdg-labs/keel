//! The `history` table: the records derived from the document's change log, and the reads of
//! them (the history of one entity and the activity of the whole workspace).
//!
//! # What is stored
//!
//! One row per [`HistoryRecord`]: what a commit did to one entity, with the field changes as
//! JSON. A row depends on its commit and the commit's causal parents only, so it is never written
//! again: a rebuild derives every row from the whole change log, an incremental update adds the
//! rows of the commit it follows, and the two give the same table (`rebuild_equals_incremental`).
//! The kind of an author is not a column: a person's row says it when history is read, so a row
//! never goes stale.
//!
//! # Order
//!
//! Newest first: the commit's `ts` (the writer's clock, in milliseconds), then the change's
//! Lamport time, then its peer and counter (the peer compared as the text of its decimal ID),
//! then the entity. The order is total and does not depend on the replica or on how the rows
//! were written; clocks that disagree order entries by those clocks, and entries of equal `ts`
//! by causality first.
//!
//! # What a read sees
//!
//! Like every read of the index, the recorded document version, the page and its total are one
//! read transaction, and a file recording another version answers [`HistoryList::OtherVersion`].

use keel_domain::{
    Attribution, AuthorKind, Client, FieldChange, HistoryChange, HistoryEntity, HistoryEntry,
    HistoryPage, HistoryRecord, Page, PeerId, PersonId, PersonKind, ReadError, Timestamp,
    WorkspaceRead, check_page,
};
use rusqlite::{Transaction, params, params_from_iter, types::Value};

use crate::error::IndexError;
use crate::open::Index;
use crate::rebuild::insert_person;

/// Which entries a history read lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryScope {
    /// The entries of one entity.
    Entity(HistoryEntity),
    /// The entries of the whole workspace, from `since` on: the entries whose `ts` is at least
    /// `since` (inclusive; `ts` is the clock of the writer's machine), all of them without it.
    Activity { since: Option<Timestamp> },
}

/// What a history read found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryList {
    Page(HistoryPage),
    /// The file records another document version than the one asked for, so it says nothing
    /// about the document the caller holds.
    OtherVersion,
}

fn unreadable(what: &str) -> IndexError {
    IndexError::Read(ReadError::new(format!("the index holds {what}")))
}

/// Writes the records of every commit of `doc`, as the document derives them. A commit the
/// document cannot describe is a record like another (under `HistoryEntity::Unplaced`), so what a
/// change log that other clients wrote holds does not make this return an error. What does is a
/// document that cannot be read at all (writes pending, no workspace ID: [`ReadError`] from
/// `history()`), an item of the iterator that is an error (the store's yields none), and the
/// database; rows written before a failure are the caller's transaction's to roll back.
pub(crate) fn write_history(
    tx: &Transaction<'_>,
    doc: &dyn WorkspaceRead,
) -> Result<(), IndexError> {
    for record in doc.history()? {
        insert_record(tx, &record?)?;
    }
    Ok(())
}

/// Writes the rows of the given records.
pub(crate) fn insert_records(
    tx: &Transaction<'_>,
    records: &[HistoryRecord],
) -> Result<(), IndexError> {
    records
        .iter()
        .try_for_each(|record| insert_record(tx, record))
}

fn insert_record(tx: &Transaction<'_>, record: &HistoryRecord) -> Result<(), IndexError> {
    let changes = serde_json::to_string(&record.changes)
        .map_err(|err| IndexError::Read(ReadError::new(err.to_string())))?;
    tx.prepare_cached(
        "INSERT INTO history (change_peer, change_counter, lamport, command_id, at, author_id, \
         client, attribution, command, entity_kind, entity_id, changes) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
        record.change.peer.get().to_string(),
        record.change.counter,
        record.change.lamport,
        record.command_id.to_string(),
        record.ts.as_millis(),
        record.author.to_string(),
        client_tag(record.client),
        record.attribution.tag(),
        record.command,
        record.entity.kind_tag(),
        record.entity.id_text(),
        changes,
    ])?;
    Ok(())
}

const fn client_tag(client: Client) -> &'static str {
    match client {
        Client::App => "app",
        Client::Cli => "cli",
        Client::Mcp => "mcp",
        Client::System => "system",
    }
}

fn parse_client(tag: &str) -> Option<Client> {
    Some(match tag {
        "app" => Client::App,
        "cli" => Client::Cli,
        "mcp" => Client::Mcp,
        "system" => Client::System,
        _ => return None,
    })
}

const COLUMNS: &str = "h.change_peer, h.change_counter, h.lamport, h.command_id, h.at, \
    h.author_id, h.client, h.attribution, h.command, h.entity_kind, h.entity_id, h.changes, p.kind";

const ORDER: &str = "ORDER BY h.at DESC, h.lamport DESC, h.change_peer DESC, \
    h.change_counter DESC, h.entity_kind, h.entity_id";

/// The `WHERE` clause of a scope, with its bound values: fixed fragments only.
fn filter_of(scope: &HistoryScope) -> (&'static str, Vec<Value>) {
    match scope {
        HistoryScope::Entity(entity) => (
            "h.entity_kind = ?1 AND h.entity_id = ?2",
            vec![
                Value::Text(entity.kind_tag().to_owned()),
                Value::Text(entity.id_text()),
            ],
        ),
        HistoryScope::Activity { since: Some(since) } => {
            ("h.at >= ?1", vec![Value::Integer(since.as_millis())])
        }
        HistoryScope::Activity { since: None } => ("1", Vec::new()),
    }
}

fn entry_of(row: &rusqlite::Row<'_>) -> Result<HistoryEntry, IndexError> {
    let text = |column: usize| -> Result<String, IndexError> { Ok(row.get(column)?) };
    let change = HistoryChange {
        peer: PeerId::new(
            text(0)?
                .parse()
                .map_err(|_| unreadable("a change peer that is not a number"))?,
        ),
        counter: row.get(1)?,
        lamport: row.get(2)?,
    };
    let author: PersonId = text(5)?
        .parse()
        .map_err(|_| unreadable("an author that is not an ID"))?;
    let attribution = Attribution::from_tag(&text(7)?)
        .ok_or_else(|| unreadable("an attribution it does not know"))?;
    let entity = HistoryEntity::from_parts(&text(9)?, &text(10)?)
        .ok_or_else(|| unreadable("an entity it does not know"))?;
    let kind: Option<String> = row.get(12)?;
    let row_kind = match kind.as_deref() {
        None => None,
        Some("human") => Some(PersonKind::Human),
        Some("agent") => Some(PersonKind::Agent),
        Some(_) => return Err(unreadable("a person kind it does not know")),
    };
    Ok(HistoryEntry {
        change,
        command_id: text(3)?
            .parse()
            .map_err(|_| unreadable("a command ID that is not an ID"))?,
        ts: Timestamp::from_millis(row.get(4)?),
        author,
        author_kind: AuthorKind::resolve(author, row_kind, attribution),
        client: parse_client(&text(6)?).ok_or_else(|| unreadable("a client it does not know"))?,
        attribution,
        command: text(8)?,
        entity,
        changes: serde_json::from_str::<Vec<FieldChange>>(&text(11)?)
            .map_err(|_| unreadable("changes that are not field changes"))?,
    })
}

impl Index {
    /// The page of history `scope` selects, newest first, with the number of entries the scope
    /// holds in all.
    ///
    /// # Errors
    ///
    /// [`IndexError::Query`] (before anything is read) for a page size of 0 or above the limit
    /// of an item page, [`IndexError::Sqlite`] when the database cannot be read,
    /// [`IndexError::Read`] when it holds a value that is not one.
    pub fn query_history(
        &self,
        scope: &HistoryScope,
        page: Page,
        version: &[u8],
    ) -> Result<HistoryList, IndexError> {
        self.query_history_with(scope, page, version, &|| {})
    }

    /// [`query_history`](Self::query_history) that calls `between` after the version was read
    /// and before the rows are, so that a test can write to the file at that point. Not part of
    /// the API.
    ///
    /// # Errors
    ///
    /// Those of [`query_history`](Self::query_history).
    #[doc(hidden)]
    pub fn query_history_with(
        &self,
        scope: &HistoryScope,
        page: Page,
        version: &[u8],
        between: &dyn Fn(),
    ) -> Result<HistoryList, IndexError> {
        check_page(&page)?;
        let snapshot = self.conn.unchecked_transaction()?;
        let recorded: Option<Vec<u8>> = snapshot.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        if recorded.as_deref() != Some(version) {
            return Ok(HistoryList::OtherVersion);
        }
        between();
        let (filter, mut values) = filter_of(scope);
        let total: i64 = snapshot.query_row(
            &format!("SELECT count(*) FROM history h WHERE {filter}"),
            params_from_iter(values.iter()),
            |row| row.get(0),
        )?;
        let (limit, offset) = (values.len() + 1, values.len() + 2);
        values.push(Value::Integer(i64::from(page.limit)));
        values.push(Value::Integer(i64::from(page.offset)));
        let mut statement = snapshot.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM history h LEFT JOIN people p ON p.id = h.author_id \
             WHERE {filter} {ORDER} LIMIT ?{limit} OFFSET ?{offset}"
        ))?;
        let mut rows = statement.query(params_from_iter(values.iter()))?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            entries.push(entry_of(row)?);
        }
        Ok(HistoryList::Page(HistoryPage {
            entries,
            total: u64::try_from(total).unwrap_or(0),
        }))
    }

    /// Replaces the content with the people and the history of `doc` only: what a history read
    /// needs, for the index an in-memory read is answered from.
    fn load_history_of(
        &mut self,
        doc: &dyn WorkspaceRead,
        doc_version: &[u8],
    ) -> Result<(), IndexError> {
        let people = doc.people()?;
        let tx = self.conn.transaction()?;
        for person in &people {
            insert_person(&tx, person)?;
        }
        write_history(&tx, doc)?;
        tx.execute(
            "UPDATE index_meta SET doc_version = ?1 WHERE id = 1",
            [doc_version],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// The page of history `scope` selects in the document `doc`, answered by an index of its
/// people and history built in memory for this one read: the way to answer when there is no
/// usable index file (a read-only workspace has none, another process may have rewritten the
/// file, or a read of it failed). It walks the whole change log, and is exactly as right as the
/// document.
///
/// # Errors
///
/// [`IndexError::Query`] for a page size of 0 or above the limit of an item page (before the
/// document is read), [`IndexError::Read`] when the document or its change log cannot be read,
/// [`IndexError::Sqlite`] when the database fails.
pub fn history_in_document(
    doc: &dyn WorkspaceRead,
    scope: &HistoryScope,
    page: Page,
) -> Result<HistoryPage, IndexError> {
    const VERSION: &[u8] = b"document";
    check_page(&page)?;
    let mut index = Index::in_memory()?;
    index.load_history_of(doc, VERSION)?;
    match index.query_history(scope, page, VERSION)? {
        HistoryList::Page(found) => Ok(found),
        HistoryList::OtherVersion => unreachable!("the index was just written at this version"),
    }
}
