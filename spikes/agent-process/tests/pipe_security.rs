//! Option A's pipe: only the current user may open it, a connection must present the token first,
//! and the host does not start on a pipe name another process already serves.

use keel_agent_process_spike::pipe::{self, PipeClient, PipeServer};
use keel_agent_process_spike::proc::{Spawned, TempDir};
use keel_agent_process_spike::winsec::{current_user_sid, dacl_sddl};
use keel_agent_process_spike::workspace::{create_fixture, PeerChoice, Workspace};
use keel_crdt_spike::fixture::Scale;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const STEP: Duration = Duration::from_secs(60);

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn start_host(dir: &Path, name: &str) -> Spawned {
    let mut host = Spawned::start(
        Path::new(env!("CARGO_BIN_EXE_host")),
        &[
            "--ws".to_string(),
            dir.display().to_string(),
            "--pipe".to_string(),
            name.to_string(),
            "--peer".to_string(),
            "100".to_string(),
        ],
    )
    .unwrap();
    host.expect("ready", STEP).unwrap();
    host
}

fn refused(result: std::io::Result<Value>) -> bool {
    match result {
        Ok(resp) => resp["ok"] == json!(false) && resp["error"] == json!("unauthorized"),
        Err(_) => true,
    }
}

#[test]
fn a_connection_without_the_token_is_refused() {
    let dir = TempDir::new("pipe-token");
    let probe = create_fixture(dir.path(), &Scale::small(), 7)
        .unwrap()
        .probe;
    let original = Workspace::open(dir.path(), &PeerChoice::Fixed(90), "t", "t")
        .unwrap()
        .0
        .read_title(&probe)
        .unwrap();
    let name = pipe::unique_name("token");
    let _host = start_host(dir.path(), &name);
    let rt = rt();
    let write = json!({"op": "write", "id": probe, "value": "written without the token"});

    let mut anonymous = rt
        .block_on(PipeClient::connect(&name, None, Duration::from_secs(5)))
        .unwrap();
    assert!(refused(rt.block_on(anonymous.request(&write))));
    assert!(
        rt.block_on(anonymous.request(&write)).is_err(),
        "the refused connection is closed"
    );

    let wrong = rt.block_on(PipeClient::connect(
        &name,
        Some("not the token"),
        Duration::from_secs(5),
    ));
    assert!(wrong.is_err(), "wrong token accepted");

    let token = std::fs::read_to_string(pipe::token_path(dir.path())).unwrap();
    let mut ok = rt
        .block_on(PipeClient::connect(
            &name,
            Some(&token),
            Duration::from_secs(5),
        ))
        .unwrap();
    let read = json!({"op": "read", "id": probe});
    assert_eq!(
        rt.block_on(ok.request(&read)).unwrap()["value"],
        json!(original)
    );
    let resp = rt
        .block_on(ok.request(&json!({"op": "write", "id": probe, "value": "with the token"})))
        .unwrap();
    assert_eq!(resp["ok"], json!(true), "{resp}");
    assert_eq!(
        rt.block_on(ok.request(&read)).unwrap()["value"],
        json!("with the token")
    );
}

#[test]
fn every_pipe_instance_grants_the_current_user_only() {
    let rt = rt();
    let _guard = rt.enter();
    let (server, first) = PipeServer::create(&pipe::unique_name("dacl")).unwrap();
    let second = server.next_instance().unwrap();
    let expected = format!("D:P(A;;FA;;;{})", current_user_sid().unwrap());
    for instance in [&first, &second] {
        let sddl = dacl_sddl(instance).unwrap();
        assert_eq!(sddl, expected);
    }
}

#[test]
fn the_host_does_not_start_on_a_pipe_name_already_in_use() {
    let dir = TempDir::new("pipe-squat");
    create_fixture(dir.path(), &Scale::small(), 7).unwrap();
    let name = pipe::unique_name("squat");
    let rt = rt();
    let _guard = rt.enter();
    let (_server, _taken) = PipeServer::create(&name).unwrap();

    let mut host = Spawned::start(
        Path::new(env!("CARGO_BIN_EXE_host")),
        &[
            "--ws".to_string(),
            dir.path().display().to_string(),
            "--pipe".to_string(),
            name.clone(),
        ],
    )
    .unwrap();
    let out = host.finish(STEP).unwrap();
    assert!(!out.status.success());
    assert!(
        out.lines.iter().any(|l| l.contains("create pipe")),
        "{:?}",
        out.lines
    );
}
