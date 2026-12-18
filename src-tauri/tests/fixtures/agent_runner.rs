//! Native, offline provider stream for runner deadline tests; never calls a model.
use std::io::{Read, Write};
use std::time::Duration;

fn progress() {
    println!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","content":"done"}}]}}}}"#
    );
    std::io::stdout().flush().unwrap();
}

fn framed_progress(large: bool, stderr_between_chunks: bool) {
    print!(r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","content":""#);
    print!("{}", "x".repeat(if large { 65_536 } else { 1_024 }));
    std::io::stdout().flush().unwrap();
    if stderr_between_chunks {
        std::thread::sleep(Duration::from_millis(50));
        eprintln!("warning from stderr between stdout chunks");
        std::thread::sleep(Duration::from_millis(50));
    }
    println!(r#""}}]}}}}"#);
    std::io::stdout().flush().unwrap();
}

fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(index) = args
        .iter()
        .position(|arg| arg == "--append-system-prompt-file")
    {
        // Exercise actual process launch, file loading and stdin without contacting a provider.
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "--model" && pair[1] == "fixture-model"));
        assert!(!args.iter().any(|arg| arg == "--append-system-prompt"));
        let path = std::path::Path::new(&args[index + 1]);
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "Glass 🧊 \"quoted\" C:\\synthetic\\path\r\n".repeat(4096)
        );
        let expected = "Transcript 🐧 with quotes \" and newlines\r\n".repeat(8192);
        let is_error = input.ends_with("\nfixture-error");
        assert_eq!(
            input,
            format!(
                "{expected}\nfixture-{}",
                if is_error { "error" } else { "ok" }
            )
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // Forward slashes make this synthetic path a valid JSON string on every platform.
        let path = path.to_str().unwrap().replace('\\', "/");
        println!(r#"{{"type":"result","is_error":{is_error},"result":"{path}"}}"#);
        return;
    }
    match std::env::args().nth(1).as_deref() {
        Some("progress") => {
            for _ in 0..6 {
                progress();
                std::thread::sleep(Duration::from_millis(500));
            }
            println!(r#"{{"type":"result","is_error":false,"result":"finished"}}"#);
        }
        Some(mode @ ("large-progress" | "split-progress")) => {
            for _ in 0..6 {
                framed_progress(mode == "large-progress", mode == "split-progress");
                std::thread::sleep(Duration::from_millis(500));
            }
            println!(r#"{{"type":"result","is_error":false,"result":"finished"}}"#);
        }
        Some("continuous") => loop {
            progress();
            std::thread::sleep(Duration::from_millis(200));
        },
        Some("read-denied") => {
            let result = concat!(
                r#"{"type":"result","is_error":false,"#,
                r#""result":"\u0060\u0060\u0060powershell\nWrite-Output unexpected\n\u0060\u0060\u0060","#,
                r#""permission_denials":[{"tool_name":"Read","tool_input":{"file_path":"private path"}}]}"#,
            );
            println!("{result}");
        }
        Some("result-hang") => {
            println!(r#"{{"type":"result","is_error":false,"result":"finished"}}"#);
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(30));
        }
        Some("noise") => loop {
            eprintln!("still waiting");
            std::thread::sleep(Duration::from_millis(100));
        },
        _ => std::process::exit(2),
    }
}
