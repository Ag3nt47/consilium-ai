//! The local model scout: which of the models installed on this computer suits it best.
//!
//! Ollama keeps every model that was ever pulled, and most are never added to the council. The
//! scout lists them all (`/api/tags`), estimates what each needs to run, compares that with this
//! computer's memory and processor, and ranks them. The best one can then be made the favourite
//! local AI: the one with the gold star on its council box, which Consilium starts first when the
//! cloud AIs run out or when the council or the human calls for a local model.
//!
//! The ranking is an estimate from file size, parameter count, quantisation and the model's name.
//! It measures memory, processor cores and the graphics card: NVIDIA cards on every system
//! (through `nvidia-smi`), AMD cards on Linux, and the graphics chip of an Apple Silicon Mac,
//! which shares the computer's memory. Other cards are not measured, so with one of those a
//! bigger model than the one it picks may also run well.

pub(crate) mod folder;

use crate::customai::LocalModel;
use crate::ollama::OllamaTagModel;
use serde::Serialize;

/// Memory left for everything else on the computer: the system, Consilium, a browser.
const RESERVE_MB: u64 = 3 * 1024;
/// A running model takes its file size, this much more for its working state, and a context.
const RUNTIME_FACTOR: f64 = 1.15;
const CONTEXT_MB: u64 = 1024;
/// At or below this share of the budget a model leaves room to spare.
const COMFORTABLE: f64 = 0.75;
/// A model file smaller than this is a pointer to a cloud model, not weights on this computer.
const SMALLEST_MODEL_MB: u64 = 50;
/// A personal watch list is not Council membership, an installed model or permission to run.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Pin {
    name: String,
    model: String,
}

pub(crate) fn pins(data: &std::path::Path) -> std::io::Result<Vec<Pin>> {
    let path = data.join("local-model-stars.json");
    let file = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    if !file.is_file() || file.len() > 16_384 {
        return Err(std::io::Error::other("Invalid local model list"));
    }
    let mut pins: Vec<Pin> = serde_json::from_reader(std::fs::File::open(path)?)?;
    pins.retain(|pin| {
        !pin.name.trim().is_empty() && pin.name.len() <= 80 && !pin.name.chars().any(char::is_control)
            && !pin.model.is_empty() && pin.model.len() <= 160
            && pin.model.bytes().all(|b| b.is_ascii_alphanumeric() || b"./:_-".contains(&b))
            && !crate::red_team::specialist_model(&pin.model)
    });
    Ok(pins)
}

/// A card with less memory than this is the one built into the processor, not one to load a model onto.
const SMALLEST_CARD_MB: u64 = 3 * 1024;

/// What the scout knows about this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub total_memory_mb: u64,
    pub available_memory_mb: u64,
    pub cores: usize,
    /// Memory of the graphics cards a model can be loaded onto, 0 when none was found.
    pub gpu_memory_mb: u64,
    /// The graphics chip shares the computer's memory (Apple Silicon), so a model that fits in
    /// memory runs on it.
    pub gpu_shared: bool,
}

/// What `nvidia-smi --query-gpu=memory.total --format=csv,noheader,nounits` lists, in MiB: one
/// line a card. Ollama spreads a model over several cards, so they count together.
fn nvidia_memory_mb(output: &str) -> u64 {
    output.lines().filter_map(|line| line.split_whitespace().next()?.trim_end_matches(',').parse::<u64>().ok()).sum()
}

/// The largest AMD card Linux lists under `drm` (`/sys/class/drm`), in MiB.
fn amd_memory_mb(drm: &std::path::Path) -> u64 {
    let Ok(cards) = std::fs::read_dir(drm) else { return 0 };
    cards
        .filter_map(|entry| entry.ok())
        // `card0`, not its outputs (`card0-HDMI-A-1`).
        .filter(|entry| entry.file_name().to_str().is_some_and(|name| name.starts_with("card") && !name.contains('-')))
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("device").join("mem_info_vram_total")).ok())
        .filter_map(|bytes| bytes.trim().parse::<u64>().ok())
        .map(|bytes| bytes / (1024 * 1024))
        .max()
        .unwrap_or(0)
}

/// The graphics memory a model can use here, and whether it is the computer's own memory.
/// Measured once: a card does not change while the app runs.
fn graphics() -> (u64, bool) {
    static GRAPHICS: std::sync::OnceLock<(u64, bool)> = std::sync::OnceLock::new();
    *GRAPHICS.get_or_init(|| {
        if std::env::consts::OS == "macos" && std::env::consts::ARCH == "aarch64" {
            return (0, true);
        }
        let nvidia = crate::ci::run_with_timeout(
            std::path::Path::new("nvidia-smi"),
            &std::env::temp_dir(),
            &["--query-gpu=memory.total", "--format=csv,noheader,nounits"],
            std::time::Duration::from_secs(4),
        )
        .map(|output| nvidia_memory_mb(&output))
        .unwrap_or(0);
        let amd = if std::env::consts::OS == "linux" { amd_memory_mb(std::path::Path::new("/sys/class/drm")) } else { 0 };
        let card = nvidia.max(amd);
        (if card >= SMALLEST_CARD_MB { card } else { 0 }, false)
    })
}

fn system_budget_mb(total_mb: u64) -> u64 {
    total_mb.saturating_sub(RESERVE_MB.max(total_mb / 5))
}

fn memory_needed_mb(size_mb: u64) -> u64 {
    (size_mb as f64 * RUNTIME_FACTOR) as u64 + CONTEXT_MB
}

impl Machine {
    pub fn sample() -> Machine {
        let pressure = crate::pressure::sample();
        let (gpu_memory_mb, gpu_shared) = graphics();
        Machine {
            total_memory_mb: pressure.total_memory_mb,
            available_memory_mb: pressure.available_memory_mb,
            cores: pressure.cores,
            gpu_memory_mb,
            gpu_shared,
        }
    }

    /// This computer in a few words, for the summary.
    fn described(&self) -> String {
        if self.gpu_memory_mb > 0 {
            format!("{} of memory, {} processor cores, {} of graphics memory", gib(self.total_memory_mb), self.cores, gib(self.gpu_memory_mb))
        } else if self.gpu_shared {
            format!("{} of memory shared with its graphics chip, {} processor cores", gib(self.total_memory_mb), self.cores)
        } else {
            format!("{} of memory, {} processor cores", gib(self.total_memory_mb), self.cores)
        }
    }

    /// The most memory a model should take here.
    pub fn budget_mb(&self) -> u64 {
        system_budget_mb(self.total_memory_mb)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Runs with memory to spare.
    Comfortable,
    /// Runs, with little left for anything else.
    Tight,
    /// Needs more memory than this computer can give it.
    TooBig,
    /// Not a model that can sit in the council: an embedding model, or a pointer to a cloud one.
    NotForChat,
}

/// One installed model, as ranked for this computer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    /// Ollama's tag, e.g. `qwen2.5-coder:7b`.
    pub model: String,
    pub name: String,
    /// The council AI that already uses this model, if any.
    pub agent: Option<String>,
    /// That AI is a member of the council now.
    pub in_council: bool,
    pub size_mb: u64,
    pub needs_mb: u64,
    /// Parameters in billions, read from Ollama or worked out from the name or the size.
    pub parameters_b: f32,
    pub coder: bool,
    pub fit: Fit,
    pub score: u32,
    /// Why it ranks where it does, in plain words.
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub machine: Machine,
    pub budget_mb: u64,
    /// Best first; models that can't be used here come last.
    pub candidates: Vec<Candidate>,
    /// The tag of the model the scout recommends, when any can run here.
    pub best: Option<String>,
    /// Installed models that can run here and are not in the council.
    pub unused: usize,
    pub summary: String,
}

fn gib(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

/// Ollama treats a tag with no version as `:latest`.
pub(crate) fn canonical(tag: &str) -> String {
    let tag = tag.trim().to_lowercase();
    if tag.rsplit('/').next().is_some_and(|last| last.contains(':')) { tag } else { format!("{tag}:latest") }
}

/// "7.6B" or "494.03M" as billions.
pub(crate) fn billions(text: &str) -> Option<f32> {
    let text = text.trim().to_lowercase();
    let (number, scale) = match text.chars().last()? {
        'b' => (&text[..text.len() - 1], 1.0),
        'm' => (&text[..text.len() - 1], 0.001),
        _ => return None,
    };
    let value: f32 = number.parse().ok()?;
    (value > 0.0 && number.starts_with(|c: char| c.is_ascii_digit())).then_some(value * scale)
}

fn parameters(model: &OllamaTagModel) -> f32 {
    model
        .details
        .as_ref()
        .and_then(|details| billions(&details.parameter_size))
        // `qwen2.5-coder:7b`, `llama3.1:70b-instruct-q4_K_M`, `smollm:135m`
        .or_else(|| model.name.split([':', '-', '_', '/']).find_map(billions))
        // A 4-bit model is about 0.62 GB per billion parameters.
        .unwrap_or(model.size as f32 / 1_073_741_824.0 / 0.62)
}

fn has_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

fn not_for_chat(model: &OllamaTagModel, size_mb: u64) -> Option<&'static str> {
    let name = model.name.to_lowercase();
    let family = model.details.as_ref().map(|details| details.family.to_lowercase()).unwrap_or_default();
    if family.contains("bert") || has_any(&name, &["embed", "bge-", "minilm", "rerank", "-e5", "e5-"]) {
        return Some("an embedding model: it turns text into numbers and cannot hold a conversation");
    }
    if name.ends_with("-cloud") || name.ends_with(":cloud") || size_mb < SMALLEST_MODEL_MB {
        return Some("a pointer to a cloud model, not a model on this computer");
    }
    None
}

pub(crate) fn is_coder(name: &str) -> bool {
    has_any(&name.to_lowercase(), &["coder", "code", "devstral", "starcoder", "codestral", "granite-code"])
}

/// Quantised below four bits a model loses noticeably more than it saves.
fn low_precision(model: &OllamaTagModel) -> bool {
    let from_details = model.details.as_ref().map(|details| details.quantization_level.to_lowercase()).unwrap_or_default();
    let text = format!("{from_details} {}", model.name.to_lowercase());
    has_any(&text, &["q2", "q3", "iq1", "iq2", "iq3"])
}

fn candidate(model: &OllamaTagModel, machine: &Machine, council: &[LocalModel], members: &[String]) -> Candidate {
    let size_mb = model.size / (1024 * 1024);
    let needs_mb = memory_needed_mb(size_mb);
    let budget = machine.budget_mb();
    let parameters_b = parameters(model);
    let coder = is_coder(&model.name);
    let tag = canonical(&model.name);
    let agent = council
        .iter()
        .filter(|entry| entry.runner == "ollama" && entry.host.as_deref().is_none_or(|host| host == "local"))
        .find(|entry| canonical(&entry.model) == tag)
        .map(|entry| entry.id.clone());
    let in_council = agent.as_ref().is_some_and(|id| members.contains(id));
    let mut out = Candidate {
        model: model.name.clone(),
        name: crate::ollama::clean_name(&model.name),
        agent,
        in_council,
        size_mb,
        needs_mb,
        parameters_b,
        coder,
        fit: Fit::NotForChat,
        score: 0,
        why: String::new(),
    };
    if let Some(reason) = not_for_chat(model, size_mb) {
        out.why = format!("Not ranked: {reason}.");
        return out;
    }
    // A computer whose memory could not be read is not one where nothing fits: the model is
    // ranked by what it is, and the reason says the fit is not known.
    let measured = machine.total_memory_mb > 0;
    // What fits on the graphics card does not take the computer's memory; a model larger than
    // the card is split between the two.
    let card = machine.gpu_memory_mb;
    let on_card = card > 0 && needs_mb <= card;
    let room = budget + card;
    if measured && !on_card && needs_mb > room {
        out.fit = Fit::TooBig;
        out.why = if card > 0 {
            format!(
                "Too big for this computer: it needs about {}; the graphics card holds {} and {} of memory can be spared.",
                gib(needs_mb), gib(card), gib(budget)
            )
        } else {
            format!(
                "Too big for this computer: it needs about {} and {} can be spared of the {} installed.",
                gib(needs_mb), gib(budget), gib(machine.total_memory_mb)
            )
        };
        return out;
    }
    out.fit = if on_card || !measured || needs_mb as f64 <= room as f64 * COMFORTABLE { Fit::Comfortable } else { Fit::Tight };
    // More parameters answer better, with less gained from each doubling.
    let mut score = (f64::from(parameters_b) + 1.0).log2() * 100.0;
    let mut why = vec![format!("{parameters_b:.1} billion parameters, needs about {}", gib(needs_mb))];
    if coder {
        score *= 1.2;
        why.push("trained for code".into());
    }
    if low_precision(model) {
        score *= 0.8;
        why.push("heavily compressed, so less accurate".into());
    }
    if on_card {
        why.push(format!("fits on the graphics card ({})", gib(card)));
    } else if !measured {
        why.push("this computer's memory could not be read, so whether it fits is not known".into());
    } else if out.fit == Fit::Tight {
        score *= 0.7;
        why.push("fits, with little memory left for anything else".into());
    } else {
        why.push("fits with room to spare".into());
    }
    // Without a graphics card a model answers at roughly this pace per core; past it, replies
    // crawl. A card that holds the whole model, or an Apple chip, takes that work.
    let heavy = f64::from(parameters_b) > machine.cores as f64 * 2.0;
    if on_card || machine.gpu_shared {
        if heavy && machine.gpu_shared {
            why.push("the Mac's graphics chip runs it".into());
        }
    } else if card > 0 {
        why.push(format!("larger than the graphics card ({}), so part of it runs on the processor", gib(card)));
        if heavy {
            score *= 0.8;
        }
    } else if heavy {
        score *= 0.6;
        why.push(format!("slow on {} processor cores unless a graphics card helps", machine.cores));
    }
    if out.agent.is_some() {
        score *= 1.03;
    }
    out.score = score.round() as u32;
    let mut why = why.join("; ");
    if let Some(first) = why.get(..1).map(str::to_uppercase) {
        why.replace_range(..1, &first);
    }
    out.why = format!("{why}.");
    out
}

/// Every installed model ranked for this computer. `council` is the local models already added
/// to Consilium and `members` the ids in the council now.
pub fn rank(models: &[OllamaTagModel], machine: Machine, council: &[LocalModel], members: &[String]) -> Report {
    let mut candidates: Vec<Candidate> = models.iter()
        .filter(|model| crate::red_team::private_local_tag(&model.name, council).is_none())
        .map(|model| candidate(model, &machine, council, members)).collect();
    candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.size_mb.cmp(&b.size_mb)).then_with(|| a.model.cmp(&b.model)));
    let usable = |c: &&Candidate| matches!(c.fit, Fit::Comfortable | Fit::Tight)
        && !crate::red_team::specialist_model(&c.model) && !c.agent.as_deref().is_some_and(crate::red_team::specialist);
    let best = candidates.iter().find(usable);
    let unused = candidates.iter().filter(usable).filter(|c| !c.in_council).count();
    let summary = match best {
        None if candidates.is_empty() && !models.is_empty() => {
            "No installed models are available for automatic local backup.".into()
        }
        None if !candidates.is_empty() && candidates.iter().all(|c| crate::red_team::specialist_model(&c.model)) => {
            "The installed models are available separately as specialist reviewers.".into()
        }
        None if candidates.is_empty() => {
            "Ollama has no models installed. Pull one first, for example `ollama pull qwen2.5-coder:7b`.".to_string()
        }
        None => format!(
            "None of the {} installed models can run in the {} this computer can spare. Pull a smaller one, for example `ollama pull qwen2.5-coder:3b`.",
            candidates.len(), gib(machine.budget_mb())
        ),
        Some(best) => {
            let place = match (&best.agent, best.in_council) {
                (Some(_), true) => "It is already in the council.",
                (Some(_), false) => "It was added to Consilium but is not in the council.",
                (None, _) => "It is installed but has never been added to the council.",
            };
            format!("{} is the best fit for this computer ({}). {} {place}", best.model, machine.described(), best.why)
        }
    };
    Report { machine, budget_mb: machine.budget_mb(), best: best.map(|c| c.model.clone()), unused, candidates, summary }
}

/// Asks Ollama what is installed and ranks it for this computer.
pub async fn scan(base_url: Option<&str>, members: &[String]) -> Result<Report, String> {
    let models = crate::ollama::list_models(base_url).await?;
    let machine = tokio::task::spawn_blocking(Machine::sample).await.map_err(|e| e.to_string())?;
    Ok(rank(&models, machine, &crate::customai::local_models(), members))
}

/// Makes `model` (an installed Ollama tag) the favourite local AI: adds it to Consilium and to
/// the council if it isn't there, and puts it first in the fallback order. Returns its id.
pub async fn adopt(config: &crate::config::Config, model: &str, base_url: Option<&str>) -> Result<String, String> {
    if crate::red_team::private_tag(model).is_some() {
        return Err("Red Team AI models are separate from automatic local backups.".into());
    }
    if crate::red_team::blue_catalog_id(model).is_some() {
        return Err("Blue Team AI models are separate from automatic local backups.".into());
    }
    let installed = crate::ollama::list_models(base_url).await?;
    let wanted = canonical(model);
    let found = installed
        .iter()
        .find(|m| canonical(&m.name) == wanted)
        .ok_or_else(|| format!("Ollama no longer lists {model}. Scan again."))?;
    let report = rank(std::slice::from_ref(found), tokio::task::spawn_blocking(Machine::sample).await.map_err(|e| e.to_string())?,
        &crate::customai::local_models(), &config.get().members);
    let ranked = report.candidates.first().ok_or("Choose a regular local model for automatic backup.")?;
    if crate::red_team::specialist_model(&ranked.model) || ranked.agent.as_deref().is_some_and(crate::red_team::specialist) {
        return Err("Choose a regular local model for automatic backup.".into());
    }
    if !matches!(ranked.fit, Fit::Comfortable | Fit::Tight) {
        return Err(ranked.why.clone());
    }
    let id = match &ranked.agent {
        Some(id) => id.clone(),
        None => {
            let custom = crate::ollama::to_custom_ai(found, base_url)?;
            let tag = found.name.rsplit('/').next().and_then(|last| last.split(':').nth(1)).unwrap_or("local");
            let name = free_name(&custom.name, tag, &|name| {
                let id = crate::customai::slug(name);
                id.len() < 2 || crate::agents::by_id(&id).is_some()
            });
            crate::customai::add(&name, &custom.base_url, &custom.model, true)?
        }
    };
    config.join_local_models(std::slice::from_ref(&id))?;
    if !config.is_member(&id) {
        config.set_member(&id, true)?;
    }
    // The saved order can still name a local AI that has since been removed, and saving one that
    // does would be refused.
    let order = config.get().local_ai_fallback_order.into_iter().filter(|id| crate::agents::is_local_id(id)).collect();
    config.set_local_ai_preferences(Some(id.clone()), order)?;
    Ok(id)
}

/// The most characters a council AI's name may have (see `customai::validate`).
const NAME_CHARS: usize = 24;

/// A name for a model that is new to the council: short enough to be accepted, and not one that
/// `taken` says another AI already answers to. Two tags of one model ("qwen2.5-coder:7b" and
/// ":14b") clean to the same name, so the second carries its tag, and a third a number.
fn free_name(name: &str, tag: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let fitted = |suffix: &str| {
        let room = NAME_CHARS.saturating_sub(suffix.chars().count());
        format!("{}{suffix}", name.trim().chars().take(room).collect::<String>().trim_end())
    };
    let tagged = fitted(&format!(" {tag}"));
    [fitted(""), tagged.clone()]
        .into_iter()
        .chain((2..100).map(|n| fitted(&format!(" {tag} {n}"))))
        .find(|candidate| !taken(candidate))
        .unwrap_or(tagged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ollama::OllamaModelDetails;

    const GB: u64 = 1024 * 1024 * 1024;

    fn model(name: &str, size_gb: f64, parameters: &str, quantisation: &str, family: &str) -> OllamaTagModel {
        OllamaTagModel {
            name: name.into(),
            model: name.into(),
            size: (size_gb * GB as f64) as u64,
            digest: String::new(),
            details: Some(OllamaModelDetails {
                format: "gguf".into(),
                family: family.into(),
                parameter_size: parameters.into(),
                quantization_level: quantisation.into(),
            }),
        }
    }

    fn installed() -> Vec<OllamaTagModel> {
        vec![
            model("llama3.2:latest", 2.0, "3.2B", "Q4_K_M", "llama"),
            model("qwen2.5-coder:7b", 4.7, "7.6B", "Q4_K_M", "qwen2"),
            model("llama3.1:8b", 4.9, "8.0B", "Q4_K_M", "llama"),
            model("qwen2.5-coder:14b", 9.0, "14.8B", "Q4_K_M", "qwen2"),
            model("qwen2.5-coder:32b", 19.9, "32.8B", "Q4_K_M", "qwen2"),
            model("llama3.3:70b", 42.5, "70.6B", "Q4_K_M", "llama"),
            model("nomic-embed-text:latest", 0.27, "137M", "F16", "nomic-bert"),
            model("gpt-oss:120b-cloud", 0.0, "", "", ""),
        ]
    }

    fn machine(memory_gb: u64, cores: usize) -> Machine {
        Machine { total_memory_mb: memory_gb * 1024, available_memory_mb: memory_gb * 512, cores, gpu_memory_mb: 0, gpu_shared: false }
    }

    #[test]
    fn separate_catalogue_cards_never_become_the_default_local_backup() {
        let models = [
            model("fixture-private-reviewer:latest", 5.0, "2.6B", "BF16", "lfm2"),
            model("blueteam-gguf:Q4_K_M", 1.0, "1.5B", "Q4_K_M", "llama"),
            model("hf.co/Rumiii/Qwen4-35B-A3B-CyberDefence-GGUF:q8_0", 4.0, "35B", "Q8_0", "qwen"),
            model("local:1b", 1.0, "1B", "Q4", "llama"),
        ];
        let report = rank(&models, machine(16, 8), &[], &[]);
        assert_eq!(report.best.as_deref(), Some("local:1b"));
        assert_eq!(report.unused, 1);
        let private = rank(&models[..1], machine(16, 8), &[], &[]);
        assert!(private.best.is_none() && private.candidates.is_empty());
        let specialists = rank(&models[..3], machine(16, 8), &[], &[]);
        assert!(specialists.best.is_none());
        assert_eq!(specialists.unused, 0);
        assert_eq!(specialists.candidates.len(), 2, "only the Blue Team scans remain visible");
        let blue = specialists.candidates.iter().find(|card| card.model == models[1].name).unwrap();
        assert_eq!(blue.size_mb, 1024);
        assert!(matches!(blue.fit, Fit::Comfortable | Fit::Tight));
        let alias = LocalModel {
            id: "fixture-scout".into(), name: "fixture-private-reviewer".into(),
            model: "library/local:1b".into(), runner: "ollama".into(), host: None,
        };
        let aliased = rank(&models[3..], machine(16, 8), &[alias], &[]);
        assert!(aliased.best.is_none() && aliased.candidates.is_empty());
    }

    #[test]
    fn a_graphics_card_earns_a_bigger_model_than_memory_and_cores_alone() {
        // 32 GB and 8 cores alone: the 32-billion model fits in memory but would crawl.
        assert_eq!(best(32, 8).as_deref(), Some("qwen2.5-coder:14b"));
        // With a 24 GB card it runs on the card, and the summary says what was measured.
        let card = Machine { gpu_memory_mb: 24 * 1024, ..machine(32, 8) };
        let report = rank(&installed(), card, &[], &[]);
        assert_eq!(report.best.as_deref(), Some("qwen2.5-coder:32b"));
        let best = &report.candidates[0];
        assert!(best.fit == Fit::Comfortable && best.why.contains("fits on the graphics card (24.0 GB)") && !best.why.contains("slow on"), "{best:?}");
        assert!(report.summary.contains("(32.0 GB of memory, 8 processor cores, 24.0 GB of graphics memory)"), "{}", report.summary);
        // A model larger than the card is split, which is said, and is too big only past both.
        let roomy = rank(&installed(), Machine { gpu_memory_mb: 24 * 1024, ..machine(64, 8) }, &[], &[]);
        assert_eq!(roomy.best.as_deref(), Some("qwen2.5-coder:32b"), "what runs wholly on the card beats a bigger model that is split");
        let seventy = roomy.candidates.iter().find(|c| c.model == "llama3.3:70b").unwrap();
        assert!(seventy.fit != Fit::TooBig && seventy.why.contains("larger than the graphics card (24.0 GB), so part of it runs on the processor"), "{seventy:?}");
        let small = rank(&installed(), Machine { gpu_memory_mb: 8 * 1024, ..machine(16, 8) }, &[], &[]);
        let seventy = small.candidates.iter().find(|c| c.model == "llama3.3:70b").unwrap();
        assert!(seventy.fit == Fit::TooBig && seventy.why.contains("the graphics card holds 8.0 GB"), "{seventy:?}");
        // An Apple chip shares the memory: what fits is not marked slow for its core count.
        let mac = rank(&installed(), Machine { gpu_shared: true, ..machine(64, 10) }, &[], &[]);
        assert_eq!(mac.best.as_deref(), Some("qwen2.5-coder:32b"));
        assert!(mac.summary.contains("64.0 GB of memory shared with its graphics chip, 10 processor cores"), "{}", mac.summary);
        assert!(!mac.candidates[0].why.contains("slow on"), "{:?}", mac.candidates[0]);
    }

    #[test]
    fn graphics_memory_is_read_from_what_the_system_reports() {
        assert_eq!(nvidia_memory_mb("24564\n"), 24564);
        assert_eq!(nvidia_memory_mb("24564\r\n24564\r\n"), 49128, "two cards hold one model between them");
        assert_eq!(nvidia_memory_mb("24564 MiB\n"), 24564);
        assert_eq!(nvidia_memory_mb("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.\n"), 0);
        assert_eq!(nvidia_memory_mb(""), 0);

        let drm = std::env::temp_dir().join(format!("consilium-drm-{}", uuid::Uuid::new_v4()));
        for (card, bytes) in [("card0", "536870912"), ("card1", "17163091968"), ("card1-DP-1", "99999999999999")] {
            std::fs::create_dir_all(drm.join(card).join("device")).unwrap();
            std::fs::write(drm.join(card).join("device").join("mem_info_vram_total"), format!("{bytes}\n")).unwrap();
        }
        std::fs::create_dir_all(drm.join("card2").join("device")).unwrap();
        assert_eq!(amd_memory_mb(&drm), 16368, "the largest card, not an output of one");
        assert_eq!(amd_memory_mb(&drm.join("missing")), 0);
        let _ = std::fs::remove_dir_all(drm);
        // Whatever this computer has, sampling it does not fail.
        let here = Machine::sample();
        assert!(here.cores >= 1 && !(here.gpu_shared && here.gpu_memory_mb > 0));
    }

    fn best(memory_gb: u64, cores: usize) -> Option<String> {
        rank(&installed(), machine(memory_gb, cores), &[], &[]).best
    }

    #[test]
    fn the_best_model_is_the_most_capable_one_this_computer_runs_with_room_to_spare() {
        // A small laptop gets the small model; more memory earns a bigger one, never one that
        // would leave the computer with nothing.
        assert_eq!(best(8, 8).as_deref(), Some("llama3.2:latest"));
        assert_eq!(best(16, 8).as_deref(), Some("qwen2.5-coder:7b"), "a coder beats a general model of the same class");
        assert_eq!(best(32, 12).as_deref(), Some("qwen2.5-coder:14b"));
        assert_eq!(best(64, 24).as_deref(), Some("qwen2.5-coder:32b"));
        assert_eq!(best(128, 48).as_deref(), Some("llama3.3:70b"));
        assert_eq!(best(64, 16).as_deref(), Some("qwen2.5-coder:14b"), "32 billion parameters crawl on 16 cores");
        // Plenty of memory but few cores: a model that would crawl loses to one that answers.
        assert_eq!(best(64, 4).as_deref(), Some("qwen2.5-coder:7b"));
        assert_eq!(best(4, 4), None, "nothing installed fits in 1 GB");

        let report = rank(&installed(), machine(16, 8), &[], &[]);
        assert_eq!(report.budget_mb, 16 * 1024 - 16 * 1024 / 5);
        let by_name = |name: &str| report.candidates.iter().find(|c| c.model == name).unwrap();
        assert_eq!(by_name("qwen2.5-coder:7b").fit, Fit::Comfortable);
        assert_eq!(by_name("qwen2.5-coder:14b").fit, Fit::Tight);
        assert_eq!(by_name("qwen2.5-coder:32b").fit, Fit::TooBig);
        assert!(by_name("qwen2.5-coder:32b").why.starts_with("Too big for this computer: it needs about 23.9 GB and 12.8 GB can be spared"));
        assert_eq!(by_name("nomic-embed-text:latest").fit, Fit::NotForChat);
        assert!(by_name("gpt-oss:120b-cloud").why.contains("pointer to a cloud model"));
        assert_eq!(by_name("qwen2.5-coder:7b").why, "7.6 billion parameters, needs about 6.4 GB; trained for code; fits with room to spare.");
        // Usable ones first, best first; the rest keep score 0.
        let order: Vec<&str> = report.candidates.iter().map(|c| c.model.as_str()).collect();
        assert_eq!(&order[..4], ["qwen2.5-coder:7b", "qwen2.5-coder:14b", "llama3.1:8b", "llama3.2:latest"]);
        assert!(report.candidates[4..].iter().all(|c| c.score == 0));
        assert_eq!(report.unused, 4);
        assert!(report.summary.starts_with("qwen2.5-coder:7b is the best fit for this computer (16.0 GB of memory, 8 processor cores)."));
        assert!(report.summary.ends_with("It is installed but has never been added to the council."));
    }

    #[test]
    fn models_already_in_the_council_are_recognised_and_the_rest_counted_as_unused() {
        let local = |id: &str, model: &str, runner: &str, host: Option<&str>| LocalModel {
            id: id.into(), name: id.into(), model: model.into(), runner: runner.into(), host: host.map(str::to_string),
        };
        let council = vec![
            local("llama", "llama3.2", "ollama", None),
            local("qwencoder", "QWEN2.5-coder:7b", "ollama", Some("local")),
            local("studio", "llama3.1:8b", "lm-studio", None),
            local("far", "qwen2.5-coder:14b", "ollama", Some("node-7")),
        ];
        let report = rank(&installed(), machine(16, 8), &council, &["gpt".into(), "llama".into()]);
        let by_name = |name: &str| report.candidates.iter().find(|c| c.model == name).unwrap();
        assert_eq!((by_name("llama3.2:latest").agent.as_deref(), by_name("llama3.2:latest").in_council), (Some("llama"), true));
        assert_eq!((by_name("qwen2.5-coder:7b").agent.as_deref(), by_name("qwen2.5-coder:7b").in_council), (Some("qwencoder"), false));
        assert_eq!(by_name("llama3.1:8b").agent, None, "another runner's copy is not Ollama's");
        assert_eq!(by_name("qwen2.5-coder:14b").agent, None, "nor is one that runs on another computer");
        assert_eq!(report.unused, 3);
        assert!(report.summary.ends_with("It was added to Consilium but is not in the council."));

        let none = rank(&[], machine(16, 8), &[], &[]);
        assert!(none.best.is_none() && none.summary.starts_with("Ollama has no models installed."));
        let small = rank(&installed(), machine(4, 4), &[], &[]);
        assert!(small.summary.starts_with("None of the 8 installed models can run in the 1.0 GB this computer can spare."));
    }

    #[test]
    fn size_and_precision_are_read_from_whatever_ollama_reports() {
        let bare = |name: &str, size_gb: f64| OllamaTagModel {
            name: name.into(), model: name.into(), size: (size_gb * GB as f64) as u64, digest: String::new(), details: None,
        };
        assert!((parameters(&bare("llama3.1:70b-instruct-q4_K_M", 42.0)) - 70.0).abs() < 0.01);
        assert!((parameters(&bare("smollm:135m", 0.09)) - 0.135).abs() < 0.001);
        assert!((parameters(&bare("phi4:latest", 9.1)) - 14.7).abs() < 0.1, "from the size when the name has none");
        assert!((parameters(&model("x:latest", 1.0, "494.03M", "Q8_0", "qwen2")) - 0.494).abs() < 0.001);
        assert_eq!(billions("q4"), None);
        assert_eq!(canonical("Llama3.2"), "llama3.2:latest");
        assert_eq!(canonical("registry.example:5000/team/model"), "registry.example:5000/team/model:latest");
        // The same model squeezed to three bits ranks below its four-bit file.
        let report = rank(
            &[model("qwen2.5-coder:7b", 4.7, "7.6B", "Q4_K_M", "qwen2"), model("qwen2.5-coder:7b-q3_K_S", 3.5, "7.6B", "Q3_K_S", "qwen2")],
            machine(16, 8), &[], &[],
        );
        assert_eq!(report.best.as_deref(), Some("qwen2.5-coder:7b"));
        assert!(report.candidates[1].why.contains("heavily compressed"));
    }

    #[test]
    fn a_computer_whose_memory_cannot_be_read_still_gets_a_ranking() {
        let report = rank(&installed(), Machine { total_memory_mb: 0, available_memory_mb: 0, cores: 8, gpu_memory_mb: 0, gpu_shared: false }, &[], &[]);
        let best = report.candidates.iter().find(|c| Some(&c.model) == report.best.as_ref()).expect("a best model");
        assert!(best.fit == Fit::Comfortable && best.why.contains("memory could not be read"), "{best:?}");
        assert!(!report.candidates.iter().any(|c| c.fit == Fit::TooBig), "nothing is ruled out on a number that was never measured");
    }

    #[test]
    fn a_model_new_to_the_council_gets_a_name_it_can_be_saved_under() {
        let free = |_: &str| false;
        assert_eq!(free_name("Qwen Coder", "7b", &free), "Qwen Coder");
        // The plain name is taken by the other tag of the same model, then the tagged one too.
        assert_eq!(free_name("Qwen Coder", "14b", &|name| name == "Qwen Coder"), "Qwen Coder 14b");
        assert_eq!(free_name("Qwen Coder", "14b", &|name| name == "Qwen Coder" || name == "Qwen Coder 14b"), "Qwen Coder 14b 2");
        // A long model name is cut to what a council AI's name may be, with the tag kept whole.
        let long = "Deepseek Coder V2 Lite Instruct";
        let plain = free_name(long, "16b-q4_K_M", &free);
        assert_eq!(plain, "Deepseek Coder V2 Lite I");
        let tagged = free_name(long, "16b-q4", &|name| name == plain);
        assert_eq!(tagged, "Deepseek Coder V2 16b-q4");
        assert!(plain.chars().count() <= NAME_CHARS && tagged.chars().count() <= NAME_CHARS);
    }
}
