//! Reads a web answer to its end, and no further than an answer to that question can be long.
//!
//! An answer that broke off is never taken for an empty one, and a server that sends without end
//! does not fill the memory. The clients stay with their callers; their settings differ on purpose.

use serde::de::DeserializeOwned;

/// Far more than any list, status or reply that is asked for here.
pub(crate) const MOST: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub(crate) enum Unread {
    Broken(reqwest::Error),
    TooLarge,
    /// It came whole, and is not what was asked for.
    Unreadable(serde_json::Error),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unread::Broken(error) if error.is_timeout() => f.write_str("the reply timed out before it was complete"),
            Unread::Broken(_) => f.write_str("the reply broke off"),
            Unread::TooLarge => f.write_str("the reply was far too large"),
            Unread::Unreadable(error) => write!(f, "the reply could not be read: {error}"),
        }
    }
}

pub(crate) async fn bytes(mut response: reqwest::Response, most: usize) -> Result<Vec<u8>, Unread> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Unread::Broken)? {
        if body.len() + chunk.len() > most {
            return Err(Unread::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(crate) async fn text(response: reqwest::Response) -> Result<String, Unread> {
    Ok(String::from_utf8_lossy(&bytes(response, MOST).await?).into_owned())
}

/// The text of an answer whose status already says it is a refusal. That is what counts, so when
/// the text cannot be read, why not stands in its place.
pub(crate) async fn refusal(response: reqwest::Response) -> String {
    text(response).await.unwrap_or_else(|why| why.to_string())
}

pub(crate) async fn json<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, Unread> {
    serde_json::from_slice(&bytes(response, MOST).await?).map_err(Unread::Unreadable)
}

#[cfg(test)]
#[path = "web_answer_tests.rs"]
pub(crate) mod tests;
