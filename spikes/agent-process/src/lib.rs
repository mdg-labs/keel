//! ADR-0012 spike: the process model for the CLI and MCP server, on Windows.
//!
//! Option A: `host` owns the workspace and serves a named pipe (`pipe`); `client` talks to it.
//! Option B: `peer` opens the workspace folder itself as its own CRDT peer (`workspace`) and writes
//! its own update log (`log`); `host` picks other peers' logs up by polling.

pub mod log;
pub mod pipe;
pub mod proc;
pub mod winsec;
pub mod workspace;

pub fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

pub fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}
