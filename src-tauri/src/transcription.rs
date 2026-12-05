//! Offline speech-to-text for voice chat.
//!
//! The webview owns the microphone so one `MediaStream` can feed both this backend and the voice
//! visualizer. It sends normalized mono floating-point PCM here; Whisper runs locally and no
//! recording is written to disk or sent over the network. The only network operation is the
//! explicit, one-time model install.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use tokio_util::sync::CancellationToken;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const TARGET_RATE: u32 = 16_000;
const MIN_RATE: u32 = 8_000;
const MAX_RATE: u32 = 192_000;
const MAX_SECONDS: usize = 60;
const MODEL_FILE: &str = "ggml-base.en.bin";
const MODEL_BYTES: u64 = 147_964_211;
const MODEL_SHA256: &str = "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002";
// Pin the repository revision as well as the digest so an upstream replacement cannot change what
// Consilium installs.
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.en.bin";

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Status {
    pub installed: bool,
    pub downloading: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub model: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Transcript {
    pub request_id: String,
    pub text: String,
    pub audio_ms: u64,
}

/// Long-lived transcription state. The model is loaded once per app process and inference is
/// serialized: running two Whisper jobs at once makes a voice UI slower without helping latency.
pub struct Transcriber {
    data: PathBuf,
    context: Mutex<Option<Arc<WhisperContext>>>,
    requests: Arc<Mutex<HashMap<String, CancellationToken>>>,
    inference: Arc<Semaphore>,
    install: AsyncMutex<()>,
    downloading: AtomicBool,
    downloaded: AtomicU64,
}

impl Transcriber {
    pub fn open(data: &Path) -> Self {
        Self {
            data: data.to_path_buf(),
            context: Mutex::new(None),
            requests: Arc::new(Mutex::new(HashMap::new())),
            inference: Arc::new(Semaphore::new(1)),
            install: AsyncMutex::new(()),
            downloading: AtomicBool::new(false),
            downloaded: AtomicU64::new(0),
        }
    }

    fn model_path(&self) -> PathBuf {
        self.data.join("transcription").join(MODEL_FILE)
    }

    pub async fn status(&self) -> Result<Status, String> {
        cpu_check()?;
        let downloading = self.downloading.load(Ordering::Acquire);
        // Size alone cannot identify the pinned model: a truncated or replaced file can have the
        // expected length. Do not advertise capture as ready until the same digest check used by
        // installation and inference succeeds. While a download is active the final path cannot
        // become ready, so avoid hashing an old model on every progress poll.
        let installed = !downloading && verified_model(&self.model_path()).await?;
        Ok(Status {
            installed,
            downloading,
            downloaded_bytes: if installed {
                MODEL_BYTES
            } else {
                self.downloaded.load(Ordering::Relaxed)
            },
            total_bytes: MODEL_BYTES,
            model: "Whisper base.en".into(),
        })
    }

    /// Downloads the pinned model to a temporary file, verifies it, then publishes it.
    /// Repeated and concurrent calls are safe; only one download runs.
    pub async fn install_model(&self) -> Result<Status, String> {
        cpu_check()?;
        let _one_install = self.install.lock().await;
        let path = self.model_path();
        if verified_model(&path).await? {
            return self.status().await;
        }

        let parent = path
            .parent()
            .ok_or("the transcription model path has no parent folder")?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("create transcription model folder: {e}"))?;
        let part = parent.join(format!(".{MODEL_FILE}.download"));
        let _ = tokio::fs::remove_file(&part).await;
        self.downloaded.store(0, Ordering::Relaxed);
        self.downloading.store(true, Ordering::Release);
        let result = self.download_model(&part, &path).await;
        self.downloading.store(false, Ordering::Release);
        if result.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
            self.downloaded.store(0, Ordering::Relaxed);
        }
        result?;
        *self
            .context
            .lock()
            .map_err(|_| "transcription model cache is unavailable")? = None;
        self.status().await
    }

    async fn download_model(&self, part: &Path, path: &Path) -> Result<(), String> {
        let client = reqwest::Client::builder()
            .user_agent("Consilium-Transcription/1")
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| format!("model download client: {e}"))?;
        let mut response = client
            .get(MODEL_URL)
            .send()
            .await
            .map_err(|e| format!("model download failed: {e}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "model download returned HTTP {}",
                response.status()
            ));
        }
        if response
            .content_length()
            .is_some_and(|size| size != MODEL_BYTES)
        {
            return Err("the transcription model has an unexpected download size".into());
        }

        let mut file = tokio::fs::File::create(part)
            .await
            .map_err(|e| format!("create model download: {e}"))?;
        let mut digest = Sha256::new();
        let mut total = 0u64;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("read model download: {e}"))?
        {
            total = total
                .checked_add(chunk.len() as u64)
                .ok_or("the model download is too large")?;
            if total > MODEL_BYTES {
                return Err("the transcription model download exceeded its expected size".into());
            }
            digest.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("write model download: {e}"))?;
            self.downloaded.store(total, Ordering::Relaxed);
        }
        file.flush()
            .await
            .map_err(|e| format!("flush model download: {e}"))?;
        file.sync_all()
            .await
            .map_err(|e| format!("sync model download: {e}"))?;
        drop(file);

        let got = crate::watchdog::hex_encode(&digest.finalize());
        if total != MODEL_BYTES || got != MODEL_SHA256 {
            return Err(
                "the transcription model failed its size or SHA-256 check and was discarded".into(),
            );
        }
        if tokio::fs::try_exists(path)
            .await
            .map_err(|e| format!("inspect old transcription model: {e}"))?
        {
            tokio::fs::remove_file(path)
                .await
                .map_err(|e| format!("replace old transcription model: {e}"))?;
        }
        tokio::fs::rename(part, path)
            .await
            .map_err(|e| format!("publish transcription model: {e}"))?;
        Ok(())
    }

    pub fn cancel(&self, request_id: &str) -> bool {
        let token = self
            .requests
            .lock()
            .ok()
            .and_then(|requests| requests.get(request_id).cloned());
        if let Some(token) = token {
            token.cancel();
            true
        } else {
            false
        }
    }

    pub async fn transcribe(
        &self,
        request_id: String,
        samples: Vec<f32>,
        sample_rate: u32,
    ) -> Result<Transcript, String> {
        validate_request(&request_id, &samples, sample_rate)?;
        let audio_ms = (samples.len() as u64).saturating_mul(1_000) / u64::from(sample_rate);
        let pcm = resample_mono(&samples, sample_rate, TARGET_RATE);
        if is_silent(&pcm) {
            return Ok(Transcript {
                request_id,
                text: String::new(),
                audio_ms,
            });
        }

        let token = CancellationToken::new();
        {
            let mut requests = self
                .requests
                .lock()
                .map_err(|_| "transcription request registry is unavailable")?;
            if requests.contains_key(&request_id) {
                return Err("that transcription request is already running".into());
            }
            requests.insert(request_id.clone(), token.clone());
        }
        let _request = RequestGuard::new(self.requests.clone(), request_id.clone(), token.clone());

        let permit = tokio::select! {
            permit = self.inference.clone().acquire_owned() =>
                permit.map_err(|_| "transcription engine stopped")?,
            _ = token.cancelled() => return Err("transcription cancelled".into()),
        };
        let context = self.context().await?;
        if token.is_cancelled() {
            return Err("transcription cancelled".into());
        }

        let text = tokio::task::spawn_blocking(move || run_whisper(context, pcm, token))
            .await
            .map_err(|e| format!("transcription worker failed: {e}"))??;
        drop(permit);
        Ok(Transcript {
            request_id,
            text,
            audio_ms,
        })
    }

    async fn context(&self) -> Result<Arc<WhisperContext>, String> {
        cpu_check()?;
        if let Some(context) = self
            .context
            .lock()
            .map_err(|_| "transcription model cache is unavailable")?
            .clone()
        {
            return Ok(context);
        }
        let path = self.model_path();
        if !verified_model(&path).await? {
            return Err("The local transcription model is not installed. Download it once while online; after that, speech-to-text works offline.".into());
        }
        let loaded = tokio::task::spawn_blocking(move || {
            WhisperContext::new_with_params(&path, WhisperContextParameters::default())
                .map(Arc::new)
                .map_err(|e| format!("load local transcription model: {e}"))
        })
        .await
        .map_err(|e| format!("model loader failed: {e}"))??;
        *self
            .context
            .lock()
            .map_err(|_| "transcription model cache is unavailable")? = Some(loaded.clone());
        Ok(loaded)
    }
}

/// Check the x86 extensions pinned in `.cargo/config.toml` before entering Whisper.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn cpu_check() -> Result<(), String> {
    use std::arch::is_x86_feature_detected;
    check_cpu_features([
        ("SSE4.2", is_x86_feature_detected!("sse4.2")),
        ("AVX", is_x86_feature_detected!("avx")),
        ("AVX2", is_x86_feature_detected!("avx2")),
        ("FMA", is_x86_feature_detected!("fma")),
        ("F16C", is_x86_feature_detected!("f16c")),
        ("BMI2", is_x86_feature_detected!("bmi2")),
    ])
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn cpu_check() -> Result<(), String> {
    Ok(())
}

#[cfg(any(test, target_arch = "x86", target_arch = "x86_64"))]
fn check_cpu_features(features: [(&str, bool); 6]) -> Result<(), String> {
    let missing: Vec<_> = features
        .into_iter()
        .filter_map(|(name, supported)| (!supported).then_some(name))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Voice typing is unavailable because this processor is missing {}. Typing and read-aloud still work.",
        missing.join(", ")
    ))
}

struct RequestGuard {
    requests: Arc<Mutex<HashMap<String, CancellationToken>>>,
    id: String,
    token: CancellationToken,
}

impl RequestGuard {
    fn new(
        requests: Arc<Mutex<HashMap<String, CancellationToken>>>,
        id: String,
        token: CancellationToken,
    ) -> Self {
        Self {
            requests,
            id,
            token,
        }
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.token.cancel();
        if let Ok(mut requests) = self.requests.lock() {
            requests.remove(&self.id);
        }
    }
}

async fn verified_model(path: &Path) -> Result<bool, String> {
    verified_file(path, MODEL_BYTES, MODEL_SHA256).await
}

async fn verified_file(
    path: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
) -> Result<bool, String> {
    let metadata = match tokio::fs::metadata(path).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("inspect transcription model: {error}")),
    };
    if !metadata.is_file() || metadata.len() != expected_bytes {
        return Ok(false);
    }
    let path = path.to_path_buf();
    let expected_sha256 = expected_sha256.to_owned();
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut file =
            std::fs::File::open(path).map_err(|e| format!("open transcription model: {e}"))?;
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 128 * 1024];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|e| format!("read transcription model: {e}"))?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
        }
        Ok::<_, String>(crate::watchdog::hex_encode(&digest.finalize()) == expected_sha256)
    })
    .await
    .map_err(|e| format!("model verifier failed: {e}"))?
}

fn validate_request(request_id: &str, samples: &[f32], sample_rate: u32) -> Result<(), String> {
    if request_id.is_empty()
        || request_id.len() > 80
        || !request_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("transcription request IDs may contain only letters, numbers, '-' and '_' (up to 80 characters)".into());
    }
    if !(MIN_RATE..=MAX_RATE).contains(&sample_rate) {
        return Err(format!(
            "microphone sample rate must be between {MIN_RATE} and {MAX_RATE} Hz"
        ));
    }
    let max_samples = sample_rate as usize * MAX_SECONDS;
    if samples.is_empty() || samples.len() > max_samples {
        return Err(format!(
            "recordings must be between one sample and {MAX_SECONDS} seconds"
        ));
    }
    if samples
        .iter()
        .any(|sample| !sample.is_finite() || !(-1.0..=1.0).contains(sample))
    {
        return Err("microphone samples must be finite numbers between -1 and 1".into());
    }
    Ok(())
}

fn resample_mono(input: &[f32], source_rate: u32, target_rate: u32) -> Vec<f32> {
    if source_rate == target_rate {
        return input.to_vec();
    }
    let output_len = input.len().saturating_mul(target_rate as usize) / source_rate as usize;
    let scale = source_rate as f64 / target_rate as f64;
    (0..output_len)
        .map(|index| {
            let position = index as f64 * scale;
            let left = position.floor() as usize;
            let right = (left + 1).min(input.len() - 1);
            let fraction = (position - left as f64) as f32;
            input[left] + (input[right] - input[left]) * fraction
        })
        .collect()
}

fn is_silent(samples: &[f32]) -> bool {
    if samples.len() < TARGET_RATE as usize / 10 {
        return true;
    }
    let mut peak = 0.0f32;
    let mut squares = 0.0f64;
    for sample in samples {
        peak = peak.max(sample.abs());
        squares += f64::from(*sample) * f64::from(*sample);
    }
    let rms = (squares / samples.len() as f64).sqrt();
    peak < 0.01 || rms < 0.0015
}

unsafe extern "C" fn whisper_should_abort(data: *mut c_void) -> bool {
    // SAFETY: `run_whisper` keeps this boxed token alive until `WhisperState::full` returns, and
    // whisper.cpp invokes the callback only from within that call.
    let token = unsafe { &*(data.cast::<CancellationToken>()) };
    token.is_cancelled()
}

fn run_whisper(
    context: Arc<WhisperContext>,
    pcm: Vec<f32>,
    token: CancellationToken,
) -> Result<String, String> {
    let mut state = context
        .create_state()
        .map_err(|e| format!("start local transcription: {e}"))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism()
        .map_or(2, usize::from)
        .clamp(1, 8) as i32;
    params.set_n_threads(threads);
    params.set_language(Some("en"));
    params.set_translate(false);
    params.set_no_context(true);
    params.set_single_segment(false);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);

    // Keep a stable callback pointer without relying on whisper-rs 0.16's closure adapter, which
    // does not reclaim its allocation after inference.
    let abort_token = Box::new(token.clone());
    unsafe {
        params.set_abort_callback(Some(whisper_should_abort));
        params.set_abort_callback_user_data(
            (&*abort_token as *const CancellationToken)
                .cast_mut()
                .cast(),
        );
    }
    let result = state.full(params, &pcm);
    drop(abort_token);
    if token.is_cancelled() {
        return Err("transcription cancelled".into());
    }
    result.map_err(|e| format!("local transcription failed: {e}"))?;

    let text = state
        .as_iter()
        .filter_map(|segment| segment.to_str_lossy().ok())
        .map(|segment| segment.trim().to_string())
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if matches!(
        clean.to_ascii_lowercase().as_str(),
        "[blank_audio]" | "[silence]" | "(silence)"
    ) {
        Ok(String::new())
    } else {
        Ok(clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_check_names_missing_whisper_extensions() {
        let mut features = [
            ("SSE4.2", true),
            ("AVX", true),
            ("AVX2", true),
            ("FMA", true),
            ("F16C", true),
            ("BMI2", true),
        ];
        assert!(check_cpu_features(features).is_ok());
        features[4].1 = false;
        features[5].1 = false;
        assert_eq!(
            check_cpu_features(features).unwrap_err(),
            "Voice typing is unavailable because this processor is missing F16C, BMI2. Typing and read-aloud still work."
        );
    }

    #[test]
    fn validates_audio_bounds_and_request_ids() {
        assert!(validate_request("voice_12-a", &[0.0], 48_000).is_ok());
        assert!(validate_request("bad id", &[0.0], 48_000).is_err());
        assert!(validate_request("voice", &[f32::NAN], 48_000).is_err());
        assert!(validate_request("voice", &[1.01], 48_000).is_err());
        assert!(validate_request("voice", &[0.0], 1_000).is_err());
        assert!(validate_request("voice", &vec![0.0; 16_000 * (MAX_SECONDS + 1)], 16_000).is_err());
    }

    #[test]
    fn resamples_pcm_to_whispers_rate() {
        let input = [0.0, 0.25, 0.5, 0.75, 1.0];
        assert_eq!(resample_mono(&input, 32_000, 16_000), vec![0.0, 0.5]);
        assert_eq!(resample_mono(&input, 16_000, 16_000), input);
        let upsampled = resample_mono(&input, 16_000, 48_000);
        assert_eq!(upsampled.len(), 15);
        assert!((upsampled[3] - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn silence_is_rejected_before_loading_the_model() {
        assert!(is_silent(&vec![0.0; 16_000]));
        let mut speech = vec![0.0; 16_000];
        for (index, sample) in speech.iter_mut().enumerate() {
            *sample = ((index as f32 / 9.0).sin()) * 0.08;
        }
        assert!(!is_silent(&speech));
        assert!(is_silent(&vec![0.5; 100]));
    }

    #[tokio::test]
    async fn silent_audio_returns_empty_without_a_model() {
        let transcriber = Transcriber::open(Path::new("/model/does/not/exist"));
        let result = transcriber
            .transcribe("silent_1".into(), vec![0.0; 48_000], 48_000)
            .await
            .unwrap();
        assert_eq!(result.text, "");
        assert_eq!(result.audio_ms, 1_000);
    }

    #[tokio::test]
    async fn same_size_file_is_not_installed_without_the_pinned_digest() {
        let dir = std::env::temp_dir().join(format!(
            "consilium-transcription-model-{}",
            uuid::Uuid::new_v4()
        ));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let path = dir.join("model.bin");
        tokio::fs::write(&path, b"wrong model").await.unwrap();
        let matching_digest = crate::watchdog::hex_encode(&Sha256::digest(b"wrong model"));

        assert!(verified_file(&path, 11, &matching_digest).await.unwrap());
        assert!(!verified_file(&path, 11, MODEL_SHA256).await.unwrap());
        assert!(!verified_file(&path, 10, MODEL_SHA256).await.unwrap());

        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    #[test]
    fn cancellation_targets_only_a_live_request() {
        let transcriber = Transcriber::open(Path::new("/tmp"));
        let token = CancellationToken::new();
        transcriber
            .requests
            .lock()
            .unwrap()
            .insert("one".into(), token.clone());
        assert!(!transcriber.cancel("two"));
        assert!(transcriber.cancel("one"));
        assert!(token.is_cancelled());
    }
}
