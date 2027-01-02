//! Typed reads and writes of the key/value rows the document stores entities as.
//!
//! Every entity is a `LoroMap` whose keys are the field names ARCHITECTURE.md section 4 lists.
//! [`Reader`] turns missing or mistyped keys into [`StoreError::Malformed`]; [`Writer`] writes a
//! key with the value it is given; the library skips a write of the value a key already holds, so
//! rewriting an unchanged entity adds no operation and cannot override a concurrent edit of the
//! same key.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::str::FromStr;

use keel_domain::{Audit, PersonId, Timestamp, Tombstone};
use loro::{Container, LoroList, LoroMap, LoroValue, ValueOrContainer};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::StoreError;

pub(crate) type Result<T> = std::result::Result<T, StoreError>;

/// The name serde gives a unit enum variant, which is how enums are stored.
pub(crate) fn enum_name<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        // The domain enums stored this way all serialize to a string.
        _ => String::new(),
    }
}

/// Reads one entity's map.
pub(crate) struct Reader {
    map: LoroMap,
    entity: &'static str,
    id: String,
}

impl Reader {
    pub(crate) fn new(map: LoroMap, entity: &'static str, id: impl Display) -> Self {
        Self {
            map,
            entity,
            id: id.to_string(),
        }
    }

    /// The same row, named by a better ID in error messages.
    pub(crate) fn with_id(self, id: impl Display) -> Self {
        Self {
            id: id.to_string(),
            ..self
        }
    }

    pub(crate) fn bad(&self, key: &str, reason: impl Display) -> StoreError {
        StoreError::malformed(self.entity, &self.id, format!("{key}: {reason}"))
    }

    /// The value under `key`, `None` when the key is missing. A child container is a wrong
    /// shape (`wanted` says which shape was expected), never an absent value.
    pub(crate) fn value(&self, key: &str, wanted: &str) -> Result<Option<LoroValue>> {
        match self.map.get(key) {
            None => Ok(None),
            Some(ValueOrContainer::Value(value)) => Ok(Some(value)),
            Some(ValueOrContainer::Container(_)) => Err(self.bad(key, wanted)),
        }
    }

    pub(crate) fn str(&self, key: &str) -> Result<String> {
        match self.value(key, "not text")? {
            Some(LoroValue::String(text)) => Ok(text.to_string()),
            Some(_) => Err(self.bad(key, "not text")),
            None => Err(self.bad(key, "missing")),
        }
    }

    /// The scalar under `key`: `None` when the key is missing or holds `null`.
    fn opt_scalar(&self, key: &str, wanted: &str) -> Result<Option<LoroValue>> {
        Ok(self
            .value(key, wanted)?
            .filter(|value| !matches!(value, LoroValue::Null)))
    }

    pub(crate) fn opt_str(&self, key: &str) -> Result<Option<String>> {
        match self.opt_scalar(key, "not text")? {
            Some(LoroValue::String(text)) => Ok(Some(text.to_string())),
            Some(_) => Err(self.bad(key, "not text")),
            None => Ok(None),
        }
    }

    pub(crate) fn i64(&self, key: &str) -> Result<i64> {
        match self.value(key, "not an integer")? {
            Some(LoroValue::I64(number)) => Ok(number),
            Some(_) => Err(self.bad(key, "not an integer")),
            None => Err(self.bad(key, "missing")),
        }
    }

    pub(crate) fn opt_i64(&self, key: &str) -> Result<Option<i64>> {
        match self.opt_scalar(key, "not an integer")? {
            Some(LoroValue::I64(number)) => Ok(Some(number)),
            Some(_) => Err(self.bad(key, "not an integer")),
            None => Ok(None),
        }
    }

    pub(crate) fn bool(&self, key: &str) -> Result<bool> {
        match self.value(key, "not a boolean")? {
            Some(LoroValue::Bool(flag)) => Ok(flag),
            Some(_) => Err(self.bad(key, "not a boolean")),
            None => Err(self.bad(key, "missing")),
        }
    }

    /// A text value parsed with `FromStr`.
    pub(crate) fn parse<T: FromStr>(&self, key: &str) -> Result<T>
    where
        T::Err: Display,
    {
        self.str(key)?.parse().map_err(|err| self.bad(key, err))
    }

    pub(crate) fn opt_parse<T: FromStr>(&self, key: &str) -> Result<Option<T>>
    where
        T::Err: Display,
    {
        self.opt_str(key)?
            .map(|text| text.parse().map_err(|err| self.bad(key, err)))
            .transpose()
    }

    /// A text value naming a unit variant of a serde enum.
    pub(crate) fn named<T: DeserializeOwned>(&self, key: &str) -> Result<T> {
        let text = self.str(key)?;
        serde_json::from_value(serde_json::Value::String(text)).map_err(|err| self.bad(key, err))
    }

    pub(crate) fn opt_named<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.opt_str(key)?
            .map(|text| {
                serde_json::from_value(serde_json::Value::String(text))
                    .map_err(|err| self.bad(key, err))
            })
            .transpose()
    }

    /// A text value holding the JSON of a `T`.
    pub(crate) fn json<T: DeserializeOwned>(&self, key: &str) -> Result<T> {
        serde_json::from_str(&self.str(key)?).map_err(|err| self.bad(key, err))
    }

    pub(crate) fn opt_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.opt_str(key)?
            .map(|text| serde_json::from_str(&text).map_err(|err| self.bad(key, err)))
            .transpose()
    }

    pub(crate) fn timestamp(&self, key: &str) -> Result<Timestamp> {
        self.i64(key).map(Timestamp::from_millis)
    }

    pub(crate) fn person(&self, key: &str) -> Result<PersonId> {
        self.parse(key)
    }

    /// The child map under `key`, if there is one.
    pub(crate) fn child_map(&self, key: &str) -> Result<Option<LoroMap>> {
        match self.map.get(key) {
            Some(ValueOrContainer::Container(Container::Map(map))) => Ok(Some(map)),
            Some(_) => Err(self.bad(key, "not a map")),
            None => Ok(None),
        }
    }

    pub(crate) fn child_list(&self, key: &str) -> Result<Option<LoroList>> {
        match self.map.get(key) {
            Some(ValueOrContainer::Container(Container::List(list))) => Ok(Some(list)),
            Some(_) => Err(self.bad(key, "not a list")),
            None => Ok(None),
        }
    }

    /// The keys of the child map under `key`, each with its row, in key order. A missing child
    /// is an empty one.
    pub(crate) fn rows(&self, key: &str) -> Result<BTreeMap<String, LoroMap>> {
        let mut rows = BTreeMap::new();
        if let Some(child) = self.child_map(key)? {
            for name in child.keys() {
                match child.get(&name) {
                    Some(ValueOrContainer::Container(Container::Map(row))) => {
                        rows.insert(name.to_string(), row);
                    }
                    _ => return Err(self.bad(key, format!("entry {name} is not a map"))),
                }
            }
        }
        Ok(rows)
    }

    /// The keys of the child map under `key`: a set stored as a map from member to `true`. A
    /// missing child is an empty set; an entry that is not `true` is malformed.
    pub(crate) fn members(&self, key: &str) -> Result<BTreeSet<String>> {
        let mut members = BTreeSet::new();
        if let Some(child) = self.child_map(key)? {
            for name in child.keys() {
                match child.get(&name) {
                    Some(ValueOrContainer::Value(LoroValue::Bool(true))) => {
                        members.insert(name.to_string());
                    }
                    _ => return Err(self.bad(key, format!("entry {name} is not true"))),
                }
            }
        }
        Ok(members)
    }

    pub(crate) fn audit(&self) -> Result<Audit> {
        Ok(Audit {
            created_at: self.timestamp("created_at")?,
            created_by: self.person("created_by")?,
            updated_at: self.timestamp("updated_at")?,
            updated_by: self.person("updated_by")?,
        })
    }

    pub(crate) fn tombstone(&self) -> Result<Option<Tombstone>> {
        match (self.opt_i64("deleted_at")?, self.opt_str("deleted_by")?) {
            (None, None) => Ok(None),
            (Some(at), Some(_)) => Ok(Some(Tombstone::new(
                Timestamp::from_millis(at),
                self.person("deleted_by")?,
            ))),
            _ => Err(self.bad(
                "deleted_at",
                "deleted_at and deleted_by must be set together",
            )),
        }
    }
}

/// Writes one entity's map.
pub(crate) struct Writer<'a> {
    map: &'a LoroMap,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(map: &'a LoroMap) -> Self {
        Self { map }
    }

    /// Sets `key`. The library records no operation when the key already holds `value`
    /// (ADR-0003), which `rewriting_what_the_document_holds_adds_no_change` checks.
    pub(crate) fn set(&self, key: &str, value: impl Into<LoroValue>) -> Result<()> {
        self.map.insert(key, value).map_err(StoreError::crdt)
    }

    /// Sets `key`, or removes it when `value` is `None`.
    pub(crate) fn set_opt(&self, key: &str, value: Option<LoroValue>) -> Result<()> {
        match value {
            Some(value) => self.set(key, value),
            None => self.clear(key),
        }
    }

    pub(crate) fn clear(&self, key: &str) -> Result<()> {
        if self.map.get(key).is_some() {
            self.map.delete(key).map_err(StoreError::crdt)?;
        }
        Ok(())
    }

    pub(crate) fn audit(&self, audit: &Audit) -> Result<()> {
        self.set("created_at", audit.created_at.as_millis())?;
        self.set("created_by", audit.created_by.to_string())?;
        self.set("updated_at", audit.updated_at.as_millis())?;
        self.set("updated_by", audit.updated_by.to_string())
    }

    pub(crate) fn tombstone(&self, tombstone: Option<&Tombstone>) -> Result<()> {
        self.set_opt(
            "deleted_at",
            tombstone.map(|t| LoroValue::from(t.deleted_at.as_millis())),
        )?;
        self.set_opt(
            "deleted_by",
            tombstone.map(|t| LoroValue::from(t.deleted_by.to_string())),
        )
    }

    /// The child map under `key`, created when absent. Peers that create it concurrently get the
    /// same container, so their later edits merge.
    pub(crate) fn child_map(&self, key: &str) -> Result<LoroMap> {
        self.map.ensure_mergeable_map(key).map_err(StoreError::crdt)
    }

    /// Makes the child map under `key` hold exactly `members`, each as `true`.
    pub(crate) fn set_members(&self, key: &str, members: &BTreeSet<String>) -> Result<()> {
        let child = self.child_map(key)?;
        let current: Vec<String> = child.keys().map(|k| k.to_string()).collect();
        for stale in current.iter().filter(|name| !members.contains(*name)) {
            child.delete(stale).map_err(StoreError::crdt)?;
        }
        for member in members {
            Writer::new(&child).set(member, true)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use loro::LoroDoc;

    use super::*;

    fn row(doc: &LoroDoc) -> LoroMap {
        doc.get_map("row")
    }

    fn reason(err: StoreError) -> String {
        match err {
            StoreError::Malformed { reason, .. } => reason,
            other => panic!("expected Malformed, got {other:?}"),
        }
    }

    #[test]
    fn an_optional_scalar_is_absent_for_a_missing_key_or_null_and_set_for_its_own_type() {
        let doc = LoroDoc::new();
        let map = row(&doc);
        map.insert("text", "hello").unwrap();
        map.insert("number", 7_i64).unwrap();
        map.insert("nothing", LoroValue::Null).unwrap();
        let reader = Reader::new(map, "test", "row");

        assert_eq!(reader.opt_str("text").unwrap().as_deref(), Some("hello"));
        assert_eq!(reader.opt_str("missing").unwrap(), None);
        assert_eq!(reader.opt_str("nothing").unwrap(), None);
        assert_eq!(reader.opt_i64("number").unwrap(), Some(7));
        assert_eq!(reader.opt_i64("missing").unwrap(), None);
        assert_eq!(reader.opt_i64("nothing").unwrap(), None);
    }

    #[test]
    fn an_optional_scalar_of_another_type_is_malformed() {
        let doc = LoroDoc::new();
        let map = row(&doc);
        map.insert("number", 7_i64).unwrap();
        map.insert("text", "hello").unwrap();
        let reader = Reader::new(map, "test", "row");

        assert_eq!(
            reason(reader.opt_str("number").unwrap_err()),
            "number: not text"
        );
        assert_eq!(
            reason(reader.opt_i64("text").unwrap_err()),
            "text: not an integer"
        );
    }

    #[test]
    fn an_optional_scalar_held_by_a_child_container_is_malformed_not_absent() {
        let doc = LoroDoc::new();
        let map = row(&doc);
        map.insert_container("as_map", LoroMap::new()).unwrap();
        map.insert_container("as_list", LoroList::new()).unwrap();
        let reader = Reader::new(map, "test", "row");

        for key in ["as_map", "as_list"] {
            assert_eq!(
                reason(reader.opt_str(key).unwrap_err()),
                format!("{key}: not text")
            );
            assert_eq!(
                reason(reader.opt_i64(key).unwrap_err()),
                format!("{key}: not an integer")
            );
        }
    }

    #[test]
    fn a_required_value_held_by_a_child_container_is_a_wrong_shape_not_missing() {
        let doc = LoroDoc::new();
        let map = row(&doc);
        map.insert_container("held", LoroMap::new()).unwrap();
        let reader = Reader::new(map, "test", "row");

        assert_eq!(reason(reader.str("held").unwrap_err()), "held: not text");
        assert_eq!(
            reason(reader.i64("held").unwrap_err()),
            "held: not an integer"
        );
        assert_eq!(
            reason(reader.bool("held").unwrap_err()),
            "held: not a boolean"
        );
        assert_eq!(
            reason(reader.value("held", "not a list").unwrap_err()),
            "held: not a list"
        );
        assert_eq!(reader.value("missing", "not a list").unwrap(), None);
    }

    #[test]
    fn a_set_reads_its_true_entries_and_a_missing_child_is_empty() {
        let doc = LoroDoc::new();
        let map = row(&doc);
        let set = map.insert_container("set", LoroMap::new()).unwrap();
        set.insert("b", true).unwrap();
        set.insert("a", true).unwrap();
        let reader = Reader::new(map, "test", "row");

        let members: Vec<String> = reader.members("set").unwrap().into_iter().collect();
        assert_eq!(members, ["a", "b"]);
        assert!(reader.members("missing").unwrap().is_empty());
    }

    #[test]
    fn a_set_entry_that_is_not_true_is_malformed() {
        for wrong in ["false", "text", "null", "container"] {
            let doc = LoroDoc::new();
            let map = row(&doc);
            let set = map.insert_container("set", LoroMap::new()).unwrap();
            set.insert("ok", true).unwrap();
            match wrong {
                "false" => set.insert("m", false).unwrap(),
                "text" => set.insert("m", "true").unwrap(),
                "null" => set.insert("m", LoroValue::Null).unwrap(),
                _ => {
                    set.insert_container("m", LoroMap::new()).unwrap();
                }
            }
            let reader = Reader::new(map, "test", "row");
            assert_eq!(
                reason(reader.members("set").unwrap_err()),
                "set: entry m is not true",
                "{wrong}"
            );
        }
    }
}
