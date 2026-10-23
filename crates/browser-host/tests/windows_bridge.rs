#![cfg(windows)]
use haopaper_browser_host::*;
use serde_json::json;
use std::process::{Command, Stdio};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn windows_host_bridges_native_frames_without_starting_the_desktop() {
    let root = tempfile::tempdir().unwrap();
    let workspace = haopaper_domain::new_id();
    let name = windows::pipe_name(&workspace).unwrap();
    let host = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("haopaper-browser-host.exe");
    let desktop = std::env::current_exe().unwrap();
    let id = "abcdefghijklmnopabcdefghijklmnop";
    let registration = Registration {
        desktop_executable: desktop,
        host_executable: host.clone(),
        chromium_ids: vec![id.into()],
        firefox_ids: vec![FIREFOX_ID.into()],
    };
    save(&root.path().join("registration.json"), &registration).unwrap();
    save(
        &root.path().join("active.json"),
        &BridgeLocation {
            pipe_name: name.clone(),
            workspace_id: workspace,
            process_id: std::process::id(),
        },
    )
    .unwrap();
    let mut server = windows::create_server(&name, true).unwrap();
    let server_task = tokio::spawn(async move {
        server.connect().await.unwrap();
        windows::verify_client(&server, &host).unwrap();
        let hello = read_frame_async(&mut server).await.unwrap().unwrap();
        assert_eq!(hello["extension_id"], id);
        write_frame_async(
            &mut server,
            &json!({"version":1,"kind":"hello_ack","ready":true,"message":"真实 Windows 管道连接"}),
        )
        .await
        .unwrap();
        let receipt = read_frame_async(&mut server).await.unwrap().unwrap();
        assert_eq!(receipt["kind"], "receipt");
        write_frame_async(
            &mut server,
            &json!({"version":1,"kind":"ack","id":receipt["id"]}),
        )
        .await
        .unwrap();
    });
    let mut child = Command::new(&registration.host_executable)
        .arg(format!("chrome-extension://{id}/"))
        .env("HAOPAPER_BROWSER_CONFIG_DIR", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    write_frame(&mut input,&json!({"version":1,"kind":"hello","extension_id":id,"session_id":haopaper_domain::new_id(),"profile_id":haopaper_domain::new_id()})).unwrap();
    let ack = read_frame(&mut output).unwrap().unwrap();
    assert_eq!(ack["ready"], true);
    let request = haopaper_domain::new_id();
    write_frame(
        &mut input,
        &json!({"version":1,"kind":"receipt","id":request,"state":"completed"}),
    )
    .unwrap();
    assert_eq!(read_frame(&mut output).unwrap().unwrap()["id"], request);
    drop(input);
    server_task.await.unwrap();
    assert!(child.wait().unwrap().success());
    // No server is listening now. The host reports unavailable and exits; it does
    // not spawn the desktop executable declared in the registration.
    let mut child = Command::new(&registration.host_executable)
        .arg(format!("chrome-extension://{id}/"))
        .env("HAOPAPER_BROWSER_CONFIG_DIR", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    write_frame(&mut input,&json!({"version":1,"kind":"hello","extension_id":id,"session_id":haopaper_domain::new_id(),"profile_id":haopaper_domain::new_id()})).unwrap();
    assert_eq!(
        read_frame(&mut child.stdout.take().unwrap())
            .unwrap()
            .unwrap()["ready"],
        false
    );
    drop(input);
    assert!(child.wait().unwrap().success());
}
