//! Waits for the next connection to a listener, without spinning when there cannot be one.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};

/// After a failed `accept`. Out of open files, it fails again at once until one is closed.
const PAUSE: Duration = Duration::from_millis(100);

pub(crate) async fn next_connection(listener: &TcpListener) -> (TcpStream, SocketAddr) {
    next_from(|| listener.accept()).await
}

async fn next_from<T, F: Future<Output = io::Result<T>>>(mut accept: impl FnMut() -> F) -> T {
    let mut said = false;
    loop {
        match accept().await {
            Ok(connection) => return connection,
            Err(error) => {
                if !std::mem::replace(&mut said, true) {
                    eprintln!("a connection could not be accepted: {error}");
                }
                tokio::time::sleep(PAUSE).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_listener_that_cannot_accept_pauses_and_then_goes_on() {
        let mut tries = 0;
        let started = std::time::Instant::now();
        let connection = next_from(|| {
            tries += 1;
            let answer = if tries < 4 { Err(io::Error::other("too many open files")) } else { Ok(tries) };
            std::future::ready(answer)
        }).await;
        assert_eq!(connection, 4);
        assert!(started.elapsed() >= 3 * PAUSE, "it tried again at once");
    }

    #[tokio::test]
    async fn a_working_listener_is_answered() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let caller = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        assert_eq!(next_connection(&listener).await.1, caller.local_addr().unwrap());
    }
}
