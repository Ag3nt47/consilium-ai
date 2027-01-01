//! Bing Daily Wallpaper fetcher and local caching service.
//!
//! Fetches today's Bing daily wallpaper metadata asynchronously, downloads and caches the image
//! in `~/.config/consilium/wallpapers`, and returns it as a base64 data URL with a frosted glass overlay
//! for the messaging and chat container.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const BING_BASE_URL: &str = "https://www.bing.com";
/// Bing's archive serves today's image (index 0) and the seven days before it.
pub const BING_MAX_INDEX: u8 = 7;
/// A picture for one screen is a few megabytes.
const MAX_IMAGE: usize = 64 * 1024 * 1024;
/// Cached images kept on disk: one per archive day Bing still serves.
const CACHE_KEEP: usize = BING_MAX_INDEX as usize + 1;

/// Archive request for the image `idx` days before today, clamped to what Bing serves.
pub fn bing_api_url(idx: u8) -> String {
    archive_url(BING_BASE_URL, idx)
}

fn archive_url(base: &str, idx: u8) -> String {
    let idx = idx.min(BING_MAX_INDEX);
    format!("{base}/HPImageArchive.aspx?format=js&idx={idx}&n=1&mkt=en-US")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DailyWallpaper {
    pub data_url: String,
    pub title: Option<String>,
    pub copyright: Option<String>,
    pub date: String,
    /// Days before today (0 = today's image).
    #[serde(default)]
    pub index: u8,
    /// The archive request failed. The cached day might not be today's.
    #[serde(default)]
    pub fallback: bool,
}

#[derive(Debug, Deserialize)]
pub struct BingApiResponse {
    #[serde(default)]
    pub images: Vec<BingImageInfo>,
}

#[derive(Debug, Deserialize)]
pub struct BingImageInfo {
    #[serde(default)]
    pub startdate: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub copyright: Option<String>,
}

/// Standard location for cached Bing wallpapers: `~/.config/consilium/wallpapers`.
pub fn wallpaper_dir() -> PathBuf {
    let base = dirs::home_dir()
        .map(|h| h.join(".config").join("consilium"))
        .or_else(|| dirs::config_dir().map(|c| c.join("consilium")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("wallpapers")
}

/// Fast, dependency-free standard base64 encoder.
pub fn to_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Deletes all but the newest `keep` cached `bing_*.jpg` files.
pub fn prune_cache(dir: &Path, keep: usize) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("bing_") && n.ends_with(".jpg"))
        })
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for old in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(old);
    }
}

/// Fetches the Bing wallpaper from `idx` days ago (0 = today), downloads the image if missing,
/// and caches it. Keeps only the eight newest cached images, so browsing back through the
/// archive doesn't grow the folder without bound.
///
/// Every failure is an error: this never substitutes another cached day, because the caller
/// would label that picture as day `idx`. Only today's request may fall back (in the caller).
pub async fn fetch_and_cache_wallpaper(
    client: &reqwest::Client,
    dir: &Path,
    idx: u8,
) -> Result<DailyWallpaper, String> {
    fetch_from(client, dir, idx, BING_BASE_URL).await
}

async fn fetch_from(
    client: &reqwest::Client,
    dir: &Path,
    idx: u8,
    base: &str,
) -> Result<DailyWallpaper, String> {
    let _ = std::fs::create_dir_all(dir);
    let idx = idx.min(BING_MAX_INDEX);

    let resp = client
        .get(archive_url(base, idx))
        .header(reqwest::header::USER_AGENT, "ConsiliumDesktopApp/1.0")
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|e| format!("Bing API request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Bing API returned status {}", resp.status()));
    }

    let bing_data = crate::web_answer::json::<BingApiResponse>(resp)
        .await
        .map_err(|e| format!("failed to parse Bing API response: {e}"))?;

    let info = bing_data
        .images
        .first()
        .ok_or_else(|| "no images found in Bing response".to_string())?;

    let start_date = if info.startdate.trim().is_empty() {
        "today".to_string()
    } else {
        info.startdate.trim().to_string()
    };

    let target_name = format!("bing_{start_date}.jpg");
    let target_file = dir.join(&target_name);

    if !target_file.exists() {
        let img_url = if info.url.starts_with("http://") || info.url.starts_with("https://") {
            info.url.clone()
        } else {
            format!("{base}{}", info.url)
        };

        let img_resp = client
            .get(&img_url)
            .header(reqwest::header::USER_AGENT, "ConsiliumDesktopApp/1.0")
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| format!("failed to download Bing wallpaper image: {e}"))?;

        if !img_resp.status().is_success() {
            return Err(format!("failed to download image: HTTP {}", img_resp.status()));
        }

        let bytes = crate::web_answer::bytes(img_resp, MAX_IMAGE)
            .await
            .map_err(|e| format!("failed to read image payload: {e}"))?;

        if bytes.is_empty() {
            return Err("Bing returned an empty wallpaper image".into());
        }

        // Publish the replacement before pruning, so a failed refresh leaves the fallback intact.
        let temporary = dir.join(format!("wallpaper-{}.tmp", uuid::Uuid::new_v4()));
        if std::fs::write(&temporary, &bytes)
            .and_then(|()| crate::store::replace_file(&temporary, &target_file))
            .is_ok()
        {
            prune_cache(dir, CACHE_KEEP);
        } else {
            let _ = std::fs::remove_file(&temporary);
        }

        let data_url = format!("data:image/jpeg;base64,{}", to_base64(&bytes));
        return Ok(DailyWallpaper {
            data_url,
            title: info.title.clone(),
            copyright: info.copyright.clone(),
            date: start_date,
            index: idx,
            fallback: false,
        });
    }

    let bytes = std::fs::read(&target_file).map_err(|e| {
        format!(
            "failed to read cached wallpaper {}: {e}",
            target_file.display()
        )
    })?;
    let data_url = format!("data:image/jpeg;base64,{}", to_base64(&bytes));
    Ok(DailyWallpaper {
        data_url,
        title: info.title.clone(),
        copyright: info.copyright.clone(),
        date: start_date,
        index: idx,
        fallback: false,
    })
}

/// Fallback routine returning the newest cached `bing_*.jpg` image if offline or Bing API unreachable.
pub fn get_fallback_wallpaper(dir: &Path) -> Option<DailyWallpaper> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("bing_") && name.ends_with(".jpg") {
                    files.push(p);
                }
            }
        }
    }
    files.sort();
    let latest = files.pop()?;
    let bytes = std::fs::read(&latest).ok()?;
    let name = latest.file_name()?.to_str()?;
    let date = name
        .strip_prefix("bing_")?
        .strip_suffix(".jpg")?
        .to_string();
    let data_url = format!("data:image/jpeg;base64,{}", to_base64(&bytes));
    Some(DailyWallpaper {
        data_url,
        title: None,
        copyright: None,
        date,
        index: 0,
        fallback: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_base64_encodes_correctly() {
        assert_eq!(to_base64(b""), "");
        assert_eq!(to_base64(b"f"), "Zg==");
        assert_eq!(to_base64(b"fo"), "Zm8=");
        assert_eq!(to_base64(b"foo"), "Zm9v");
        assert_eq!(to_base64(b"hello world"), "aGVsbG8gd29ybGQ=");
    }

    #[test]
    fn fallback_picks_latest_cached_file() {
        let tmp = std::env::temp_dir().join(format!("consilium-wp-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        std::fs::write(tmp.join("bing_20261110.jpg"), b"older").unwrap();
        std::fs::write(tmp.join("bing_20261114.jpg"), b"newer").unwrap();
        std::fs::write(tmp.join("other.txt"), b"ignored").unwrap();

        let fallback = get_fallback_wallpaper(&tmp).expect("should find fallback");
        assert_eq!(fallback.date, "20261114");
        assert!(fallback.fallback);
        assert_eq!(
            fallback.data_url,
            format!("data:image/jpeg;base64,{}", to_base64(b"newer"))
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Serves `responses` in order (one per connection) on a local port and returns its base URL.
    fn serve(responses: Vec<String>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for body in responses {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(body.as_bytes());
            }
        });
        base
    }

    fn reply(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn cache_with_newest_day() -> PathBuf {
        let tmp = std::env::temp_dir().join(format!("consilium-wp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("bing_20261212.jpg"), b"newest").unwrap();
        tmp
    }

    #[tokio::test]
    async fn an_archive_confirmed_cache_hit_is_a_successful_refresh() {
        let tmp = cache_with_newest_day();
        let meta = r#"{"images":[{"startdate":"20261212","title":"Current"}]}"#;
        let base = serve(vec![reply("200 OK", meta)]);
        let image = fetch_from(&reqwest::Client::new(), &tmp, 0, &base).await.unwrap();
        assert!(!image.fallback);
        assert_eq!(image.title.as_deref(), Some("Current"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn older_day_api_failure_never_returns_another_cached_day() {
        let tmp = cache_with_newest_day();
        let base = serve(vec![reply("503 Service Unavailable", "")]);
        let result = fetch_from(&reqwest::Client::new(), &tmp, 3, &base).await;
        assert!(result.is_err(), "expected an error, got {result:?}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn older_day_image_failure_never_returns_another_cached_day() {
        let tmp = cache_with_newest_day();
        let meta = r#"{"images":[{"url":"/img/old.jpg","startdate":"20261209","title":"Old","copyright":"c"}]}"#;
        let base = serve(vec![reply("200 OK", meta), reply("404 Not Found", "")]);
        let result = fetch_from(&reqwest::Client::new(), &tmp, 3, &base).await;
        assert!(result.is_err(), "expected an error, got {result:?}");
        assert!(!tmp.join("bing_20261209.jpg").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn archive_url_clamps_to_served_days() {
        assert!(bing_api_url(0).contains("idx=0&n=1"));
        assert!(bing_api_url(3).contains("idx=3&n=1"));
        assert!(bing_api_url(200).contains("idx=7&n=1"));
    }

    #[test]
    fn prune_keeps_newest_cached_images_only() {
        let tmp = std::env::temp_dir().join(format!("consilium-wp-prune-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        for day in 1..=10 {
            std::fs::write(tmp.join(format!("bing_202612{day:02}.jpg")), b"x").unwrap();
        }
        std::fs::write(tmp.join("other.txt"), b"kept").unwrap();

        prune_cache(&tmp, 8);

        let mut left: Vec<String> = std::fs::read_dir(&tmp)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 9);
        assert_eq!(left[0], "bing_20261203.jpg");
        assert!(left.contains(&"other.txt".to_string()));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bing_response_deserialization() {
        let json = r#"{
            "images": [
                {
                    "startdate": "20261115",
                    "url": "/th?id=OHR.Test_1920x1080.jpg",
                    "title": "Test Title",
                    "copyright": "Test Copyright"
                }
            ]
        }"#;
        let parsed: BingApiResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.images.len(), 1);
        let img = &parsed.images[0];
        assert_eq!(img.startdate, "20261115");
        assert_eq!(img.title.as_deref(), Some("Test Title"));
    }
}
