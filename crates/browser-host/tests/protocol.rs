use haopaper_browser_host::*;
use serde_json::json;
use std::io::{Cursor, Read};

struct Fragmented(Cursor<Vec<u8>>);
impl Read for Fragmented {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let length = bytes.len().min(1);
        self.0.read(&mut bytes[..length])
    }
}

#[test]
fn native_frames_use_utf8_byte_length_and_survive_fragmentation() {
    let value = json!({"version":1,"text":"中文与数学 𝛼"});
    let mut bytes = vec![];
    write_frame(&mut bytes, &value).unwrap();
    assert_eq!(
        u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize,
        bytes.len() - 4
    );
    let mut reader = Fragmented(Cursor::new(bytes));
    assert_eq!(read_frame(&mut reader).unwrap(), Some(value));
    assert!(read_frame(&mut reader).unwrap().is_none());
    assert!(read_frame(&mut Cursor::new(vec![1, 0])).is_err());
    assert!(read_frame(&mut Cursor::new(((MAX_FRAME + 1) as u32).to_le_bytes())).is_err());
}

#[test]
fn caller_identity_is_checked_for_chromium_and_firefox() {
    let id = "abcdefghijklmnopabcdefghijklmnop";
    let config = Registration {
        desktop_executable: "desktop.exe".into(),
        host_executable: "host.exe".into(),
        chromium_ids: vec![id.into()],
        firefox_ids: vec![FIREFOX_ID.into()],
    };
    assert_eq!(
        config
            .caller(&[
                format!("chrome-extension://{id}/"),
                "--parent-window=0".into()
            ])
            .unwrap(),
        id
    );
    assert_eq!(
        config
            .caller(&["C:\\local\\firefox.json".into(), FIREFOX_ID.into()])
            .unwrap(),
        FIREFOX_ID
    );
    assert!(
        config
            .caller(&["chrome-extension://wrong-extension/".into()])
            .is_err()
    );
    assert!(
        config
            .caller(&[format!("chrome-extension://{id}/other-page")])
            .is_err()
    );
    assert!(
        config
            .caller(&[
                "C:\\local\\firefox.json".into(),
                "different@example.org".into()
            ])
            .is_err()
    );
}

#[tokio::test]
async fn async_transport_preserves_multiple_frames() {
    let (mut sender, mut receiver) = tokio::io::duplex(8);
    let writer = tokio::spawn(async move {
        for i in 0..8 {
            write_frame_async(&mut sender, &json!({"index":i,"text":"研究"}))
                .await
                .unwrap();
        }
    });
    for i in 0..8 {
        assert_eq!(
            read_frame_async(&mut receiver).await.unwrap().unwrap()["index"],
            i
        );
    }
    writer.await.unwrap();
    assert!(read_frame_async(&mut receiver).await.unwrap().is_none());
}
