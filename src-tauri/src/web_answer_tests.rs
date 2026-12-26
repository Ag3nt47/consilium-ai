use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Answers every request with `head` and `body`, then closes or, with `endless`, sends the body
/// again and again, though not for ever: a lost limit must fail a test, not fill the memory.
pub(crate) async fn serve(head: &'static str, body: &'static [u8], endless: bool) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut asked = Vec::new();
                while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
                    match socket.read_buf(&mut asked).await {
                        Ok(1..) => {}
                        _ => return,
                    }
                }
                let _ = socket.write_all(format!("HTTP/1.1 {head}\r\nconnection: close\r\n\r\n").as_bytes()).await;
                for _ in 0..if endless { 10_000 } else { 1 } {
                    if socket.write_all(body).await.is_err() {
                        break;
                    }
                }
                // Said and read to the end, so no reset takes back what was already sent.
                let _ = socket.shutdown().await;
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), socket.read_to_end(&mut Vec::new())).await;
            });
        }
    });
    base
}

/// The start of an answer that promised to be longer.
pub(crate) const BROKEN_OFF: &str = "200 OK\r\ncontent-type: application/json\r\ncontent-length: 5000";

async fn get(base: &str) -> reqwest::Response {
    reqwest::Client::builder().no_proxy().build().unwrap().get(base).send().await.unwrap()
}

#[tokio::test]
async fn an_answer_that_breaks_off_is_an_error_and_not_an_empty_one() {
    let base = serve(BROKEN_OFF, b"{\"choices\":[", false).await;
    assert_eq!(text(get(&base).await).await.unwrap_err().to_string(), "the reply broke off");
    assert!(matches!(json::<serde_json::Value>(get(&base).await).await, Err(Unread::Broken(_))));
    assert_eq!(refusal(get(&base).await).await, "the reply broke off");
}

#[tokio::test]
async fn an_endless_answer_is_given_up_at_the_limit() {
    let base = serve("200 OK", &[b'x'; 4096], true).await;
    assert!(matches!(bytes(get(&base).await, 100_000).await, Err(Unread::TooLarge)));
}

#[tokio::test]
async fn a_whole_answer_is_read_to_its_end_and_one_that_is_something_else_is_named() {
    let base = serve("200 OK\r\ncontent-length: 11", b"{\"a\":\"\xc3\xa4\"} ", false).await;
    assert_eq!(json::<serde_json::Value>(get(&base).await).await.unwrap()["a"], "ä");
    assert_eq!(bytes(get(&base).await, 11).await.unwrap().len(), 11);
    let page = serve("200 OK", b"<html>", false).await;
    assert!(matches!(json::<serde_json::Value>(get(&page).await).await, Err(Unread::Unreadable(_))));
}
