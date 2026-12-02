//! Azure Speech supplies neural voices that Windows WebView2 does not expose.
use crate::apiagent;
use reqwest::{header::HeaderValue, Client, StatusCode};
use std::{sync::OnceLock, time::Duration};

const MAX_TEXT_BYTES: usize = 12_000;
const MAX_AUDIO_BYTES: usize = 2 * 1024 * 1024;
const SPEECH_KEY: &str = "Ocp-Apim-Subscription-Key";

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    Ava,
    Ryan,
    Andrew,
    Brian,
    Jenny,
    Amanda,
    Cora,
    Christopher,
    Brandon,
    Davis,
    Samuel,
}

impl Voice {
    fn name(&self) -> &'static str {
        match self {
            Self::Ava => "en-US-AvaMultilingualNeural",
            Self::Ryan => "en-US-RyanMultilingualNeural",
            Self::Andrew => "en-US-AndrewMultilingualNeural",
            Self::Brian => "en-US-BrianMultilingualNeural",
            Self::Jenny => "en-US-JennyMultilingualNeural",
            Self::Amanda => "en-US-AmandaMultilingualNeural",
            Self::Cora => "en-US-CoraMultilingualNeural",
            Self::Christopher => "en-US-ChristopherMultilingualNeural",
            Self::Brandon => "en-US-BrandonMultilingualNeural",
            Self::Davis => "en-US-DavisMultilingualNeural",
            Self::Samuel => "en-US-SamuelMultilingualNeural",
        }
    }
}

fn validate_region(region: &str) -> Result<String, String> {
    let region = region.trim();
    if region.is_empty() || region.len() > 32 || !region.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err("Enter the Azure Speech region code, such as eastus.".into());
    }
    Ok(region.to_ascii_lowercase())
}

fn endpoint(region: &str, path: &str) -> Result<String, String> {
    let region = validate_region(region)?;
    Ok(format!(
        "https://{region}.tts.speech.microsoft.com/cognitiveservices/{path}"
    ))
}

fn key_header(key: &str) -> Result<HeaderValue, String> {
    if key.is_empty() || key.len() > 512 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Enter a valid Azure Speech resource key.".into());
    }
    let mut key =
        HeaderValue::from_str(key).map_err(|_| "Enter a valid Azure Speech resource key.")?;
    key.set_sensitive(true);
    Ok(key)
}

fn client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, reqwest::Error>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("Consilium")
                .build()
        })
        .as_ref()
        .map_err(|_| "Couldn't start Azure Speech.".into())
}

fn check_status(status: StatusCode) -> Result<(), String> {
    if status.is_success() {
        return Ok(());
    }
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            "Azure rejected the Speech resource key or region."
        }
        StatusCode::TOO_MANY_REQUESTS => "Azure Speech is busy or has reached its quota.",
        _ => "Azure Speech is unavailable.",
    }
    .into())
}

fn ssml(voice: &Voice, text: &str) -> String {
    // A reply is text even when it contains markup. Discard only characters forbidden by XML 1.0.
    let mut out = format!(
        "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" xml:lang=\"en-US\"><voice name=\"{}\">",
        voice.name(),
    );
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t'
            | '\n'
            | '\r'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => out.push(character),
            _ => {}
        }
    }
    out.push_str("</voice></speak>");
    out
}

#[tauri::command]
pub fn azure_speech_region() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let (region, _) = apiagent::azure_speech_config()?;
    validate_region(&region).ok()
}

/// Saving a connection checks its voice catalog without sending any conversation text.
#[tauri::command]
pub async fn set_azure_speech(
    region: Option<String>,
    key: Option<String>,
) -> Result<Option<String>, String> {
    if !cfg!(windows) {
        return Err("Azure Speech settings are available on Windows.".into());
    }
    static SETTINGS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = SETTINGS.lock().await;
    let Some(region) = region else {
        apiagent::set_azure_speech_config(None)?;
        return Ok(None);
    };
    let region = validate_region(&region)?;
    let key = key.as_deref().unwrap_or_default().trim();
    let url = endpoint(&region, "voices/list")?;
    let response = client()?
        .get(url)
        .header(SPEECH_KEY, key_header(key)?)
        .send()
        .await
        .map_err(|_| "Couldn't connect to Azure Speech. Check the connection and region.")?;
    check_status(response.status())?;
    apiagent::set_azure_speech_config(Some((region.clone(), key.to_owned())))?;
    Ok(Some(region))
}

#[tauri::command]
pub async fn synthesize_azure_speech(
    voice: Voice,
    text: String,
) -> Result<tauri::ipc::Response, String> {
    if !cfg!(windows) {
        return Err("Azure Speech playback is available on Windows.".into());
    }
    if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES {
        return Err("This reply can't be sent to Azure Speech.".into());
    }
    let (region, key) = apiagent::azure_speech_config().ok_or("Azure Speech isn't configured.")?;
    let url = endpoint(&region, "v1")?;
    let mut response = client()?
        .post(url)
        .header(SPEECH_KEY, key_header(&key)?)
        .header("Content-Type", "application/ssml+xml")
        .header(
            "X-Microsoft-OutputFormat",
            "audio-24khz-48kbitrate-mono-mp3",
        )
        .body(ssml(&voice, &text))
        .send()
        .await
        .map_err(|_| "Couldn't connect to Azure Speech.")?;
    check_status(response.status())?;

    let mut audio = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Azure Speech audio was interrupted.")?
    {
        if audio.len() + chunk.len() > MAX_AUDIO_BYTES {
            return Err("Azure Speech audio exceeded the playback limit.".into());
        }
        audio.extend_from_slice(&chunk);
    }
    if audio.is_empty() {
        return Err("Azure Speech returned no audio.".into());
    }
    Ok(tauri::ipc::Response::new(audio))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_constrain_credentials_to_microsoft() {
        assert_eq!(
            endpoint(" EastUS2 ", "v1").unwrap(),
            "https://eastus2.tts.speech.microsoft.com/cognitiveservices/v1"
        );
        for region in [
            "",
            "https://eastus",
            "eastus.example",
            "eastus/..",
            "eastus@elsewhere",
        ] {
            assert!(endpoint(region, "v1").is_err());
        }
        assert!(key_header("has\nnewline").is_err());
    }

    #[test]
    fn ssml_keeps_the_voice_and_treats_chat_text_as_plain_text() {
        let rendered = ssml(&Voice::Ryan, "Hello & <audio src='elsewhere'/>\u{0} 😀");
        assert!(rendered.contains("en-US-RyanMultilingualNeural"));
        assert!(rendered.contains("Hello &amp; &lt;audio src='elsewhere'/&gt; 😀"));
        assert!(!rendered.contains('\0'));
    }
}
