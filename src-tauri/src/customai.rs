//! AIs the person adds themselves: any service with an OpenAI-compatible chat API (OpenRouter,
//! Mistral, Groq, the OpenAI or Anthropic APIs, …) or a model running locally (Ollama, LM Studio,
//! llama.cpp). They join exactly like Grok and DeepSeek: they see the conversation and answer it,
//! and never touch the project folder.
//!
//! Rules:
//! - The list lives in `custom-ais.json` in the app's data folder. Keys are kept apart, in
//!   `api-keys.json`, by `apiagent`, and never written here.
//! - A remote service must use https, so a key never crosses the network in the clear. Plain http
//!   is only allowed to this computer or a private home-network address, which is where local
//!   model servers listen.
//! - Entries live for the whole run once loaded (agents are handed out as `&'static`), so an AI
//!   that is removed simply stops being listed. The few bytes it held are not reclaimed.

use crate::agents::{Agent, Kind};
use crate::apiagent::Provider;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAi {
    pub id: String,
    pub name: String,
    pub base_url: String,
    /// The model to use; empty means the first one the service lists.
    #[serde(default)]
    pub model: String,
    /// Runs on this computer or the home network, so no key is needed.
    #[serde(default)]
    pub local: bool,
    /// Where this complete local model currently runs. `None` and `"local"` mean this computer;
    /// any other value is the stable node id of an authenticated PeerLink computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// For a local model: the program that starts its server (an absolute path to a script the
    /// person owns). Used by its Turn On button; see `localpower`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<String>,
}

/// A local OpenAI-compatible model endpoint that this computer can serve for an authenticated
/// linked computer. The URL never leaves this computer; inference is proxied through PeerLink.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapability {
    pub agent: String,
    pub model: String,
    pub runner: String,
}

/// Non-secret local-model settings exposed to the placement UI. Provider addresses and keys are
/// deliberately absent; a remote host is identified only by its authenticated PeerLink node id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalModel {
    pub id: String,
    pub name: String,
    pub model: String,
    pub runner: String,
    pub host: Option<String>,
}

static PATH: OnceLock<PathBuf> = OnceLock::new();
static LIST: RwLock<Vec<&'static Agent>> = RwLock::new(Vec::new());
static WRITE: Mutex<()> = Mutex::new(());

/// Names an added AI can't take: the built-in AIs and words with another meaning in a mention.
const RESERVED: &[&str] = &["human", "all", "everyone", "consilium", "you", "me", "system", "user", "assistant"];
const MAX_AIS: usize = 16;

/// Called once at startup, before the council settings are read (they drop unknown members).
pub fn init(path: PathBuf) {
    if PATH.set(path).is_err() {
        return; // the app and the terminal command share one process only in tests
    }
    let mut list = LIST.write().unwrap();
    for c in load() {
        if crate::agents::builtin(&c.id).is_none() && validate(&c).is_ok() && !list.iter().any(|a| a.id == c.id) {
            list.push(leak(&c));
        }
    }
}

/// The list is asked for per council member on every request; see `file_cache`.
static CACHE: crate::file_cache::FileCache<Vec<CustomAi>> = crate::file_cache::FileCache::new();

fn read(path: &Path) -> Vec<CustomAi> {
    crate::saved::read_to_show(path)
}

fn load() -> Vec<CustomAi> {
    PATH.get().map(|path| CACHE.get(path, read)).unwrap_or_default()
}

/// The list as it is on disk now, for a change that is written back.
fn load_to_change() -> Result<Vec<CustomAi>, String> {
    crate::saved::read_to_change(PATH.get().ok_or("settings storage isn't ready")?)
}

fn save(all: &[CustomAi]) -> Result<(), String> {
    let path = PATH.get().ok_or("settings storage isn't ready")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let data = serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?;
    let written = crate::store::write_atomic(path, &data).map_err(|e| e.to_string());
    CACHE.forget(path);
    written
}

pub fn list() -> Vec<&'static Agent> {
    LIST.read().unwrap().clone()
}

pub fn by_id(id: &str) -> Option<&'static Agent> {
    let found = LIST.read().unwrap().iter().copied().find(|a| a.id == id);
    #[cfg(test)]
    let found = found.or_else(|| KNOWN_BY_ID.read().unwrap().iter().copied().find(|a| a.id == id));
    found
}

/// Members a test's whole engine can find by id. They are in no list, so tests running at the same
/// time do not meet them.
#[cfg(test)]
static KNOWN_BY_ID: RwLock<Vec<&'static Agent>> = RwLock::new(Vec::new());

#[cfg(test)]
pub fn test_member(c: CustomAi) -> &'static Agent {
    let agent = leak(&c);
    KNOWN_BY_ID.write().unwrap().push(agent);
    agent
}

/// `test_member` for a cloud AI whose key is read from `env_var`.
#[cfg(test)]
pub fn test_cloud_member(c: CustomAi, env_var: &'static str) -> &'static Agent {
    let plain = leak(&c);
    let from = plain.provider.unwrap();
    let provider = Box::leak(Box::new(Provider { base_url: from.base_url, env_var, key_page: from.key_page, prefer: from.prefer, family: from.family, local: from.local }));
    let agent: &'static Agent = Box::leak(Box::new(Agent { id: plain.id, name: plain.name, company: plain.company, kind: Kind::CustomApi, provider: Some(provider) }));
    KNOWN_BY_ID.write().unwrap().push(agent);
    agent
}

/// Builds an in-memory custom AI without adding it to the process-wide catalogue. Routing tests
/// use this instead of changing `LIST`, which would make unrelated parallel tests see the provider.
#[cfg(test)]
pub fn test_agent(c: CustomAi) -> &'static Agent {
    leak(&c)
}

fn leak_str(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn leak(c: &CustomAi) -> &'static Agent {
    let host = host_of(&c.base_url).unwrap_or_default();
    let prefer: &'static [&'static str] =
        if c.model.is_empty() { &[] } else { Box::leak(vec![leak_str(&c.model)].into_boxed_slice()) };
    let provider: &'static Provider = Box::leak(Box::new(Provider {
        base_url: leak_str(&c.base_url),
        env_var: "",
        key_page: leak_str(&host),
        prefer,
        family: "",
        local: c.local,
    }));
    let company = if c.local { "Local model".to_string() } else { host };
    Box::leak(Box::new(Agent {
        id: leak_str(&c.id),
        name: leak_str(&c.name),
        company: leak_str(&company),
        kind: Kind::CustomApi,
        provider: Some(provider),
    }))
}

/// The @mention id for a name: lowercase letters and digits only.
pub fn slug(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// Custom AI IDs use the same grammar locally and in authenticated peer messages.
pub(crate) fn valid_mention_id(id: &str) -> bool {
    id.len() >= 2 && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && !RESERVED.contains(&id)
}

fn host_of(url: &str) -> Option<String> {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string))
}

/// Whether `host` is this computer or a private home-network address.
fn is_near(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") || h.ends_with(".local") {
        return true;
    }
    match h.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || (ip.is_link_local() && ip.octets()[2..] != [169, 254]),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

/// Checks a service address and returns it tidied (no trailing slash).
pub fn check_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() || raw.len() > 200 {
        return Err("Enter the service's API address, such as https://openrouter.ai/api/v1".into());
    }
    let u = reqwest::Url::parse(raw).map_err(|_| "That isn't a web address. It should start with https://".to_string())?;
    if !u.username().is_empty() || u.password().is_some() || u.query().is_some() || u.fragment().is_some() {
        return Err("Leave names, passwords and anything after ? out of the address; the key goes in its own box.".into());
    }
    let host = u.host_str().ok_or("That address has no server name.")?;
    match u.scheme() {
        "https" => {}
        "http" if is_near(host) => {}
        "http" => return Err("A service on the internet must use https://, so your key isn't sent unencrypted. Plain http:// is only for this computer or your home network.".into()),
        _ => return Err("The address must start with https:// (or http:// for a model on this computer).".into()),
    }
    Ok(raw.to_string())
}

fn validate(c: &CustomAi) -> Result<(), String> {
    let n = c.name.trim();
    if n.is_empty() || n.chars().count() > 24 || n.chars().any(|ch| ch.is_control() || "@[]<>`".contains(ch)) {
        return Err("Give it a name of up to 24 characters, without @, brackets or backticks.".into());
    }
    if !valid_mention_id(&c.id) {
        return Err("The name needs at least two letters or digits, and can't be a word like \"human\" or \"all\".".into());
    }
    if c.model.len() > 120 || c.model.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err("The model name can't contain spaces.".into());
    }
    if c.launcher.as_deref().is_some_and(|l| l.len() > 400 || !std::path::Path::new(l).is_absolute()) {
        return Err("A local model's launcher must be the full path to its start script.".into());
    }
    if c.host.as_deref().is_some_and(|host| !valid_host(host)) {
        return Err("Choose this computer or a paired computer for the model host.".into());
    }
    if check_url(&c.base_url)? != c.base_url {
        return Err("unexpected address form".into());
    }
    Ok(())
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 64
        && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn runner(base_url: &str) -> String {
    let port = reqwest::Url::parse(base_url).ok().and_then(|url| url.port_or_known_default());
    match port {
        Some(11434) => "ollama",
        Some(1234) => "lm-studio",
        _ => "openai-compatible",
    }.into()
}

/// The saved settings of one added AI.
pub fn entry(id: &str) -> Option<CustomAi> {
    load().into_iter().find(|model| model.id == id)
}

/// The selected whole-model host. Missing values retain the historical local-only behavior.
pub fn model_host(id: &str) -> Option<String> {
    load().into_iter().find(|model| model.id == id).and_then(|model| model.host)
}

/// Persists the host chosen by the placement UI. It does not move weights or start a runner.
#[allow(dead_code)] // Used by the stacked #14 placement UI; keep #13 independently lint-clean.
pub fn set_model_host(id: &str, host: Option<&str>) -> Result<(), String> {
    let host = host.map(str::trim).filter(|host| !host.is_empty()).map(str::to_owned);
    if host.as_deref().is_some_and(|host| !valid_host(host)) {
        return Err("Choose this computer or a paired computer for the model host.".into());
    }
    let _guard = WRITE.lock().unwrap();
    let mut all = load_to_change()?;
    let model = all.iter_mut().find(|model| model.id == id).ok_or("unknown custom AI")?;
    if !model.local {
        return Err("Only local models can be assigned to another computer.".into());
    }
    model.host = host;
    save(&all)
}

/// Bounded, credential-free capabilities safe to include in an authenticated peer report.
pub fn local_model_capabilities() -> Vec<ModelCapability> {
    load().into_iter()
        .filter(|entry| entry.local && !entry.model.is_empty() && validate(entry).is_ok())
        .take(MAX_AIS)
        .map(|entry| ModelCapability { agent: entry.id, model: entry.model, runner: runner(&entry.base_url) })
        .collect()
}

/// Local power cards include providers whose optional model name is blank.
pub(crate) fn local_power_entries() -> Vec<CustomAi> {
    load().into_iter().filter(|entry| entry.local && validate(entry).is_ok()).take(MAX_AIS).collect()
}

pub fn local_models() -> Vec<LocalModel> {
    load().into_iter()
        .filter(|entry| entry.local && !entry.model.is_empty() && validate(entry).is_ok())
        .take(MAX_AIS)
        .map(|entry| LocalModel {
            id: entry.id,
            name: entry.name,
            model: entry.model,
            runner: runner(&entry.base_url),
            host: entry.host,
        })
        .collect()
}

/// Adds an AI and returns its @mention id.
pub fn add(name: &str, base_url: &str, model: &str, local: bool) -> Result<String, String> {
    add_with_key(name, base_url, model, local, "")
}

/// Keep creation, key changes and deletion serialized for each mention. Do not
/// publish the AI in memory until any key has also been saved.
pub fn add_with_key(name: &str, base_url: &str, model: &str, local: bool, key: &str) -> Result<String, String> {
    let _g = WRITE.lock().unwrap();
    let c = CustomAi {
        id: slug(name),
        name: name.trim().to_string(),
        base_url: check_url(base_url)?,
        model: model.trim().to_string(),
        local,
        host: None,
        launcher: None,
    };
    validate(&c)?;
    if crate::agents::builtin(&c.id).is_some() || by_id(&c.id).is_some() {
        return Err(format!("There's already an AI called @{}. Pick another name.", c.id));
    }
    let mut all = load_to_change()?;
    if all.len() >= MAX_AIS {
        return Err(format!("You can add up to {MAX_AIS} AIs of your own. Remove one first."));
    }
    if all.iter().any(|other| other.id == c.id) || crate::apiagent::has_saved_entry(&c.id)? {
        return Err(format!("There are already saved settings for @{}. Pick another name.", c.id));
    }
    all.push(c.clone());
    save(&all)?;
    if !key.trim().is_empty() {
        if let Err(why) = crate::apiagent::set_key(&c.id, key) {
            all.pop();
            save(&all)?;
            return Err(why);
        }
    }
    LIST.write().unwrap().push(leak(&c));
    Ok(c.id)
}

pub fn set_key(agent: &Agent, key: &str) -> Result<(), String> {
    let _g = WRITE.lock().unwrap();
    if by_id(agent.id).is_none_or(|current| !std::ptr::eq(current, agent)) {
        return Err("This AI changed. Open Add AI again.".into());
    }
    crate::apiagent::set_key(agent.id, key)
}

pub fn remove(id: &str) -> Result<(), String> {
    let _g = WRITE.lock().unwrap();
    if by_id(id).is_none() {
        return Err("Only AIs you added yourself can be deleted.".into());
    }
    let mut all = load_to_change()?;
    // Keep the name reserved if the credentials could not be cleared. A
    // keyless local model does not need a new or rewritten credentials file.
    if crate::apiagent::has_saved_entry(id)? {
        crate::apiagent::set_key(id, "")?;
    }
    all.retain(|x| x.id != id);
    save(&all)?;
    LIST.write().unwrap().retain(|a| a.id != id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_services_need_https_and_local_ones_may_use_http() {
        assert_eq!(check_url("https://openrouter.ai/api/v1/").unwrap(), "https://openrouter.ai/api/v1");
        assert!(check_url("http://localhost:11434/v1").is_ok());
        assert!(check_url("http://127.0.0.1:1234/v1").is_ok());
        assert!(check_url("http://192.168.1.157:11434/v1").is_ok());
        assert!(check_url("http://[::1]:8080/v1").is_ok());
        assert!(check_url("http://api.example.com/v1").is_err());
        assert!(check_url("http://169.254.169.254/latest").is_err());
        assert!(check_url("https://user:pw@example.com/v1").is_err());
        assert!(check_url("https://example.com/v1?key=abc").is_err());
        assert!(check_url("ftp://example.com").is_err());
        assert!(check_url("").is_err());
    }

    #[test]
    fn names_become_safe_mention_ids() {
        assert_eq!(slug("Mistral Large"), "mistrallarge");
        assert_eq!(slug("Llama-3 (local)"), "llama3local");
        let ok = |name: &str| CustomAi {
            id: slug(name),
            name: name.into(),
            base_url: "https://api.mistral.ai/v1".into(),
            model: String::new(),
            local: false,
            host: None,
            launcher: None,
        };
        assert!(validate(&ok("Mistral")).is_ok());
        assert!(validate(&ok("All")).is_err());
        assert!(validate(&ok("@x")).is_err());
        assert!(validate(&ok("Q")).is_err());
        assert!(validate(&CustomAi { model: "two words".into(), ..ok("Mistral") }).is_err());
    }

    #[test]
    fn model_hosts_and_shared_capabilities_are_bounded_and_credential_free() {
        assert!(valid_host("peer-node_47"));
        assert!(!valid_host("") && !valid_host("peer node") && !valid_host("../peer"));
        assert_eq!(runner("http://127.0.0.1:11434/v1"), "ollama");
        assert_eq!(runner("http://localhost:1234/v1"), "lm-studio");
        assert_eq!(runner("http://127.0.0.1:8080/v1"), "openai-compatible");
        let encoded = serde_json::to_string(&ModelCapability {
            agent: "qwen".into(), model: "qwen2.5:3b".into(), runner: "ollama".into(),
        }).unwrap();
        assert!(!encoded.contains("http") && !encoded.contains("key"));
        let listed = serde_json::to_string(&LocalModel {
            id: "qwen".into(), name: "Qwen".into(), model: "qwen2.5:3b".into(),
            runner: "ollama".into(), host: Some("peer-node".into()),
        }).unwrap();
        assert!(!listed.contains("http") && !listed.contains("key"));
    }
}

#[cfg(test)]
#[path = "customai_tests.rs"]
mod lifecycle_tests;
