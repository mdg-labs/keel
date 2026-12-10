//! The command and query layer: the only public API for data. Every client (desktop app, CLI,
//! MCP server) goes through this crate.

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_named_as_documented() {
        assert_eq!(env!("CARGO_PKG_NAME"), "keel-core");
    }
}
