use haopaper_literature::oxr::OxrClient;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Read a whole request (headers plus body) so the response is not sent while the
/// client is still writing, which would truncate it.
fn read_request(stream: &mut std::net::TcpStream) {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    let header_end = loop {
        let count = stream.read(&mut buffer).unwrap_or(0);
        if count == 0 {
            return;
        }
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break index + 4;
        }
    };
    let size = String::from_utf8_lossy(&bytes[..header_end])
        .lines()
        .find_map(|line| {
            line.to_lowercase()
                .strip_prefix("content-length:")
                .and_then(|value| value.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);
    while bytes.len() < header_end + size {
        let count = stream.read(&mut buffer).unwrap_or(0);
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
}

/// The live failure: OXR answers 502 twice, then succeeds. A transient gateway error
/// must be retried rather than failing the paper (and upstream, the parse stage).
#[tokio::test]
async fn poll_task_retries_transient_gateway_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let server = std::thread::spawn(move || {
        let mut served = 0;
        while served < 3 {
            let Ok((mut stream, _)) = listener.accept() else { break };
            read_request(&mut stream);
            let (status, body): (&str, String) = if served < 2 {
                ("502 Bad Gateway", "{\"error\":\"upstream down\"}".to_owned())
            } else {
                (
                    "200 OK",
                    "{\"code\":0,\"data\":{\"status\":\"success\",\"result\":{\"outputs\":{\"markdown\":\"# Done\\n\\nBody text long enough for the gate.\"}}}}".to_owned(),
                )
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            let _ = stream.flush();
            served += 1;
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let client = OxrClient::new_with_proxy(&base, None).unwrap();
    let poll = client
        .poll_task("task-1", "token")
        .await
        .expect("瞬时错误应重试并最终成功");
    assert_eq!(poll.status, "success");
    assert_eq!(hits.load(Ordering::SeqCst), 3, "502 重试两次后第三次成功");
    drop(client);
    server.join().unwrap();
}

/// A business error (HTTP 200, code != 0) is not transient: it must fail on the first
/// try instead of burning the retry budget on a bad task id.
#[tokio::test]
async fn poll_task_does_not_retry_a_business_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let server = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        read_request(&mut stream);
        let body = "{\"code\":1,\"message\":\"bad task id\"}";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
        let _ = stream.flush();
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let client = OxrClient::new_with_proxy(&base, None).unwrap();
    let error = client.poll_task("missing", "token").await.unwrap_err();
    assert!(error.to_string().contains("bad task id"), "{error}");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "业务错误不重试");
    drop(client);
    server.join().unwrap();
}

/// 502/503/504 and timeouts join the transient set; 401 and business errors do not.
#[test]
fn transient_statuses_are_recognised() {
    for message in [
        "OXR 服务请求失败（HTTP 502）",
        "OXR 服务请求失败（HTTP 503）",
        "OXR 服务请求失败（HTTP 504）",
        "无法读取 OXR 任务状态：operation timed out",
    ] {
        assert!(
            haopaper_literature::oxr::is_transient_oxr_message(message),
            "{message} 应视为瞬时错误"
        );
    }
    assert!(!haopaper_literature::oxr::is_transient_oxr_message("OXR 服务请求失败（HTTP 401）"));
    assert!(!haopaper_literature::oxr::is_transient_oxr_message(
        "OXR 返回业务错误（code=1）：no such task"
    ));
    // The retry budget stays bounded so a hard outage cannot stall the pipeline.
    assert_eq!(haopaper_literature::oxr::OXR_MAX_ATTEMPTS, 3);
}
