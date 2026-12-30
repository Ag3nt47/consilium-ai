//! Public read-only metadata. No credentials, repository redirects or arbitrary download URLs.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::Client;
use serde::de::DeserializeOwned;
use sha2::Sha512;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) const MAX_BYTES: u64 = 768 * 1024 * 1024;
pub(super) const HOLD: u64 = 72 * 3600;

#[derive(Deserialize)]
struct Owner {
    id: u64,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
    id: u64,
    owner: Owner,
    private: bool,
}

#[derive(Deserialize)]
pub(super) struct Release {
    pub tag_name: String,
    #[serde(default)]
    target_commitish: String,
    pub published_at: String,
    pub assets: Vec<Asset>,
    draft: bool,
    prerelease: bool,
}

#[derive(Deserialize)]
pub(super) struct Asset {
    pub name: String,
    updated_at: String,
    state: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
}

#[derive(Debug)]
pub(super) struct Download {
    pub name: String,
    pub url: String,
    pub digest: String,
    pub timestamp: u64,
    pub limit: u64,
}

fn stamp(raw: &str) -> Result<u64, String> {
    // GitHub sends UTC seconds, npm adds milliseconds. Reject partial dates, especially
    // absent publication times, rather than treating them as releases from 1970.
    let err = "Invalid release timestamp.";
    let Some(utc) = raw.strip_suffix('Z') else {
        return Err(err.into());
    };
    let (date, ms) = utc.split_once('.').unwrap_or((utc, "000"));
    if !date.is_ascii()
        || date.len() != 19
        || &date[4..5] != "-"
        || &date[7..8] != "-"
        || &date[10..11] != "T"
        || &date[13..14] != ":"
        || &date[16..17] != ":"
        || ms.len() != 3
        || !ms.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(err.into());
    }
    let num = |s: &str| s.parse::<u32>().map_err(|_| err);
    let year = num(&date[..4])?;
    let month = num(&date[5..7])?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    if year < 2008
        || !(1..=days).contains(&num(&date[8..10])?)
        || num(&date[11..13])? > 23
        || num(&date[14..16])? > 59
        || num(&date[17..])? > 59
    {
        return Err(err.into());
    }
    Ok(crate::agents::iso_ms(raw).ok_or(err)?.div_ceil(1000))
}

pub(super) fn component(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.starts_with('-')
        && !s.ends_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
        && !matches!(
            s.split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

fn trusted(repo: &str, info: Repository, pin: Option<(u64, u64)>) -> Result<(u64, u64), String> {
    let identity = (info.id, info.owner.id);
    if !info.full_name.eq_ignore_ascii_case(repo)
        || info.private
        || identity.0 == 0
        || identity.1 == 0
        || pin.is_some_and(|p| p != identity)
    {
        return Err("GitHub repository or publisher changed. Automatic update stopped.".into());
    }
    Ok(identity)
}

fn checked_commit(commit: Commit) -> Result<String, String> {
    if commit.sha.len() != 40 || !commit.sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid commit ID.".into());
    }
    Ok(commit.sha)
}

pub(super) struct Github {
    metadata: Client,
    assets: Client,
    // Each scan owns a client. An approval gets a new client and fresh metadata.
    skill_heads: Mutex<std::collections::BTreeMap<(String, u64, u64), String>>,
    #[cfg(test)]
    pub fixture: Option<std::net::SocketAddr>,
}
impl Github {
    pub fn new() -> Result<Self, String> {
        let metadata = Client::builder()
            .user_agent("Consilium-GitHub-Updates")
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            metadata,
            assets: crate::update::release_download_client(Duration::from_secs(45))?,
            skill_heads: Mutex::default(),
            #[cfg(test)]
            fixture: None,
        })
    }
    fn get(&self, client: &Client, url: &str) -> reqwest::RequestBuilder {
        #[cfg(test)]
        if let Some(addr) = self.fixture {
            assert!(addr.ip().is_loopback());
            return client.get(format!(
                "http://{addr}/{}",
                url.strip_prefix("https://").unwrap()
            ));
        }
        client.get(url)
    }
    async fn bytes(&self, url: &str, cap: usize) -> Result<Vec<u8>, String> {
        let mut response = self
            .get(&self.metadata, url)
            .send()
            .await
            .map_err(|_| "Cannot contact the public update service.")?;
        if response.status().is_redirection() {
            return Err(
                "Repository moved. Automatic update stopped pending publisher review.".into(),
            );
        }
        if !response.status().is_success() {
            return Err(format!(
                "Public update service returned {}.",
                response.status()
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Interrupted metadata download.")?
        {
            if bytes.len() + chunk.len() > cap {
                return Err("Update metadata or skill exceeds the size limit.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
    async fn json<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        serde_json::from_slice(&self.bytes(url, 4 * 1024 * 1024).await?)
            .map_err(|_| "Invalid update metadata.".into())
    }
    pub async fn identify(
        &self,
        repo: &str,
        pin: Option<(u64, u64)>,
    ) -> Result<(u64, u64), String> {
        if !crate::update_source::valid(repo) {
            return Err("Use owner/repository for a public GitHub repository.".into());
        }
        trusted(
            repo,
            self.json(&format!("https://api.github.com/repos/{repo}"))
                .await?,
            pin,
        )
    }
    pub async fn head(&self, repo: &str) -> Result<String, String> {
        checked_commit(
            self.json(&format!("https://api.github.com/repos/{repo}/commits/HEAD"))
                .await?,
        )
    }
    pub async fn skill(
        &self,
        repo: &str,
        path: &str,
        pin: (u64, u64),
    ) -> Result<(String, String), String> {
        let key = (repo.to_ascii_lowercase(), pin.0, pin.1);
        let cached = self
            .skill_heads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .cloned();
        let sha = match cached {
            Some(sha) => sha,
            None => {
                self.identify(repo, Some(pin)).await?;
                let sha = self.head(repo).await?;
                self.skill_heads
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key, sha.clone());
                sha
            }
        };
        let bytes = self
            .bytes(
                &format!("https://raw.githubusercontent.com/{repo}/{sha}/{path}"),
                16 * 1024,
            )
            .await?;
        let text = std::str::from_utf8(&bytes).map_err(|_| "The skill is not UTF-8 text.")?;
        Ok((sha, content::skill_text(text)?))
    }
    pub async fn releases(&self, repo: &str) -> Result<Vec<Release>, String> {
        // A recent release may still be on hold. Include prior stable versions,
        // filtering drafts before deserialization (their published_at is null).
        let records: Vec<serde_json::Value> = self
            .json(&format!(
                "https://api.github.com/repos/{repo}/releases?per_page=30"
            ))
            .await?;
        records
            .into_iter()
            .filter(|r| r["draft"] == false && r["prerelease"] == false)
            .map(|r| {
                serde_json::from_value::<Release>(r)
                    .map_err(|_| "Invalid release metadata.".to_string())
            })
            .filter(|r| !matches!(r, Ok(r) if r.draft || r.prerelease || !component(&r.tag_name)))
            .collect()
    }
    pub async fn rea(&self, version: &str, release: &Release) -> Result<Download, String> {
        let name = format!("rea-agents-{version}.tgz");
        let url = format!("https://registry.npmjs.org/rea-agents/-/{name}");
        let json: serde_json::Value = self
            .json(&format!("https://registry.npmjs.org/rea-agents/{version}"))
            .await?;
        if json["name"] != "rea-agents"
            || json["version"] != version
            || json["repository"]["url"] != "git+https://github.com/morluto/rea.git"
            || json["dist"]["tarball"] != url
        {
            return Err("Unexpected REA package or repository.".into());
        }
        let integrity = json["dist"]["integrity"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha512-"))
            .ok_or("Missing npm integrity.")?;
        let digest = STANDARD
            .decode(integrity)
            .map_err(|_| "Invalid npm integrity.")?;
        let attestations: serde_json::Value = self
            .json(&format!(
                "https://registry.npmjs.org/-/npm/v1/attestations/rea-agents@{version}"
            ))
            .await?;
        check_rea_origin(&attestations, version, &release.target_commitish, &digest)?;
        // A registry upload may postdate its GitHub release.
        let response = self
            .metadata
            .head(&url)
            .send()
            .await
            .map_err(|_| "Cannot verify npm publication time.")?;
        if !response.status().is_success() {
            return Err("Cannot verify npm file timestamp.".into());
        }
        let last = response
            .headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|s| s.to_str().ok())
            .ok_or("Missing npm publication time.")?;
        let time = httpdate::parse_http_date(last)
            .map_err(|_| "Invalid npm publication time.")?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Invalid npm date.")?
            .as_secs();
        Ok(Download {
            name,
            url,
            digest: format!("sha512-{integrity}"),
            timestamp: stamp(&release.published_at)?.max(time),
            limit: MAX_BYTES,
        })
    }
    pub async fn fetch(&self, download: &Download, folder: &Path) -> Result<PathBuf, String> {
        let target = folder.join(&download.name);
        let mut response = self
            .get(&self.assets, &download.url)
            .timeout(Duration::from_secs(900))
            .send()
            .await
            .map_err(|_| "Could not download this update.")?;
        if response.status() != reqwest::StatusCode::OK
            || response
                .content_length()
                .is_some_and(|n| n > download.limit)
        {
            return Err(format!("No usable release file ({}).", response.status()));
        }
        let mut file = tokio::fs::File::create_new(&target)
            .await
            .map_err(|e| e.to_string())?;
        let mut sum = Checksum::for_digest(&download.digest);
        let mut bytes = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Interrupted update download.")?
        {
            bytes += chunk.len() as u64;
            if bytes > download.limit {
                return Err("Release file too large.".into());
            }
            file.write_all(&chunk).await.map_err(|e| e.to_string())?;
            sum.add(&chunk);
        }
        file.sync_all().await.map_err(|e| e.to_string())?;
        if bytes == 0 || (download.digest.starts_with("sha256:") && bytes != download.limit) {
            return Err("Release download was incomplete.".into());
        }
        if !download.digest.is_empty() {
            sum.check(&download.digest)?;
        }
        Ok(target)
    }
}

// The npm registry supplies this attribution separately from package.json. It
// is checked alongside the GitHub release commit, never treated as a verified
// signature. Both the 72-hour delay and explicit installer review still apply.
fn check_rea_origin(
    records: &serde_json::Value,
    version: &str,
    commit: &str,
    digest: &[u8],
) -> Result<(), String> {
    const SLSA: &str = "https://slsa.dev/provenance/v1";
    let err = "The npm publisher, workflow, commit or digest does not match the GitHub release.";
    let mut provenance = records["attestations"]
        .as_array()
        .ok_or(err)?
        .iter()
        .filter(|r| r["predicateType"] == SLSA);
    let payload = provenance.next().ok_or(err)?["bundle"]["dsseEnvelope"]["payload"]
        .as_str()
        .ok_or(err)?;
    let statement: serde_json::Value =
        serde_json::from_slice(&STANDARD.decode(payload).map_err(|_| err)?).map_err(|_| err)?;
    let build = &statement["predicate"]["buildDefinition"];
    let workflow = &build["externalParameters"]["workflow"];
    let github = &build["internalParameters"]["github"];
    let (repo, owner) = inventory::catalogue_pin("rea")?;
    // npm records GitHub IDs as decimal strings in the provenance statement.
    let github_id = |field: &str| {
        github[field]
            .as_str()
            .filter(|s| !s.starts_with(['+', '0']))
            .and_then(|s| s.parse::<u64>().ok())
    };
    let sum = crate::watchdog::hex_encode(digest);
    if provenance.next().is_some()
        || digest.len() != 64
        || commit.len() != 40
        || !commit.bytes().all(|b| b.is_ascii_hexdigit())
        || statement["predicateType"] != SLSA
        || statement["subject"]
            != serde_json::json!([{"name":format!("pkg:npm/rea-agents@{version}"),"digest":{"sha512":sum}}])
        || workflow["repository"] != "https://github.com/morluto/rea"
        || workflow["path"] != ".github/workflows/release.yml"
        || github_id("repository_id") != Some(repo)
        || github_id("repository_owner_id") != Some(owner)
        || build["resolvedDependencies"][0]["digest"]["gitCommit"] != commit
    {
        return Err(err.into());
    }
    Ok(())
}

enum Checksum {
    Sha256(Sha256),
    Sha512(Sha512),
}
impl Checksum {
    fn for_digest(digest: &str) -> Self {
        if digest.starts_with("sha512-") {
            Self::Sha512(Sha512::new())
        } else {
            Self::Sha256(Sha256::new())
        }
    }
    fn add(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha256(h) => h.update(bytes),
            Self::Sha512(h) => h.update(bytes),
        }
    }
    fn check(self, expected: &str) -> Result<(), String> {
        let actual = match self {
            Self::Sha256(h) => format!("sha256:{}", crate::watchdog::hex_encode(&h.finalize())),
            Self::Sha512(h) => format!("sha512-{}", STANDARD.encode(h.finalize())),
        };
        if actual != expected {
            return Err("Checksum mismatch. Kept the installed version.".into());
        }
        Ok(())
    }
}

impl Download {
    pub async fn verify(&self, path: &Path) -> Result<(), String> {
        let meta = tokio::fs::symlink_metadata(path)
            .await
            .map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > self.limit {
            return Err("Unexpected cached file.".into());
        }
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|e| e.to_string())?;
        let mut sum = Checksum::for_digest(&self.digest);
        let mut bytes = vec![0; 128 * 1024];
        loop {
            let n = file.read(&mut bytes).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            sum.add(&bytes[..n]);
        }
        sum.check(&self.digest)
    }
}
impl Release {
    pub fn asset(&self, repo: &str, name: &str, module: bool) -> Result<Download, String> {
        let mut matches = self.assets.iter().filter(|a| a.name == name);
        let asset = matches.next().ok_or("No matching release file.")?;
        // GitHub canonicalizes owner and repository casing. Tags and filenames
        // are still exact, as are the scheme, host and download route.
        let suffix = format!("/releases/download/{}/{name}", self.tag_name);
        let publisher = asset
            .browser_download_url
            .strip_prefix("https://github.com/")
            .and_then(|path| path.strip_suffix(&suffix));
        let limit = if module { 128 * 1024 } else { MAX_BYTES };
        if !component(name)
            || !component(&self.tag_name)
            || matches.next().is_some()
            || asset.state != "uploaded"
            || asset.size == 0
            || asset.size > limit
            || !publisher.is_some_and(|slug| slug.eq_ignore_ascii_case(repo))
        {
            return Err("Unexpected repository, version, size or release file.".into());
        }
        // Only module packages have a second, mandatory verification path. The installer
        // checks their signatures against the key which signed the existing module.
        let digest = match &asset.digest {
            None if module => String::new(),
            Some(value)
                if value.strip_prefix("sha256:").is_some_and(|hex| {
                    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
                }) =>
            {
                value.to_ascii_lowercase()
            }
            _ => return Err("Missing or invalid GitHub SHA-256.".into()),
        };
        Ok(Download {
            name: name.into(),
            url: asset.browser_download_url.clone(),
            digest,
            timestamp: stamp(&self.published_at)?.max(stamp(&asset.updated_at)?),
            limit: asset.size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_publication_must_match_the_pinned_workflow_commit_and_digest() {
        use serde_json::json;
        let commit = "b".repeat(40);
        let records = |owner: &str| {
            let kind = "https://slsa.dev/provenance/v1";
            let statement = json!({
                "predicateType":kind,
                "subject":[{"name":"pkg:npm/rea-agents@7.2.0","digest":{"sha512":"ab".repeat(64)}}],
                "predicate":{"buildDefinition":{
                    "externalParameters":{"workflow":{"repository":"https://github.com/morluto/rea","path":".github/workflows/release.yml"}},
                    "internalParameters":{"github":{"repository_id":"1209966933","repository_owner_id":owner}},
                    "resolvedDependencies":[{"digest":{"gitCommit":commit}}]
                }}
            });
            json!({"attestations":[{"predicateType":kind,"bundle":{"dsseEnvelope":{"payload":STANDARD.encode(statement.to_string())}}}]})
        };
        let original = records("76467478");
        assert!(check_rea_origin(&original, "7.2.0", &commit, &[0xab; 64]).is_ok());
        for invalid in ["111", "076467478", "+76467478", "76467478 ", ""] {
            assert!(check_rea_origin(&records(invalid), "7.2.0", &commit, &[0xab; 64]).is_err());
        }
        assert!(check_rea_origin(&original, "7.2.0", &"a".repeat(40), &[0xab; 64]).is_err());
        assert!(check_rea_origin(&original, "7.2.0", &commit, &[0xac; 64]).is_err());
    }

    #[test]
    fn transfer_recreation_and_private_repos_are_rejected() {
        let info = || Repository {
            full_name: "a/b".into(),
            owner: Owner { id: 2 },
            id: 1,
            private: false,
        };
        assert!(trusted("a/b", info(), Some((1, 2))).is_ok());
        assert!(trusted("a/b", info(), Some((1, 3))).is_err());
        assert!(trusted("a/b", info(), Some((2, 2))).is_err());
        assert!(trusted("other/b", info(), None).is_err());
        assert!(trusted(
            "a/b",
            Repository {
                private: true,
                ..info()
            },
            None
        )
        .is_err());
    }
    #[test]
    fn checksum_and_release_time_are_fail_closed() {
        assert!(stamp("2025-02-29T11:00:00Z").is_err());
        assert!(stamp("").is_err());
        let mut sum = Checksum::for_digest("sha256:");
        sum.add(b"tampered");
        assert!(sum.check(&format!("sha256:{}", hash("approved"))).is_err());
        let mut r = Release {
            target_commitish: String::new(),
            tag_name: "v1.0.1".into(),
            published_at: "2026-01-01T00:00:00Z".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: "app.zip".into(),
                updated_at: "2026-01-03T00:00:00Z".into(),
                state: "uploaded".into(),
                size: 32,
                browser_download_url: "https://github.com/a/b/releases/download/v1.0.1/app.zip"
                    .into(),
                digest: Some(format!("sha256:{}", "1".repeat(64))),
            }],
        };
        assert!(r.asset("a/c", "app.zip", false).is_err());
        assert_eq!(
            r.asset("A/B", "app.zip", false).unwrap().url,
            r.assets[0].browser_download_url
        );
        let original = r.assets[0].browser_download_url.clone();
        for invalid in [
            original.replace("v1.0.1", "V1.0.1"),
            original.replace("app.zip", "App.zip"),
            original.replace("github.com/", "github.com.example/"),
        ] {
            r.assets[0].browser_download_url = invalid;
            assert!(r.asset("a/b", "app.zip", false).is_err());
        }
        r.assets[0].browser_download_url = original;
        assert_eq!(
            r.asset("a/b", "app.zip", false).unwrap().timestamp,
            stamp("2026-01-03T00:00:00Z").unwrap()
        );
        r.assets[0].digest = None;
        assert!(r.asset("a/b", "app.zip", false).is_err());
    }
}
