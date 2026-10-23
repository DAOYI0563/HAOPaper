use haopaper_domain::ServiceConfig;
use haopaper_literature::search::PaperSearchService;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
};

#[tokio::test]
async fn rate_limit_is_shared_across_clients_and_returns_a_wait_receipt() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 4096];
        let _ = stream.read(&mut buffer).unwrap();
        stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 60\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let service = ServiceConfig {
        id: "crossref".into(),
        kind: "crossref".into(),
        name: "local rate fixture".into(),
        base_url: base,
        credential_ref: None,
        enabled: true,
        options: BTreeMap::new(),
    };
    let first = PaperSearchService::new(vec![service.clone()], BTreeMap::new()).unwrap();
    let traces = first.search("known query", &["crossref".into()], 1).await;
    assert_eq!(traces[0].state, "waiting");
    assert_eq!(traces[0].retry_after_seconds, Some(60));
    assert!(traces[0].papers.is_empty());
    server.join().unwrap();
    // The listener is closed: a second client must honor the shared cooldown instead
    // of producing a connection error or a false empty scientific result.
    let second = PaperSearchService::new(vec![service], BTreeMap::new()).unwrap();
    let traces = second
        .search("different query", &["crossref".into()], 1)
        .await;
    assert_eq!(traces[0].state, "waiting");
    assert!(traces[0].retry_after_seconds.unwrap() >= 59);
}
