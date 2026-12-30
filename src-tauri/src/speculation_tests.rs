use super::*;
use crate::test_support::temp;

/// Parts of the real help of llama.cpp b13810.
const NOW: &str = "----- common params -----\n\n-h,    --help, --usage                  print usage and exit\n-m,    --model FNAME                    model path to load\n                                        (env: LLAMA_ARG_MODEL)\n--rpc SERVERS                           comma-separated list of RPC servers (host:port)\n                                        (env: LLAMA_ARG_RPC)\n--spec-draft-n-max N                    number of tokens to draft for speculative decoding (default: 3)\n                                        (env: LLAMA_ARG_SPEC_DRAFT_N_MAX)\n--spec-draft-model, -md, --model-draft FNAME\n                                        draft model for speculative decoding (default: unused)\n                                        (env: LLAMA_ARG_SPEC_DRAFT_MODEL)\n--spec-type none,draft-simple,draft-mtp,ngram-simple,ngram-map-k,ngram-mod\n                                        comma-separated list of types of speculative decoding to use (default:\n                                        none)\n                                        \n                                        (env: LLAMA_ARG_SPEC_TYPE)\n--draft, --draft-n, --draft-max N       the argument has been removed. use --spec-draft-n-max or\n                                        --spec-ngram-mod-n-max\n                                        (env: LLAMA_ARG_DRAFT_MAX)\n";
/// The same options as an older version had them.
const BEFORE: &str = "-m,    --model FNAME                    model path\n                                        (env: LLAMA_ARG_MODEL)\n--draft-max, --draft, --draft-n N       number of tokens to draft for speculative decoding (default: 16)\n                                        (env: LLAMA_ARG_DRAFT_MAX)\n-md,   --model-draft FNAME              draft model for speculative decoding (default: unused)\n                                        (env: LLAMA_ARG_MODEL_DRAFT)\n";

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

#[test]
fn a_server_is_set_with_the_variables_its_own_help_names() {
    let (now, before) = (Offers::read(NOW), Offers::read(BEFORE));
    let choice = |way| Choice { way, draft: "/m/small.gguf".into(), ahead: 6 };
    assert_eq!(now.variables(&choice(Way::Text)), pairs(&[("LLAMA_ARG_SPEC_TYPE", "ngram-simple")]));
    assert_eq!(now.variables(&choice(Way::Model)), pairs(&[("LLAMA_ARG_SPEC_TYPE", "draft-simple"), ("LLAMA_ARG_SPEC_DRAFT_MODEL", "/m/small.gguf"), ("LLAMA_ARG_SPEC_DRAFT_N_MAX", "6")]));
    assert!(now.variables(&choice(Way::Off)).is_empty() && now.remote);
    assert_eq!(before.variables(&choice(Way::Model)), pairs(&[("LLAMA_ARG_MODEL_DRAFT", "/m/small.gguf"), ("LLAMA_ARG_DRAFT_MAX", "6")]));
    assert!(before.variables(&choice(Way::Text)).is_empty() && before.text().is_none() && !before.remote);
    assert_eq!(Offers::read("-m, --model FNAME   model\n"), Offers::default());
}

#[test]
fn a_launcher_script_says_which_server_and_model_it_starts() {
    let read = |text: &str| read_script(text, "/home/you");
    let script = read("#!/bin/bash\n# -md no.gguf\nMODEL=\"$HOME/models/big one.gguf\"\nexport BIN=${HOME}/llama\nexec \"$BIN/llama-server\" \\\n  -m \"$MODEL\" --port 8080 \"$@\"\n").unwrap();
    assert_eq!(script, Script { server: "/home/you/llama/llama-server".into(), model: "/home/you/models/big one.gguf".into(), own: false });
    assert!(read("llama-server -m ~/a.gguf --draft-max 4").unwrap().own);
    assert!(read("llama-server --model a.gguf -md b.gguf").unwrap().own);
    assert_eq!(read("@echo off\r\nset M=%USERPROFILE%\\a.gguf\r\nC:\\x\\llama-server.exe -m %M% --port 1\r\n").unwrap().model, PathBuf::from("/home/you\\a.gguf"));
    assert_eq!(read("python -m mlx_lm.server --port 8080"), None);
}

/// The head of a model file with these words.
fn gguf(path: &Path, pre: &str, words: &[&str], size: usize) {
    let text = |out: &mut Vec<u8>, text: &str| { out.extend((text.len() as u64).to_le_bytes()); out.extend(text.as_bytes()); };
    let mut out = b"GGUF".to_vec();
    out.extend(3u32.to_le_bytes());
    out.extend(0u64.to_le_bytes());
    out.extend(7u64.to_le_bytes());
    for (key, value) in [("general.architecture", "qwen2"), ("general.name", path.file_stem().unwrap().to_str().unwrap()), ("tokenizer.ggml.model", "gpt2"), ("tokenizer.ggml.pre", pre)] {
        text(&mut out, key);
        out.extend(8u32.to_le_bytes());
        text(&mut out, value);
    }
    text(&mut out, "tokenizer.ggml.token_type");
    out.extend([9u32.to_le_bytes(), 5u32.to_le_bytes()].concat());
    out.extend((words.len() as u64).to_le_bytes());
    out.extend(vec![0; words.len() * 4]);
    text(&mut out, "tokenizer.ggml.eos_token_id");
    out.extend([4u32.to_le_bytes(), 2u32.to_le_bytes()].concat());
    text(&mut out, "tokenizer.ggml.tokens");
    out.extend([9u32.to_le_bytes(), 8u32.to_le_bytes()].concat());
    out.extend((words.len() as u64).to_le_bytes());
    words.iter().for_each(|word| text(&mut out, word));
    out.resize(out.len().max(size), 0);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, out).unwrap();
}

const WORDS: [&str; 9] = ["<a>", "<b>", "<c>", "<d>", "<e>", "the", "sea", "is", "blue"];

#[test]
fn only_a_smaller_model_with_the_same_words_is_offered_as_a_helper() {
    let dir = temp("speculation-models");
    let big = dir.0.join("big/big.gguf");
    gguf(&big, "qwen2", &WORDS, 90_000);
    let mut marks = WORDS;
    marks[1] = "<other mark>";
    gguf(&dir.0.join("big/fits.gguf"), "qwen2", &marks, 9_000);
    let mut other = WORDS;
    other[7] = "was";
    gguf(&dir.0.join("small/words.gguf"), "qwen2", &other, 8_000);
    gguf(&dir.0.join("small/cut.gguf"), "llama-bpe", &WORDS, 7_000);
    gguf(&dir.0.join("small/as-big.gguf"), "qwen2", &WORDS, 80_000);
    std::fs::write(dir.0.join("small/broken.gguf"), b"GGUF\x03\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff").unwrap();
    let found = drafts(&big);
    assert_eq!(found.iter().map(|draft| (draft.name.as_str(), draft.misfit.is_none())).collect::<Vec<_>>(), [("fits", true), ("broken", false), ("cut", false), ("words", false)]);
    // A mark counts only where one is added, as in llama.cpp.
    let (model, mut draft) = (read_head(&big).unwrap(), read_head(&dir.0.join("big/fits.gguf")).unwrap());
    assert_eq!(model.marks, [(None, None), (None, Some(2))]);
    draft.marks[1] = (None, Some(3));
    assert_eq!(misfit(&model, &draft), None);
    let mut adds = model.clone();
    (adds.marks[1].0, draft.marks[1].0) = (Some(true), Some(true));
    assert!(misfit(&adds, &draft).unwrap().contains("marks"));
    draft.marks[1] = (Some(false), Some(2));
    assert!(misfit(&adds, &draft).is_some());
    // A length that lies is an error, not a crash or a huge allocation.
    let mut lies = std::fs::read(&big).unwrap();
    lies[24..32].copy_from_slice(&u64::MAX.to_le_bytes());
    std::fs::write(dir.0.join("lies.gguf"), lies).unwrap();
    assert!(read_head(&dir.0.join("lies.gguf")).is_err());
}

/// A launcher and a server that only knows its help, so the whole way is tried.
#[cfg(unix)]
#[test]
fn a_choice_reaches_the_server_only_while_it_is_switched_on_and_still_fits() {
    use std::os::unix::fs::PermissionsExt;
    let (data, dir) = (temp("speculation-data"), temp("speculation-run"));
    let server = dir.0.join("llama-server");
    std::fs::write(&server, format!("#!/bin/sh\ncat <<'END'\n{NOW}\nEND\n")).unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (big, small, other) = (dir.0.join("big.gguf"), dir.0.join("small.gguf"), dir.0.join("other.gguf"));
    gguf(&big, "qwen2", &WORDS, 90_000);
    gguf(&small, "qwen2", &WORDS, 0);
    gguf(&other, "llama-bpe", &WORDS, 0);
    let launcher = dir.0.join("big-server");
    let script = |more: &str| std::fs::write(&launcher, format!("#!/bin/sh\nexec {} -m {} --port 9 {more}\n", server.display(), big.display())).unwrap();
    script("");
    let model = |draft: &Path| Choice { way: Way::Model, draft: draft.into(), ahead: 0 };
    assert!(choose(&data.0, &launcher, model(&small)).unwrap_err().contains("switched off"));
    crate::features::set(&data.0, SWITCH, true).unwrap();
    assert!(choose(&data.0, &launcher, model(&other)).unwrap_err().contains("another way"));
    choose(&data.0, &launcher, model(&small)).unwrap();
    let (choice, variables) = in_force(&data.0, &launcher).unwrap();
    assert_eq!((choice.ahead, variables.len(), variables[1].1.as_str()), (AHEAD, 3, small.to_str().unwrap()));
    script("--spec-type none");
    assert!(in_force(&data.0, &launcher).is_none(), "what the launcher says itself counts");
    script("");
    crate::features::set(&data.0, SWITCH, false).unwrap();
    assert!(in_force(&data.0, &launcher).is_none());
    crate::features::set(&data.0, SWITCH, true).unwrap();
    std::fs::remove_file(&small).unwrap();
    assert!(in_force(&data.0, &launcher).is_none(), "a model that is gone would keep the server from starting");
}

#[test]
fn the_servers_own_clock_is_read_and_a_missing_one_is_no_speed() {
    let answer = |timings: serde_json::Value| serde_json::json!({ "content": "x", "timings": timings });
    assert_eq!(read_timings(&answer(serde_json::json!({ "predicted_n": 44, "predicted_per_second": 21.5, "draft_n": 40, "draft_n_accepted": 38 }))), Some((21.5, 40, 38)));
    assert_eq!(read_timings(&answer(serde_json::json!({ "predicted_n": 44, "predicted_per_second": 21.5 }))), Some((21.5, 0, 0)));
    assert_eq!(read_timings(&answer(serde_json::json!({ "predicted_n": 2, "predicted_per_second": 900.0 }))), None);
    assert_eq!(read_timings(&serde_json::json!({ "content": "x" })), None);
}

#[tokio::test]
async fn a_server_elsewhere_is_never_measured() {
    assert!(measure("http://192.168.1.4:8080/v1").await.unwrap_err().contains("on this computer"));
}

/// The real thing: `LLAMA_SERVER=… BIG=… SMALL=… cargo test --lib a_real_llama -- --ignored --nocapture`
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs llama.cpp and two models"]
async fn a_real_llama_server_takes_the_setting_and_says_what_it_did() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let (data, dir) = (temp("speculation-real"), temp("speculation-real-run"));
    crate::features::set(&data.0, SWITCH, true).unwrap();
    let launcher = dir.0.join("real-server");
    std::fs::write(&launcher, format!("exec {} -m {} --port 18182 --host 127.0.0.1 -c 4096 -t 3\n", env("LLAMA_SERVER"), env("BIG"))).unwrap();
    println!("{:?}\n{:#?}", offers(Path::new(&env("LLAMA_SERVER"))).unwrap(), drafts(Path::new(&env("BIG"))));
    for way in [Way::Off, Way::Text, Way::Model] {
        choose(&data.0, &launcher, Choice { way, draft: env("SMALL").into(), ahead: 0 }).unwrap();
        let variables = in_force(&data.0, &launcher).map(|(_, variables)| variables).unwrap_or_default();
        let mut server = std::process::Command::new("/bin/sh").arg(&launcher).envs(variables).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let mut last = Err(String::new());
        for _ in 0..90 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            last = measure("http://127.0.0.1:18182/v1").await;
            if last.is_ok() { break; }
        }
        let _ = server.kill();
        let _ = server.wait();
        let speed = last.unwrap();
        println!("{way:?}: {speed:?}");
        assert_eq!(speed.guessed > 0, way != Way::Off, "{way:?}");
    }
}
