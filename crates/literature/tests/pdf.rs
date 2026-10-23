use haopaper_literature::pdf::{PdfCandidate, PdfDiscovery, download_pdf};
use std::{
    io::{Read, Write},
    net::TcpListener,
};

#[tokio::test]
async fn pdf_fetch_skips_login_html_follows_relative_redirect_and_preserves_source_receipts() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for response in [
            "HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>",
            "HTTP/1.1 302 Found\r\nLocation: /paper.pdf\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: close\r\n\r\n%PDF-1.7\n%%EOF\n",
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = [0u8; 4096];
            let n = stream.read(&mut bytes).unwrap();
            assert!(
                !String::from_utf8_lossy(&bytes[..n])
                    .to_lowercase()
                    .contains("authorization:")
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("paper.pdf");
    let discovery = PdfDiscovery {
        candidates: vec![
            PdfCandidate {
                source: "publisher".into(),
                url: format!("{base}/login"),
            },
            PdfCandidate {
                source: "repository".into(),
                url: format!("{base}/redirect"),
            },
        ],
        attempts: vec![],
    };
    let result = download_pdf(&discovery, &path, 1024).await.unwrap();
    assert_eq!(result.attempts[0].state, "failed");
    assert_eq!(result.attempts[1].state, "downloaded");
    assert_eq!(result.identity_state, "metadata_verified_content_pending");
    assert_eq!(std::fs::read(path).unwrap(), b"%PDF-1.7\n%%EOF\n");
    server.join().unwrap();
}

#[tokio::test]
async fn failed_or_oversized_download_never_publishes_a_pdf() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = [0u8; 2048];
        let _ = stream.read(&mut bytes).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("paper.pdf");
    let discovery = PdfDiscovery {
        candidates: vec![PdfCandidate {
            source: "fixture".into(),
            url: format!("{base}/paper"),
        }],
        attempts: vec![],
    };
    assert!(download_pdf(&discovery, &path, 1024).await.is_err());
    assert!(!path.exists());
    assert!(!path.with_extension("download-partial").exists());
    server.join().unwrap();
}
