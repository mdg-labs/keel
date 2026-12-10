//! The rebuildable SQLite index: schema, rebuild, incremental update, queries and full-text
//! search. Depends on `keel-domain` only.

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-index");
    }
}
