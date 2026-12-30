//! The web requests of the bridges. One place, so that all of them keep the same rules: no
//! redirects (the token would go along), https outside this computer, a time limit, a limit on the
//! answer, and errors that name neither the address nor the token.

use serde_json::Value;
use std::time::Duration;
use zeroize::Zeroizing;

const MOST: usize = 2 * 1024 * 1024;

/// Why the service did not do it.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Failure {
    /// The token is wrong or not allowed to do this. Trying again changes nothing.
    Refused(String),
    /// Too fast: wait this long.
    Wait(Duration),
    Other(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Refused(why) | Failure::Other(why) => f.write_str(why),
            Failure::Wait(time) => write!(f, "it asked to wait {} seconds", time.as_secs()),
        }
    }
}

/// A service address the person or a table gave: https, or plain http on this computer only.
pub(crate) fn checked_base(text: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(text.trim()).map_err(|_| "That is not a web address.")?;
    let host = url.host_str().ok_or("That is not a web address.")?;
    let local = host == "localhost" || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if url.scheme() != "https" && !(url.scheme() == "http" && local) {
        return Err("The address has to start with https://.".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err("The address may only hold a server and a path.".into());
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// The server a base address leads to, as the person is told it.
pub(crate) fn host_of(base: &str) -> String {
    reqwest::Url::parse(base).ok().and_then(|url| Some(match url.port() {
        Some(port) => format!("{}:{port}", url.host_str()?),
        None => url.host_str()?.to_owned(),
    })).unwrap_or_default()
}

/// One part of a path, so that an id from outside cannot leave its place in it.
pub(crate) fn part(text: &str) -> String {
    text.bytes().map(|byte| match byte {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'~' => (byte as char).to_string(),
        _ => format!("%{byte:02X}"),
    }).collect()
}

/// One service with the token that signs in to it.
#[derive(Clone)]
pub(super) struct Service {
    client: reqwest::Client,
    pub base: String,
    /// "Bearer", "Bot", or "" where the token is part of the address.
    scheme: &'static str,
    pub token: Zeroizing<String>,
    pub name: &'static str,
}

impl Service {
    pub fn new(name: &'static str, base: &str, scheme: &'static str, token: Zeroizing<String>) -> Result<Self, String> {
        let base = checked_base(base)?;
        let mut client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
            // Discord only talks to programs that call themselves a bot in this form.
            .user_agent(if scheme == "Bot" { concat!("DiscordBot (consilium, ", env!("CARGO_PKG_VERSION"), ")") } else { "Consilium" }).connect_timeout(Duration::from_secs(15));
        if base.starts_with("http://") {
            client = client.no_proxy();
        }
        Ok(Self { client: client.build().map_err(|_| "The web client could not be started.")?, base, scheme, token, name })
    }

    pub async fn ask(&self, method: reqwest::Method, path: &str, query: &[(&str, String)], body: Option<Value>, limit: Duration) -> Result<Value, Failure> {
        let mut request = self.client.request(method, format!("{}{path}", self.base)).query(query).timeout(limit);
        if !self.scheme.is_empty() {
            let mut value = reqwest::header::HeaderValue::from_str(&format!("{} {}", self.scheme, self.token.as_str()))
                .map_err(|_| Failure::Refused("The token has characters no token has.".into()))?;
            value.set_sensitive(true);
            request = request.header(reqwest::header::AUTHORIZATION, value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = request.send().await.map_err(|error| Failure::Other(if error.is_timeout() { format!("{} did not answer in time.", self.name) }
            else { format!("{} cannot be reached.", self.name) }))?;
        let status = answer.status();
        let header_wait = answer.headers().get("retry-after").and_then(|value| value.to_str().ok()).and_then(|value| value.parse::<f64>().ok());
        let bytes = crate::web_answer::bytes(answer, MOST).await.map_err(|why| Failure::Other(format!("{}: {why}.", self.name)))?;
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            return if body.is_null() { Err(Failure::Other(format!("{} sent an answer that cannot be read.", self.name))) } else { Ok(body) };
        }
        let said: String = ["description", "message", "error"].iter().find_map(|field| body[*field].as_str()).unwrap_or_default()
            .replace(self.token.as_str(), "[token]").chars().filter(|c| !c.is_control()).take(160).collect();
        let said = crate::redact::scrub(&said);
        match status.as_u16() {
            429 => {
                let wait = body["parameters"]["retry_after"].as_f64().or_else(|| body["retry_after"].as_f64())
                    .or_else(|| body["retry_after_ms"].as_f64().map(|ms| ms / 1000.0)).or(header_wait).unwrap_or(5.0);
                Err(Failure::Wait(Duration::from_secs_f64(wait.clamp(1.0, 600.0))))
            }
            401 | 403 | 404 | 409 => Err(Failure::Refused(format!("{} refused (HTTP {}): {said}", self.name, status.as_u16()))),
            code => Err(Failure::Other(format!("{} answered with HTTP {code}: {said}", self.name))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_only_goes_out_encrypted_or_stays_on_this_computer() {
        assert_eq!(checked_base(" https://matrix.example.org/ ").unwrap(), "https://matrix.example.org");
        assert!(checked_base("http://127.0.0.1:81").is_ok() && checked_base("http://localhost:81").is_ok() && checked_base("http://[::1]:81").is_ok());
        for bad in ["http://matrix.example.org", "http://192.168.1.4", "http://localhost.example.org", "ftp://example.org", "https://user@example.org", "https://example.org/?a=b", "matrix.example.org", ""] {
            assert!(checked_base(bad).is_err(), "{bad}");
        }
        assert_eq!(host_of("https://matrix.example.org/base"), "matrix.example.org");
        assert_eq!(part("!a/../b:c?d"), "%21a%2F%2E%2E%2Fb%3Ac%3Fd");
    }
}
