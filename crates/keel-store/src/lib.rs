//! The CRDT document and its persistence: schema version, migrations and content-addressed
//! attachments. Depends on `keel-domain` only.

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-store");
    }
}
