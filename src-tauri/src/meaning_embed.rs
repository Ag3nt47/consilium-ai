//! Asks an embedding model on this computer to turn text into vectors, for "Search by meaning".
//!
//! This is the only place that feature sends anything, and every request is held to this computer:
//! - the address must be this computer's own (127.0.0.1, ::1 or `localhost`), and `localhost` is
//!   connected to as those two addresses without being looked up;
//! - no proxy is used, whatever the environment says, and a redirect is an error, never followed;
//! - a model Ollama only passes on to its cloud is refused.
//!
//! Ollama, LM Studio and llama.cpp all answer `/v1/embeddings`. A server that does not know that
//! address is asked at Ollama's own `/api/embed` instead. Consilium downloads no model and starts
//! no server for this.

use crate::meaning_index::MAX_DIMS;
use serde::Serialize;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Where the usual servers listen when nothing was changed: Ollama, LM Studio, llama.cpp.
const USUAL: [&str; 3] = ["http://127.0.0.1:11434", "http://127.0.0.1:1234", "http://127.0.0.1:8080"];
/// Long enough for a computer without a graphics card to load the model first.
const EMBED_TIMEOUT: Duration = Duration::from_secs(120);
const LIST_TIMEOUT: Duration = Duration::from_secs(4);
/// A reply past this is not a list of vectors for the few texts that were sent.
const MAX_REPLY: usize = 16 * 1024 * 1024;
const MAX_MODELS: usize = 64;
/// Sent to see whether the model answers, how long its vectors are, and whether it is still the
/// model the index was made with. It says nothing about the person or their conversations.
pub const PROBE: &str = "A short test sentence about a walk in the hills.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbedError {
    /// Nothing answered, or not in time.
    Unreachable(String),
    /// The server said no to this request: a text too long for it, or a model it cannot run.
    Refused(String),
    /// It answered with something that is not the vectors asked for.
    Unusable(String),
}

impl std::fmt::Display for EmbedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Unreachable(text) | Self::Refused(text) | Self::Unusable(text)) = self;
        f.write_str(text)
    }
}

/// The address of a server on this computer, tidied, or why it is not one. `/v1` at the end is
/// left off, so an address copied from a chat setting works.
pub fn check_server(raw: &str) -> Result<String, String> {
    const ONLY_HERE: &str = "Search by meaning only uses a model on this computer: the address must start with http://127.0.0.1, http://[::1] or http://localhost.";
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| ONLY_HERE.to_string())?;
    if !matches!(url.scheme(), "http" | "https") || !url.host_str().is_some_and(is_this_computer) {
        return Err(ONLY_HERE.into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() || raw.len() > 200 {
        return Err("Give only the server's address, such as http://127.0.0.1:11434.".into());
    }
    let tidy = url.as_str().trim_end_matches('/');
    Ok(tidy.strip_suffix("/v1").unwrap_or(tidy).trim_end_matches('/').to_string())
}

/// Judged on the address itself. A name other than `localhost` could be looked up to anything,
/// so none is accepted, and neither is 0.0.0.0, which some systems take to mean every network.
fn is_this_computer(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

pub fn check_model(raw: &str) -> Result<String, String> {
    let model = raw.trim();
    if model.is_empty() || model.len() > 200 || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Give the model's name as its server lists it, without spaces.".into());
    }
    if is_cloud_name(model) {
        return Err(format!("{model} runs on Ollama's cloud, not on this computer, so it cannot be used here."));
    }
    Ok(model.to_string())
}

fn is_cloud_name(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

/// Whether an entry of Ollama's model list stands for a model on its cloud: it names the remote
/// computer, or it is too small to hold any weights.
fn is_cloud_entry(entry: &Value) -> bool {
    let named = |key: &str| entry[key].as_str().is_some_and(|text| !text.is_empty());
    named("remote_host") || named("remote_model") || entry["size"].as_u64().is_some_and(|size| size < 1_000_000)
        || entry["name"].as_str().is_some_and(is_cloud_name)
}

fn client() -> Result<reqwest::Client, String> {
    let here = [SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), SocketAddr::from((Ipv6Addr::LOCALHOST, 0))];
    reqwest::Client::builder()
        .user_agent("Consilium")
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs("localhost", &here)
        .connect_timeout(LIST_TIMEOUT)
        .build()
        .map_err(|e| format!("couldn't start an HTTP client: {e}"))
}

/// One model on one server, ready to be asked.
pub struct Embedder {
    server: String,
    model: String,
    client: reqwest::Client,
    /// The server did not know `/v1/embeddings`, so Ollama's own address is used from then on.
    native: AtomicBool,
}

impl Embedder {
    /// Refuses any address that is not this computer, whoever wrote it into the settings.
    pub fn new(server: &str, model: &str) -> Result<Self, String> {
        Ok(Embedder { server: check_server(server)?, model: check_model(model)?, client: client()?, native: AtomicBool::new(false) })
    }

    /// The vector for the fixed test text, after making sure the model runs on this computer.
    pub async fn probe(&self) -> Result<Vec<f32>, EmbedError> {
        if let Ok(list) = get(&self.client, &format!("{}/api/tags", self.server)).await {
            let wanted = crate::local_scout::canonical(&self.model);
            let cloud = list["models"].as_array().is_some_and(|models| models.iter().any(|entry| {
                entry["name"].as_str().is_some_and(|name| crate::local_scout::canonical(name) == wanted) && is_cloud_entry(entry)
            }));
            if cloud {
                return Err(EmbedError::Refused(format!("{} runs on Ollama's cloud, not on this computer, so nothing was sent to it.", self.model)));
            }
        }
        self.embed(&[PROBE.to_string()]).await.map(|mut vectors| vectors.remove(0))
    }

    /// One vector for each text, in order, all of the same length.
    pub async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if !self.native.load(Ordering::Relaxed) {
            let body = json!({ "model": self.model, "input": texts, "encoding_format": "float" });
            match self.post("/v1/embeddings", &body).await? {
                (200..=299, reply) => return self.vectors(&reply, texts.len()),
                // Also how Ollama says it does not have the model; its own address says so again.
                (404 | 405, _) => {}
                (status, reply) => return Err(self.refusal(status, &reply)),
            }
        }
        let body = json!({ "model": self.model, "input": texts, "truncate": true });
        match self.post("/api/embed", &body).await? {
            (200..=299, reply) => {
                self.native.store(true, Ordering::Relaxed);
                self.vectors(&reply, texts.len())
            }
            (status, reply) => Err(self.refusal(status, &reply)),
        }
    }

    async fn post(&self, route: &str, body: &Value) -> Result<(u16, Vec<u8>), EmbedError> {
        let unreachable = |e: reqwest::Error| EmbedError::Unreachable(if e.is_timeout() {
            format!("{} did not answer in time.", self.server)
        } else {
            format!("Nothing answered at {}. Start the program that runs your models (Ollama, LM Studio or llama.cpp).", self.server)
        });
        let response = self.client.post(format!("{}{route}", self.server)).json(body).timeout(EMBED_TIMEOUT).send().await.map_err(unreachable)?;
        let status = response.status().as_u16();
        read(response).await.map(|reply| (status, reply)).map_err(|error| EmbedError::Unusable(format!("{}: {error}", self.server)))
    }

    /// Why the server said no, in its own words, with any secret masked: a server may repeat the
    /// text it was given.
    fn refusal(&self, status: u16, reply: &[u8]) -> EmbedError {
        if (300..400).contains(&status) {
            return EmbedError::Refused(format!("{} answered with a redirect, which is not followed.", self.server));
        }
        let value: Value = serde_json::from_slice(reply).unwrap_or_default();
        let said = value["error"]["message"].as_str().or_else(|| value["error"].as_str()).unwrap_or_default();
        let said: String = crate::redact::scrub(said).chars().filter(|c| !c.is_control()).take(200).collect();
        let said = if said.is_empty() { format!("HTTP {status}") } else { said };
        EmbedError::Refused(format!("{} would not give vectors with {}: {said}", self.server, self.model))
    }

    /// Reads either form of reply. Anything but one vector of plain numbers for each text, all of
    /// one length, is refused whole: a list that is one short would put every later vector on the
    /// wrong message.
    fn vectors(&self, reply: &[u8], expected: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
        let bad = |what: &str| EmbedError::Unusable(format!("{} did not give usable vectors with {}: {what}.", self.server, self.model));
        let mut value: Value = serde_json::from_slice(reply).map_err(|_| bad("the reply could not be read"))?;
        let mut rows: Vec<(usize, Value)> = match (value["data"].take(), value["embeddings"].take()) {
            (Value::Array(data), _) => data.into_iter().enumerate()
                .map(|(at, mut row)| (row["index"].as_u64().map_or(at, |index| index as usize), row["embedding"].take())).collect(),
            (_, Value::Array(rows)) => rows.into_iter().enumerate().collect(),
            _ => return Err(bad("it held no vectors")),
        };
        rows.sort_by_key(|(index, _)| *index);
        if rows.len() != expected || rows.iter().enumerate().any(|(at, (index, _))| at != *index) {
            return Err(bad(&format!("{} came back for {expected} texts", rows.len())));
        }
        let vectors = rows.into_iter().map(|(_, row)| serde_json::from_value::<Vec<f32>>(row)).collect::<Result<Vec<_>, _>>()
            .map_err(|_| bad("they were not lists of numbers"))?;
        let dims = vectors.first().map_or(0, Vec::len);
        if dims == 0 || dims > MAX_DIMS || vectors.iter().any(|vector| vector.len() != dims) {
            return Err(bad("they were not all one size"));
        }
        if vectors.iter().any(|vector| vector.iter().any(|x| !x.is_finite()) || vector.iter().all(|x| *x == 0.0)) {
            return Err(bad("some held no direction"));
        }
        Ok(vectors)
    }
}

/// The body of a reply, given up on when it is far larger than any answer to what was asked.
async fn read(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "the reply broke off".to_string())? {
        if body.len() + chunk.len() > MAX_REPLY {
            return Err("the reply was far too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let response = client.get(url).timeout(LIST_TIMEOUT).send().await.map_err(|e| e.without_url().to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    serde_json::from_slice(&read(response).await?).map_err(|_| "unreadable".into())
}

/// A model on a server on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub server: String,
    /// "Ollama", "LM Studio", or the address when the server does not say what it is.
    pub program: String,
    pub model: String,
    /// Its server, or its name, says it is made for this. False means nobody could say.
    pub known: bool,
}

/// Names that embedding models go by. Used only where the server does not say what a model does.
fn looks_like_embedding(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["embed", "bge-", "minilm", "-e5", "e5-", "gte-"].iter().any(|part| name.contains(part)) && !name.contains("rerank")
}

/// The models on this computer that can turn text into vectors, and those nobody can tell about.
/// Models known to do something else are left out. `also` are addresses from the person's own
/// local AIs; those on another computer are skipped. Only lists are asked for: no text is sent.
pub async fn find(also: &[String]) -> Result<Vec<Found>, String> {
    let mut servers: Vec<String> = USUAL.iter().map(ToString::to_string).collect();
    for server in also.iter().filter_map(|server| check_server(server).ok()) {
        let server = server.replace("//localhost", "//127.0.0.1");
        if !servers.contains(&server) {
            servers.push(server);
        }
    }
    let client = client()?;
    let mut looking = tokio::task::JoinSet::new();
    for (at, server) in servers.into_iter().take(12).enumerate() {
        let client = client.clone();
        looking.spawn(async move { (at, models_of(&client, &server).await) });
    }
    let mut lists: Vec<(usize, Vec<Found>)> = looking.join_all().await;
    lists.sort_by_key(|(at, _)| *at);
    let mut found: Vec<Found> = lists.into_iter().flat_map(|(_, models)| models).collect();
    // Models known to do this first; the order of the servers otherwise stays.
    found.sort_by_key(|model| !model.known);
    Ok(found)
}

async fn models_of(client: &reqwest::Client, server: &str) -> Vec<Found> {
    let found = |program: &str, model: &str, known: bool| Found { server: server.into(), program: program.into(), model: model.into(), known };
    if let Ok(list) = get(client, &format!("{server}/api/tags")).await {
        if let Some(models) = list["models"].as_array() {
            let mut out = Vec::new();
            for entry in models.iter().filter(|entry| !is_cloud_entry(entry)).take(MAX_MODELS) {
                let Some(name) = entry["name"].as_str().filter(|name| check_model(name).is_ok()) else { continue };
                // Ollama says what a model can do since 0.6.4; an older one leaves it to the name.
                let says = ollama_can_embed(client, server, name).await;
                let family = entry["details"]["family"].as_str().unwrap_or_default().contains("bert");
                match says {
                    Some(true) => out.push(found("Ollama", name, true)),
                    Some(false) => {}
                    None => out.push(found("Ollama", name, family || looks_like_embedding(name))),
                }
            }
            return out;
        }
    }
    let ids = |list: &Value| list["data"].as_array().map(|models| models.iter()
        .filter_map(|model| model["id"].as_str().map(|id| (id.to_string(), model["type"].as_str().map(str::to_string))))
        .filter(|(id, _)| check_model(id).is_ok()).take(MAX_MODELS).collect::<Vec<_>>()).unwrap_or_default();
    if let Ok(list) = get(client, &format!("{server}/api/v0/models")).await {
        let models = ids(&list);
        if models.iter().any(|(_, kind)| kind.is_some()) {
            return models.iter().filter(|(_, kind)| kind.as_deref() == Some("embeddings")).map(|(id, _)| found("LM Studio", id, true)).collect();
        }
    }
    let list = get(client, &format!("{server}/v1/models")).await.unwrap_or_default();
    ids(&list).iter().map(|(id, _)| found(server, id, looks_like_embedding(id))).collect()
}

async fn ollama_can_embed(client: &reqwest::Client, server: &str, model: &str) -> Option<bool> {
    let response = client.post(format!("{server}/api/show")).json(&json!({ "model": model })).timeout(LIST_TIMEOUT).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let shown: Value = serde_json::from_slice(&read(response).await.ok()?).ok()?;
    let abilities = shown["capabilities"].as_array().filter(|abilities| !abilities.is_empty())?;
    Some(abilities.iter().any(|ability| ability.as_str() == Some("embedding")))
}

/// What to put before a message and before a question for this model. Several embedding models
/// were trained with such words and find less without them; the words are the ones their makers
/// publish. A model not listed gets the text as it is.
pub fn openings(model: &str) -> (&'static str, &'static str) {
    const PASSAGES: &str = "Represent this sentence for searching relevant passages: ";
    let name = model.to_ascii_lowercase();
    if name.contains("nomic-embed-text") {
        ("search_document: ", "search_query: ")
    } else if name.contains("embeddinggemma") {
        ("title: none | text: ", "task: search result | query: ")
    } else if name.contains("e5-") || name.contains("-e5") {
        ("passage: ", "query: ")
    } else if name.contains("arctic-embed2") || name.contains("arctic-embed-l-v2") || name.contains("arctic-embed-m-v2") {
        ("", "query: ")
    } else if name.contains("mxbai-embed-large") || name.contains("arctic-embed") || (name.contains("bge-") && !name.contains("bge-m3")) {
        ("", PASSAGES)
    } else if name.contains("qwen3-embedding") {
        ("", "Instruct: Given a search query, retrieve messages that are about it\nQuery: ")
    } else {
        ("", "")
    }
}

/// A scripted server that speaks both forms, for the tests here and in `meaning`.
#[cfg(test)]
pub(crate) mod scripted {
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// What a request is answered with: a status, headers of its own, and a body.
    pub type Answer = (u16, String, String);
    type Script = dyn Fn(&str, &Value) -> Answer + Send + Sync;

    pub struct Server {
        pub url: String,
        /// Every request in the order it came: the path and the body.
        pub seen: Arc<Mutex<Vec<(String, Value)>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl Server {
        /// The texts sent to be embedded, in order, without the test text.
        pub fn texts(&self) -> Vec<String> {
            self.seen.lock().unwrap().iter().filter(|(path, _)| path.contains("embed"))
                .flat_map(|(_, body)| body["input"].as_array().cloned().unwrap_or_default())
                .filter_map(|text| text.as_str().map(str::to_string)).filter(|text| text != super::PROBE).collect()
        }

        pub fn requests(&self) -> usize {
            self.seen.lock().unwrap().len()
        }
    }

    pub fn ok(body: Value) -> Answer {
        (200, String::new(), body.to_string())
    }

    /// A vector that says how much a text is about each of a few topics, so texts that share a
    /// topic and no word come out alike.
    pub fn topics(text: &str) -> Vec<f32> {
        const TOPICS: [&[&str]; 4] = [
            &["hike", "trail", "walk", "summit", "path", "route"],
            &["invoice", "budget", "cost", "money", "price", "spend"],
            &["bread", "oven", "soup", "recipe", "dinner"],
            &["crash", "bug", "error", "exception"],
        ];
        let text = text.to_lowercase();
        let mut out: Vec<f32> = TOPICS.iter().map(|words| words.iter().filter(|word| text.contains(**word)).count() as f32).collect();
        out.push(0.1);
        out
    }

    /// Answers like a server for one embedding model called `topics`, at both addresses.
    pub fn answer(path: &str, body: &Value) -> Answer {
        let vectors = || body["input"].as_array().unwrap().iter().map(|text| topics(text.as_str().unwrap())).collect::<Vec<_>>();
        match path {
            // Out of order, which the interface allows: `index` says which is which.
            "/v1/embeddings" => ok(json!({ "data": vectors().iter().enumerate().rev().map(|(n, v)| json!({ "index": n, "embedding": v })).collect::<Vec<_>>() })),
            "/api/embed" => ok(json!({ "embeddings": vectors() })),
            _ => (404, String::new(), "{}".into()),
        }
    }

    pub async fn serve(script: impl Fn(&str, &Value) -> Answer + Send + Sync + 'static) -> Server {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (log, script): (_, Arc<Script>) = (seen.clone(), Arc::new(script));
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let (log, script) = (log.clone(), script.clone());
                tokio::spawn(async move {
                    let (mut raw, mut buffer) = (Vec::new(), [0u8; 8192]);
                    let (start, length) = loop {
                        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw[..at]).to_ascii_lowercase();
                            let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                            if raw.len() >= at + 4 + length { break (at + 4, length); }
                        }
                        match socket.read(&mut buffer).await {
                            Ok(n) if n > 0 => raw.extend_from_slice(&buffer[..n]),
                            _ => return,
                        }
                    };
                    let head = String::from_utf8_lossy(&raw[..start]).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or_default().to_string();
                    let body: Value = serde_json::from_slice(&raw[start..start + length]).unwrap_or_default();
                    log.lock().unwrap().push((path.clone(), body.clone()));
                    let (status, headers, answer) = script(&path, &body);
                    let reply = format!("HTTP/1.1 {status} X\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
                    let _ = socket.write_all(reply.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        Server { url, seen, task }
    }
}

#[cfg(test)]
mod tests {
    use super::scripted::{answer, ok, serve, topics};
    use super::*;

    fn two() -> Vec<String> {
        vec!["A hike to the summit".into(), "The invoice".into()]
    }

    #[test]
    fn only_an_address_on_this_computer_is_accepted() {
        for (raw, tidy) in [
            ("http://127.0.0.1:11434", "http://127.0.0.1:11434"),
            (" http://localhost:1234/v1/ ", "http://localhost:1234"),
            ("http://[::1]:8080/v1", "http://[::1]:8080"),
            ("http://127.1.2.3:9", "http://127.1.2.3:9"),
            ("http://2130706433:8080", "http://127.0.0.1:8080"),
        ] {
            assert_eq!(check_server(raw).as_deref(), Ok(tidy), "{raw}");
        }
        for raw in [
            "", "127.0.0.1:11434", "http://192.168.1.20:11434", "http://10.0.0.5:1234", "http://0.0.0.0:11434", "https://api.example.com/v1",
            "http://localhost.example.com", "http://127.0.0.1.example.com", "http://nas.local:11434", "http://[fd00::1]:11434",
            "http://[::ffff:192.168.1.20]:80", "http://localhost@example.com", "http://user@127.0.0.1", "http://127.0.0.1/?to=example.com", "file:///127.0.0.1", "ftp://127.0.0.1",
        ] {
            assert!(check_server(raw).is_err(), "{raw}");
            assert!(Embedder::new(raw, "topics").is_err(), "{raw}");
        }
        assert!(check_model("nomic-embed-text:latest").is_ok());
        for raw in ["", "two words", "big-embed:cloud", "big-embed:8b-cloud"] {
            assert!(check_model(raw).is_err(), "{raw}");
        }
    }

    #[tokio::test]
    async fn vectors_come_back_in_the_order_the_texts_were_sent() {
        let server = serve(answer).await;
        let model = Embedder::new(&server.url, "topics").unwrap();
        assert_eq!(model.embed(&two()).await.unwrap(), [topics("hike summit"), topics("invoice")]);
        assert_eq!(server.requests(), 1);
        // `localhost` reaches the same server without a look-up, whatever the hosts file says.
        let named = Embedder::new(&server.url.replace("127.0.0.1", "localhost"), "topics").unwrap();
        assert_eq!(named.embed(&two()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_server_without_the_common_address_is_asked_at_ollamas_own() {
        let server = serve(|path, body| if path == "/v1/embeddings" { (404, String::new(), "{}".into()) } else { answer(path, body) }).await;
        let model = Embedder::new(&server.url, "topics").unwrap();
        assert_eq!(model.embed(&two()).await.unwrap()[1], topics("invoice"));
        model.embed(&two()).await.unwrap();
        let paths: Vec<String> = server.seen.lock().unwrap().iter().map(|(path, _)| path.clone()).collect();
        assert_eq!(paths, ["/v1/embeddings", "/api/embed", "/api/embed"]);
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let elsewhere = serve(answer).await;
        let to = format!("Location: {}/v1/embeddings\r\n", elsewhere.url);
        for status in [301, 302, 307, 308] {
            let to = to.clone();
            let server = serve(move |_, _| (status, to.clone(), String::new())).await;
            let error = Embedder::new(&server.url, "topics").unwrap().embed(&two()).await.unwrap_err();
            assert!(matches!(&error, EmbedError::Refused(text) if text.contains("redirect")), "{error}");
        }
        assert_eq!(elsewhere.requests(), 0);
    }

    #[tokio::test]
    async fn a_reply_that_is_not_the_vectors_asked_for_is_refused_whole() {
        let vector = |n: usize| vec![0.5; n];
        for (what, body) in [
            ("one short", json!({ "embeddings": [vector(3)] })),
            ("one too many", json!({ "embeddings": [vector(3), vector(3), vector(3)] })),
            ("two sizes", json!({ "embeddings": [vector(3), vector(4)] })),
            ("empty vectors", json!({ "embeddings": [[], []] })),
            ("all zeros", json!({ "embeddings": [vector(3), [0, 0, 0]] })),
            ("not numbers", json!({ "embeddings": [vector(3), [1, null, 2]] })),
            ("past the largest number", json!({ "embeddings": [vector(3), [1, 1e300, 2]] })),
            ("the same place twice", json!({ "data": [{ "index": 0, "embedding": vector(3) }, { "index": 0, "embedding": vector(3) }] })),
            ("a chat reply", json!({ "choices": [] })),
        ] {
            let server = serve(move |_, _| ok(body.clone())).await;
            let error = Embedder::new(&server.url, "topics").unwrap().embed(&two()).await.unwrap_err();
            assert!(matches!(error, EmbedError::Unusable(_)), "{what}: {error}");
        }
    }

    #[tokio::test]
    async fn a_server_that_is_off_and_one_that_says_no_are_told_apart() {
        // A port that was free a moment ago: nothing listens there now.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let error = Embedder::new(&format!("http://{free}"), "topics").unwrap().embed(&two()).await.unwrap_err();
        assert!(matches!(&error, EmbedError::Unreachable(text) if text.contains("Start the program")), "{error}");
        let server = serve(|_, _| (404, String::new(), json!({ "error": "model \"topics\" not found, try pulling it first" }).to_string())).await;
        let error = Embedder::new(&server.url, "topics").unwrap().embed(&two()).await.unwrap_err();
        assert!(matches!(&error, EmbedError::Refused(text) if text.contains("try pulling it first")), "{error}");
    }

    #[tokio::test]
    async fn a_model_on_ollamas_cloud_is_sent_nothing() {
        let server = serve(|path, body| match path {
            "/api/tags" => ok(json!({ "models": [{ "name": "topics:latest", "size": 400, "remote_host": "https://example.com:443" }] })),
            _ => answer(path, body),
        }).await;
        let error = Embedder::new(&server.url, "topics").unwrap().probe().await.unwrap_err();
        assert!(error.to_string().contains("cloud"), "{error}");
        assert_eq!(server.requests(), 1, "only the list was read");
    }

    #[tokio::test]
    async fn models_that_can_embed_are_found_and_others_left_out() {
        let ollama = serve(|path, body| match (path, body["model"].as_str()) {
            ("/api/tags", _) => ok(json!({ "models": [
                { "name": "qwen2.5-coder:7b", "size": 5_000_000_000u64 }, { "name": "notes-embedder:latest", "size": 300_000_000 },
                { "name": "old-minilm:latest", "size": 46_000_000 }, { "name": "mystery:latest", "size": 90_000_000 },
                { "name": "huge-embed:cloud", "size": 380 },
            ] })),
            ("/api/show", Some("qwen2.5-coder:7b")) => ok(json!({ "capabilities": ["completion", "tools"] })),
            ("/api/show", Some("notes-embedder:latest")) => ok(json!({ "capabilities": ["embedding"] })),
            ("/api/show", _) => ok(json!({})),
            _ => (404, String::new(), "{}".into()),
        }).await;
        let studio = serve(|path, _| if path == "/api/v0/models" {
            ok(json!({ "data": [{ "id": "text-embedding-nomic-embed-text-v1.5", "type": "embeddings" }, { "id": "some-chat", "type": "llm" }] }))
        } else { (404, String::new(), "{}".into()) }).await;
        let plain = serve(|path, _| if path == "/v1/models" { ok(json!({ "data": [{ "id": "model.gguf" }] })) } else { (404, String::new(), "{}".into()) }).await;
        let also = [ollama.url.clone(), format!("{}/v1", studio.url), plain.url.clone(), "http://192.168.1.20:11434".into()];
        let found = find(&also).await.unwrap();
        // A model server really running on the computer that runs this test may add its own.
        let of = |server: &str| found.iter().filter(|model| model.server == server).map(|model| (model.model.as_str(), model.known)).collect::<Vec<_>>();
        assert_eq!(of(&ollama.url), [("notes-embedder:latest", true), ("old-minilm:latest", true), ("mystery:latest", false)]);
        assert_eq!(of(&studio.url), [("text-embedding-nomic-embed-text-v1.5", true)]);
        assert_eq!(of(&plain.url), [("model.gguf", false)]);
        assert!(ollama.texts().is_empty() && studio.texts().is_empty() && plain.texts().is_empty(), "looking sends no text");
    }

    #[test]
    fn a_model_gets_the_opening_words_its_makers_publish() {
        assert_eq!(openings("nomic-embed-text:latest"), ("search_document: ", "search_query: "));
        assert_eq!(openings("text-embedding-nomic-embed-text-v1.5").1, "search_query: ");
        assert_eq!(openings("bge-m3"), ("", ""));
        assert_eq!(openings("all-minilm"), ("", ""));
        assert!(openings("mxbai-embed-large").1.starts_with("Represent"));
    }
}
