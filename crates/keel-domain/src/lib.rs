//! Entities, IDs, validation, and workflow and field rules. Pure logic with no I/O, and the
//! only keel crate with no keel dependencies.

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-domain");
    }
}
