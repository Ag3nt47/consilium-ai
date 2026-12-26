//! Only this installer writes to the optional voice cache. Downloaded assets are never executed
//! until they match the manifest. Python runtime dependencies live in each engine's own venv.
use super::{Artifact, Pack};
use crate::one_shot::{self, End};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tokio_util::sync::CancellationToken;

const RECEIPT: &str = "installed-version";

fn err(what: &str, error: impl std::fmt::Display) -> String {
    format!("{what}: {error}")
}

fn safe_leaf(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err("A voice cache path is a symbolic link.".into())
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(err("Inspect voice cache", error)),
    }
}

pub fn pack_dir(root: &Path, pack: &Pack) -> Result<PathBuf, String> {
    safe_leaf(root)?;
    let path = root.join(&pack.install_subdir);
    safe_leaf(&path)?;
    // A junction on Windows may also point outside the cache.
    if path.exists()
        && std::fs::canonicalize(&path)
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            != std::fs::canonicalize(root).ok()
    {
        return Err("Voice pack directory is outside the selected cache.".into());
    }
    Ok(path)
}

pub fn python(path: &Path) -> PathBuf {
    if cfg!(windows) {
        path.join("venv").join("Scripts").join("python.exe")
    } else {
        path.join("venv").join("bin").join("python")
    }
}

pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(path) = crate::searchpath::joined() {
        cmd.env("PATH", path);
    }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

pub fn installed(root: &Path, pack: &Pack) -> bool {
    let Ok(path) = pack_dir(root, pack) else {
        return false;
    };
    std::fs::read_to_string(path.join(RECEIPT)).ok().as_deref() == Some(&pack.version)
        && (pack.pip.is_empty() || python(&path).is_file())
        && pack.artifacts.iter().all(|asset| {
            let file = path.join(&asset.filename);
            safe_leaf(&file).is_ok()
                && std::fs::metadata(file)
                    .is_ok_and(|meta| meta.is_file() && meta.len() == asset.bytes)
        })
}

pub fn old_install(root: &Path, pack: &Pack) -> bool {
    pack_dir(root, pack)
        .ok()
        .is_some_and(|path| path.join(RECEIPT).is_file())
}

async fn checksum(path: &Path, asset: &Artifact) -> Result<bool, String> {
    safe_leaf(path)?;
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(err("Open voice asset", e)),
    };
    if file
        .metadata()
        .await
        .map_err(|e| err("Inspect voice asset", e))?
        .len()
        != asset.bytes
    {
        return Ok(false);
    }
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .await
            .map_err(|e| err("Read voice asset", e))?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok(crate::watchdog::hex_encode(&digest.finalize()) == asset.sha256)
}

async fn run(cmd: Command, token: &CancellationToken, timeout: Duration) -> Result<(), String> {
    // Nothing reads what it prints.
    let limits = one_shot::Limits { time: timeout, keep: one_shot::Keep::Ends(0), stop: Some(token) };
    let done = one_shot::run(cmd, None, limits)
        .await
        .map_err(|_| "Optional Python runtime could not start.")?;
    match done.end {
        End::Exited(status) if status.success() => Ok(()),
        End::Exited(status) => Err(format!("Optional Python runtime setup failed ({status}).")),
        End::Stopped => Err("Voice pack operation cancelled.".into()),
        End::OutOfTime | End::TooMuch => Err("Optional Python runtime setup timed out.".into()),
    }
}

async fn verify_runtime(dir: &Path, pack: &Pack, token: &CancellationToken) -> Result<(), String> {
    if pack.pip.is_empty() {
        return Ok(());
    }
    let expected = pack.pip.join(" ");
    let module = if pack.id == "kokoro" {
        "kokoro_onnx"
    } else {
        "piper_tts"
    };
    let mut cmd = command(python(dir));
    cmd.args(["-I", "-c", "import importlib,importlib.metadata as m,sys; assert all(m.version(p.split('==')[0]) == p.split('==')[1] for p in sys.argv[1].split()); importlib.import_module(sys.argv[2])", &expected, module]);
    run(cmd, token, Duration::from_secs(30)).await
}

pub async fn verify(root: &Path, pack: &Pack, token: &CancellationToken) -> Result<(), String> {
    let dir = pack_dir(root, pack)?;
    for asset in &pack.artifacts {
        if !checksum(&dir.join(&asset.filename), asset).await? {
            return Err(format!(
                "{} is missing or failed its SHA-256 check.",
                asset.filename
            ));
        }
    }
    verify_runtime(&dir, pack, token).await
}

async fn install_runtime(dir: &Path, pack: &Pack, token: &CancellationToken) -> Result<(), String> {
    if pack.pip.is_empty() || verify_runtime(dir, pack, token).await.is_ok() {
        return Ok(());
    }
    let env = dir.join("venv");
    safe_leaf(&env)?;
    if !python(dir).is_file() {
        // Prefer a Python version supported by both optional engines. No interpreter or system
        // package is installed by Consilium. The user may already have Python on PATH.
        let candidates: &[(&str, &[&str])] = if cfg!(windows) {
            &[
                ("py", &["-3.13"]),
                ("py", &["-3.12"]),
                ("py", &["-3.11"]),
                ("python", &[]),
            ]
        } else {
            &[
                ("python3.13", &[]),
                ("python3.12", &[]),
                ("python3.11", &[]),
                ("python3", &[]),
            ]
        };
        let mut ready = false;
        for (program, args) in candidates {
            let mut check = command(program);
            check.args(*args).args([
                "-c",
                "import sys; assert (3,10) <= sys.version_info[:2] < (3,14)",
            ]);
            if run(check, token, Duration::from_secs(10)).await.is_err() {
                continue;
            }
            let mut create = command(program);
            create.args(*args).args(["-m", "venv"]).arg(&env);
            run(create, token, Duration::from_secs(120)).await?;
            ready = true;
            break;
        }
        if !ready {
            return Err(
                "Install Python 3.10–3.13 to use optional local voice engines, then retry.".into(),
            );
        }
    }
    let mut pip = command(python(dir));
    pip.args([
        "-m",
        "pip",
        "--disable-pip-version-check",
        "--no-input",
        "install",
        "--no-cache-dir",
    ])
    .args(&pack.pip);
    run(pip, token, Duration::from_secs(900)).await?;
    verify_runtime(dir, pack, token).await
}

async fn download(dir: &Path, asset: &Artifact, token: &CancellationToken) -> Result<(), String> {
    let ready = dir.join(&asset.filename);
    if checksum(&ready, asset).await? {
        return Ok(());
    }
    let part = dir.join(format!("{}.part", asset.filename));
    safe_leaf(&part)?;
    let mut start = tokio::fs::metadata(&part)
        .await
        .map_or(0, |meta| meta.len());
    if start > asset.bytes || (start == asset.bytes && !checksum(&part, asset).await?) {
        tokio::fs::remove_file(&part)
            .await
            .map_err(|e| err("Discard invalid partial download", e))?;
        start = 0;
    }
    if start < asset.bytes {
        let client = reqwest::Client::builder()
            .user_agent("Consilium-Voice-Packs")
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| err("Voice download client", e))?;
        let mut request = client.get(&asset.url);
        if start > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={start}-"));
        }
        let mut response = tokio::select! {
            _ = token.cancelled() => return Err("Voice pack download cancelled.".into()),
            received = request.send() => received.map_err(|_| "Voice pack download failed. Check your connection and retry.")?,
        };
        if response.status() == reqwest::StatusCode::OK {
            start = 0;
        } else if response.status() != reqwest::StatusCode::PARTIAL_CONTENT
            || !response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|h| h.to_str().ok())
                .is_some_and(|h| {
                    h.starts_with(&format!("bytes {start}-"))
                        && h.ends_with(&format!("/{}", asset.bytes))
                })
        {
            return Err(format!(
                "Voice pack download returned HTTP {} or an unexpected range.",
                response.status()
            ));
        }
        if response
            .content_length()
            .is_some_and(|n| n != asset.bytes - start)
        {
            return Err("Voice pack download size differed from the manifest.".into());
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(start > 0)
            .truncate(start == 0)
            .open(&part)
            .await
            .map_err(|e| err("Open partial voice download", e))?;
        let mut total = start;
        loop {
            let chunk = tokio::select! {
                _ = token.cancelled() => return Err("Voice pack download cancelled. Retry to resume.".into()),
                chunk = response.chunk() => chunk.map_err(|_| "Voice pack download was interrupted. Retry to resume.")?,
            };
            let Some(chunk) = chunk else {
                break;
            };
            total += chunk.len() as u64;
            if total > asset.bytes {
                return Err("Voice pack download exceeded the manifest size.".into());
            }
            file.write_all(&chunk)
                .await
                .map_err(|e| err("Write partial voice download", e))?;
        }
        file.sync_all()
            .await
            .map_err(|e| err("Flush downloaded voice asset", e))?;
    }
    if !checksum(&part, asset).await? {
        // A short transfer can be retried from its existing prefix, but a completed wrong digest
        // must be discarded rather than published.
        if tokio::fs::metadata(&part)
            .await
            .is_ok_and(|m| m.len() == asset.bytes)
        {
            let _ = tokio::fs::remove_file(&part).await;
        }
        return Err("Voice pack failed its size or SHA-256 check.".into());
    }
    tokio::fs::rename(&part, &ready)
        .await
        .map_err(|e| err("Publish verified voice asset", e))
}

pub async fn install(root: &Path, pack: &Pack, token: &CancellationToken) -> Result<(), String> {
    let dir = pack_dir(root, pack)?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| err("Create voice cache", e))?;
    // Remove the readiness receipt before altering a package. An interrupted repair remains
    // explicitly uninstalled while the verified assets and resumable files can be reused.
    let receipt = dir.join(RECEIPT);
    safe_leaf(&receipt)?;
    if receipt.exists() {
        tokio::fs::remove_file(&receipt)
            .await
            .map_err(|e| err("Clear old voice receipt", e))?;
    }
    for artifact in &pack.artifacts {
        download(&dir, artifact, token).await?;
    }
    install_runtime(&dir, pack, token).await?;
    verify(root, pack, token).await?;
    if token.is_cancelled() {
        return Err("Voice pack operation cancelled.".into());
    }
    crate::store::write_atomic(&receipt, pack.version.as_bytes())
        .map_err(|e| err("Record voice pack install", e))
}

pub fn uninstall(root: &Path, pack: &Pack) -> Result<(), String> {
    let dir = pack_dir(root, pack)?;
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| err("Remove voice pack", e))?;
    }
    Ok(())
}

pub fn invalidate(root: &Path, pack: &Pack) -> Result<(), String> {
    let receipt = pack_dir(root, pack)?.join(RECEIPT);
    safe_leaf(&receipt)?;
    if receipt.is_file() {
        std::fs::remove_file(receipt).map_err(|e| err("Mark voice pack for repair", e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn model_checksum_requires_the_exact_pinned_bytes() {
        let root =
            std::env::temp_dir().join(format!("consilium-voice-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("asset.part");
        let expected = b"verified fixture";
        let asset = Artifact {
            filename: "asset".into(),
            url: "https://example.com/asset".into(),
            sha256: crate::watchdog::hex_encode(&Sha256::digest(expected)),
            bytes: expected.len() as u64,
        };
        std::fs::write(&file, expected).unwrap();
        assert!(checksum(&file, &asset).await.unwrap());
        let mut different = expected.to_vec();
        different[0] ^= 1;
        std::fs::write(&file, &different).unwrap();
        assert!(!checksum(&file, &asset).await.unwrap());
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
}
