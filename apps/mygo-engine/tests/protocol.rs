use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn workspace_requests_errors_and_exclusive_lock() {
    let root = tempfile::tempdir().unwrap();
    let launch = || {
        Command::new(env!("CARGO_BIN_EXE_haopaper-mygo-engine"))
            .args(["--data-dir", root.path().to_str().unwrap()])
            .args([
                "--credentials-dir",
                root.path().join("credentials").to_str().unwrap(),
            ])
            .args(["--resource-dir", root.path().to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut child = launch();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["ready"], true);
    assert!(!launch().wait().unwrap().success());

    for (id, version) in [("valid", 1), ("invalid-version", 999)] {
        writeln!(
            child.stdin.as_mut().unwrap(),
            "{}",
            json!({
                "id": id,
                "envelope": {"version": version, "request_id": id, "command": {"type": "workspace"}}
            })
        )
        .unwrap();
    }
    writeln!(child.stdin.as_mut().unwrap(), "{}", json!({
        "id": "unknown-command",
        "envelope": {"version": 1, "request_id": "unknown-command", "command": {"type": "does_not_exist"}}
    })).unwrap();
    let mut replies = Vec::new();
    while replies.len() < 3 {
        line.clear();
        assert!(output.read_line(&mut line).unwrap() > 0);
        let value: Value = serde_json::from_str(&line).unwrap();
        if value.get("id").is_some() {
            replies.push(value);
        }
    }
    let valid = replies.iter().find(|r| r["id"] == "valid").unwrap();
    assert!(valid["result"]["projects"].is_array());
    let invalid = replies
        .iter()
        .find(|r| r["id"] == "invalid-version")
        .unwrap();
    assert_eq!(invalid["error"]["code"], "contract_version");
    let unknown = replies
        .iter()
        .find(|r| r["id"] == "unknown-command")
        .unwrap();
    assert_eq!(unknown["error"]["code"], "invalid_request");
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}
