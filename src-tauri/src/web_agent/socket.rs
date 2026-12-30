//! The small part of the WebSocket protocol (RFC 6455) that talking to a browser on this computer
//! needs: one connection to a loopback address, text messages out, text messages in.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

/// The largest message taken: a picture of a long page is a few megabytes.
const MOST: usize = 64 * 1024 * 1024;

/// Opens the connection. `path` is what the browser wrote down for its own controller.
pub async fn connect(port: u16, path: &str) -> std::io::Result<TcpStream> {
    let refused = |why: &str| std::io::Error::other(why.to_owned());
    if !path.starts_with('/') || path.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(refused("the browser gave an address that is not one"));
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
    stream.set_nodelay(true)?;
    use base64::Engine as _;
    let key = base64::engine::general_purpose::STANDARD.encode(uuid::Uuid::new_v4().as_bytes());
    // No Origin line: a browser refuses its control connection to anything that names a page.
    stream.write_all(format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    ).as_bytes()).await?;
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() > 8192 { return Err(refused("the browser's answer was not understood")) }
        answer.push(stream.read_u8().await?);
    }
    if answer.starts_with(b"HTTP/1.1 101") { Ok(stream) } else { Err(refused("the browser refused the connection")) }
}

async fn frame(out: &mut (impl AsyncWrite + Unpin), kind: u8, body: &[u8]) -> std::io::Result<()> {
    let mut head = vec![0x80 | kind];
    match body.len() {
        short @ 0..=125 => head.push(0x80 | short as u8),
        middle @ 126..=65_535 => { head.push(0x80 | 126); head.extend((middle as u16).to_be_bytes()); }
        long => { head.push(0x80 | 127); head.extend((long as u64).to_be_bytes()); }
    }
    let mask: [u8; 4] = uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap_or_default();
    head.extend(mask);
    head.extend(body.iter().enumerate().map(|(at, byte)| byte ^ mask[at % 4]));
    out.write_all(&head).await
}

pub async fn send(out: &mut (impl AsyncWrite + Unpin), text: &str) -> std::io::Result<()> {
    frame(out, 1, text.as_bytes()).await
}

/// Answers a ping with what it carried.
pub async fn pong(out: &mut (impl AsyncWrite + Unpin), body: &[u8]) -> std::io::Result<()> {
    frame(out, 10, body).await
}

#[derive(Debug, PartialEq)]
pub enum Message { Text(String), Ping(Vec<u8>), Closed }

/// The next whole message. One sent in parts is put together.
pub async fn receive(from: &mut (impl AsyncRead + Unpin), parts: &mut Vec<u8>) -> std::io::Result<Message> {
    loop {
        let (first, second) = (from.read_u8().await?, from.read_u8().await?);
        let length = match second & 0x7f {
            126 => from.read_u16().await? as usize,
            127 => usize::try_from(from.read_u64().await?).unwrap_or(usize::MAX),
            short => short as usize,
        };
        if length.saturating_add(parts.len()) > MOST { return Err(std::io::Error::other("the browser sent too much at once")) }
        let mask = if second & 0x80 != 0 { Some([from.read_u8().await?, from.read_u8().await?, from.read_u8().await?, from.read_u8().await?]) } else { None };
        let mut body = vec![0; length];
        from.read_exact(&mut body).await?;
        if let Some(mask) = mask { for (at, byte) in body.iter_mut().enumerate() { *byte ^= mask[at % 4]; } }
        match first & 0x0f {
            8 => return Ok(Message::Closed),
            9 => return Ok(Message::Ping(body)),
            10 => continue,
            _ => parts.extend(body),
        }
        if first & 0x80 != 0 {
            return Ok(Message::Text(String::from_utf8_lossy(&std::mem::take(parts)).into_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn messages_of_every_size_arrive_whole_and_masked() {
        for size in [0, 125, 126, 65_535, 65_536, 200_000] {
            let text = "é".repeat(size / 2) + &"x".repeat(size % 2);
            let mut wire = Vec::new();
            send(&mut wire, &text).await.unwrap();
            assert!(wire[1] & 0x80 != 0, "a client always masks");
            assert_eq!(receive(&mut wire.as_slice(), &mut Vec::new()).await.unwrap(), Message::Text(text));
        }
    }

    #[tokio::test]
    async fn parts_are_joined_and_a_ping_between_them_is_seen() {
        let wire = [&[0x01, 3][..], b"one", &[0x89, 2], b"hi", &[0x80, 3], b"two", &[0x88, 0]].concat();
        let (mut from, mut parts) = (wire.as_slice(), Vec::new());
        assert_eq!(receive(&mut from, &mut parts).await.unwrap(), Message::Ping(b"hi".to_vec()));
        assert_eq!(receive(&mut from, &mut parts).await.unwrap(), Message::Text("onetwo".into()));
        assert_eq!(receive(&mut from, &mut parts).await.unwrap(), Message::Closed);
        let huge = [&[0x81, 127][..], &u64::MAX.to_be_bytes()].concat();
        assert!(receive(&mut huge.as_slice(), &mut Vec::new()).await.is_err(), "no memory is taken on the sender's word");
    }
}
