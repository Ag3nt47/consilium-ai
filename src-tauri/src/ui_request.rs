//! Disk access and contended engine locks must not run on the native window thread.

pub async fn blocking<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let asked = std::time::Instant::now();
    tauri::async_runtime::spawn_blocking(move || crate::step_times::timed(asked, operation))
        .await
        .map_err(|error| format!("Background request failed: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::blocking;
    use std::sync::mpsc;
    use std::time::Duration;

    #[tokio::test(flavor = "current_thread")]
    async fn a_waiting_reader_leaves_the_request_runtime_responsive() {
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, waiting) = mpsc::channel();
        let request = tokio::spawn(blocking(move || {
            let _ = started.send(());
            waiting
                .recv_timeout(Duration::from_secs(2))
                .map_err(|error| error.to_string())?;
            Ok(42)
        }));
        ready.await.unwrap();
        tokio::task::yield_now().await;
        assert!(
            !request.is_finished(),
            "the request thread was held until the reader timed out"
        );
        release.send(()).unwrap();
        assert_eq!(request.await.unwrap().unwrap(), 42);
    }

    #[tokio::test]
    async fn a_reader_error_is_returned_to_the_caller() {
        let result = blocking(|| Err::<(), _>("conversation unavailable".to_string())).await;
        assert_eq!(result.unwrap_err(), "conversation unavailable");
    }
}
