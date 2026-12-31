//! Signing in an app that cannot be given a key directly, such as a connector on claude.ai: the
//! usual web sign-in (OAuth 2.1 with PKCE). The page it opens asks for the key that Consilium
//! showed for that app. Knowing the key is the consent, so nobody gets further with the address
//! alone. The answer can only go to the services listed here or to a program on this computer.

use super::wire::{Answer, Request};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use zeroize::Zeroizing;

const RETURNS: [&str; 4] = ["claude.ai", "claude.com", "chatgpt.com", "chat.openai.com"];
const CODE_MS: u64 = 60_000;
const CLIENT: &str = "consilium-gateway";

struct Code {
    key: Zeroizing<String>,
    redirect: String,
    challenge: String,
    until: u64,
}

static CODES: Mutex<Option<HashMap<String, Code>>> = Mutex::new(None);

pub(super) fn form(text: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for (name, value) in reqwest::Url::parse(&format!("http://x/?{text}")).iter().flat_map(|url| url.query_pairs()) {
        // A value given twice is not a value.
        if found.insert(name.to_string(), value.into_owned()).is_some() {
            return HashMap::new();
        }
    }
    found
}

/// Where the browser may be sent with a code, and what the person is told that is.
fn return_to(text: &str) -> Option<(reqwest::Url, String)> {
    let url = reqwest::Url::parse(text).ok()?;
    let host = url.host_str()?.to_owned();
    let here = url.scheme() == "http" && matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]");
    let fine = url.username().is_empty() && url.password().is_none() && url.fragment().is_none()
        && (here || (url.scheme() == "https" && url.port().is_none() && RETURNS.contains(&host.as_str())));
    fine.then(|| (url, if here { "a program on the computer you are using".into() } else { host }))
}

pub(super) fn describe(base: &str, path: &str) -> Option<Answer> {
    use serde_json::json;
    Some(Answer::json(200, &match path {
        "/.well-known/oauth-protected-resource" | "/.well-known/oauth-protected-resource/mcp" => json!({ "resource": format!("{base}/mcp"), "authorization_servers": [base], "bearer_methods_supported": ["header"] }),
        "/.well-known/oauth-authorization-server" | "/.well-known/oauth-authorization-server/mcp" => json!({
            "issuer": base, "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"), "registration_endpoint": format!("{base}/register"),
            "response_types_supported": ["code"], "grant_types_supported": ["authorization_code"], "code_challenge_methods_supported": ["S256"], "token_endpoint_auth_methods_supported": ["none"],
        }),
        _ => return None,
    }))
}

/// Every app gets the same public name, and nothing is kept: the key decides who it is.
pub(super) fn register(request: &Request) -> Answer {
    let asked: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let returns: Vec<&str> = asked["redirect_uris"].as_array().into_iter().flatten().filter_map(|uri| uri.as_str()).collect();
    if returns.is_empty() || returns.len() > 5 || !returns.iter().all(|uri| return_to(uri).is_some()) {
        return Answer::json(400, &serde_json::json!({ "error": "invalid_redirect_uri" }));
    }
    Answer::json(201, &serde_json::json!({ "client_id": CLIENT, "redirect_uris": returns, "grant_types": ["authorization_code"], "response_types": ["code"], "token_endpoint_auth_method": "none" }))
}

fn escaped(text: &str) -> String {
    text.chars().map(|c| match c { '&' => "&amp;".into(), '<' => "&lt;".into(), '>' => "&gt;".into(), '"' => "&quot;".into(), '\'' => "&#39;".into(), c => c.to_string() }).collect()
}

fn page(status: u16, body: String, return_origin: &str) -> Answer {
    Answer {
        status, kind: "text/html; charset=utf-8",
        headers: vec![("Content-Security-Policy", format!("default-src 'none'; style-src 'unsafe-inline'; form-action 'self' {return_origin}; frame-ancestors 'none'; base-uri 'none'"))],
        body: format!("<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Consilium</title><style>body{{font:16px/1.5 system-ui;max-width:34em;margin:12vh auto;padding:0 20px;color:#15181d;background:#fff}}input{{font:inherit;width:100%;box-sizing:border-box;padding:8px}}button{{font:inherit;margin-top:14px;padding:8px 18px}}</style>{body}</html>"),
    }
}

/// The sign-in page and what is typed into it. `known` says whether a key belongs to an app.
pub(super) fn authorize(request: &Request, now: u64, known: impl Fn(&str) -> bool) -> Result<Answer, Answer> {
    let given = form(if request.method == "POST" { std::str::from_utf8(&request.body).unwrap_or_default() } else { &request.query });
    let get = |name: &str| given.get(name).map(String::as_str).unwrap_or_default();
    let refuse = |why: &str| Err(page(400, format!("<h1>This sign-in was refused</h1><p>{}</p>", escaped(why)), ""));
    let Some((mut back, whom)) = return_to(get("redirect_uri")) else { return refuse("It would send you to an address that Consilium does not know.") };
    let challenge = get("code_challenge");
    if get("client_id") != CLIENT || get("response_type") != "code" || get("code_challenge_method") != "S256" || challenge.len() != 43 || get("state").len() > 2_000 {
        return refuse("The app did not ask in the way that Consilium needs.");
    }
    let origin = back.origin().ascii_serialization();
    let ask = |status: u16, more: &str| {
        let fields: String = ["client_id", "response_type", "redirect_uri", "code_challenge", "code_challenge_method", "state"].iter()
            .map(|name| format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", escaped(get(name)))).collect();
        page(status, format!("<h1>Connect to Consilium</h1><p>Go on only if you started this yourself, a moment ago, from <strong>{}</strong>.</p>{more}<form method=\"post\" action=\"/authorize\">{fields}<p><label>The key that Consilium showed for this app<br><input type=\"password\" name=\"key\" autocomplete=\"off\" required autofocus></label></p><button>Connect</button></form>", escaped(&whom)), &origin)
    };
    if request.method != "POST" {
        return Ok(ask(200, ""));
    }
    let key = get("key").trim();
    if !known(key) {
        return Err(ask(401, "<p><strong>That is not a key of this Consilium.</strong></p>"));
    }
    let Ok(code) = super::new_key("") else { return refuse("This computer gave no random numbers.") };
    let mut codes = CODES.lock().unwrap_or_else(|e| e.into_inner());
    let codes = codes.get_or_insert_with(HashMap::new);
    codes.retain(|_, code| code.until > now);
    codes.insert(code.to_string(), Code { key: Zeroizing::new(key.to_owned()), redirect: get("redirect_uri").to_owned(), challenge: challenge.to_owned(), until: now + CODE_MS });
    back.query_pairs_mut().append_pair("code", &code);
    if !get("state").is_empty() {
        back.query_pairs_mut().append_pair("state", get("state"));
    }
    Ok(Answer { status: 303, kind: "text/plain", headers: vec![("Location", back.into())], body: String::new() })
}

pub(super) fn token(request: &Request, now: u64) -> Result<Answer, Answer> {
    use base64::Engine as _;
    let given = form(std::str::from_utf8(&request.body).unwrap_or_default());
    let get = |name: &str| given.get(name).map(String::as_str).unwrap_or_default();
    let refused = || Answer::json(400, &serde_json::json!({ "error": "invalid_grant" }));
    // Taken out before it is looked at: a code is good for one try.
    let code = CODES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|codes| codes.remove(get("code"))).ok_or_else(refused)?;
    let proof = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(get("code_verifier").as_bytes()));
    if get("grant_type") != "authorization_code" || code.until <= now || code.redirect != get("redirect_uri") || proof != code.challenge {
        return Err(refused());
    }
    Ok(Answer::json(200, &serde_json::json!({ "access_token": code.key.as_str(), "token_type": "Bearer" })))
}
