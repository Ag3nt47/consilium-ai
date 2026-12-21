//! One-click setup for a missing or signed-out agent.
//!
//! Opens a terminal window that shows the exact official command, waits for the person to press
//! Enter, then runs it. Sign-ins happen in the official CLI's own flow (usually a browser page), so
//! Consilium never sees a password, token or key. Commands are fixed strings chosen here; nothing the
//! UI sends is ever put into a command line.

use crate::agents::{self, Kind};
use std::path::Path;

#[derive(Debug)]
pub struct Step {
    pub title: &'static str,
    pub command: String,
}

/// Single-quotes a path for a POSIX shell.
fn sh_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', r"'\''"))
}

/// Finds npm (needed to install the Codex and Gemini CLIs) where agents::find looks for tools.
pub(crate) fn npm() -> Option<std::path::PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let mut dirs_: Vec<std::path::PathBuf> = crate::searchpath::dirs();
    dirs_.extend([".local/node/bin", ".volta/bin", ".npm-global/bin"].iter().map(|d| home.join(d)));
    dirs_.extend(["/usr/local/bin", "/opt/homebrew/bin"].iter().map(std::path::PathBuf::from));
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        dirs_.push(std::path::PathBuf::from(pf).join("nodejs"));
    }
    let names: &[&str] = if cfg!(windows) { &["npm.cmd", "npm"] } else { &["npm"] };
    dirs_.into_iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// Find the package manager beside the selected Node CLI. This keeps a Gemini update in the
/// same global prefix instead of accidentally updating another npm found earlier on PATH.
pub(crate) fn npm_next_to(exe: &Path) -> Option<std::path::PathBuf> {
    let dir = exe.parent()?;
    let names: &[&str] = if exe.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cmd")) {
        &["npm.cmd", "npm"]
    } else {
        &["npm", "npm.cmd"]
    };
    names.iter().map(|name| dir.join(name)).find(|path| path.is_file())
}

/// A command that runs `exe` with its own folder first on PATH, so Node-based tools
/// (`#!/usr/bin/env node`) find Node even when the person's terminal doesn't have it on PATH.
fn with_own_path(exe: &Path, args: &str) -> String {
    let dir = exe.parent().unwrap_or(Path::new("."));
    if cfg!(windows) {
        format!("$env:Path = \"{};\" + $env:Path; & \"{}\" {args}", dir.display(), exe.display())
    } else {
        format!("PATH={}:\"$PATH\" {} {args}", sh_quote(dir), sh_quote(exe))
    }
}

fn npm_install(package: &str) -> Result<String, String> {
    let npm = npm().ok_or("Node.js is needed first: install the LTS version from nodejs.org, then press Install again")?;
    Ok(with_own_path(&npm, &format!("install -g {package}")))
}

pub(crate) struct UpdatePlan {
    pub title: &'static str,
    pub executable: std::path::PathBuf,
    pub args: &'static [&'static str],
}

/// One publisher command for both visible Setup updates and background maintenance.
pub(crate) fn update_plan(kind: Kind, exe: &Path, npm: Option<std::path::PathBuf>) -> Result<UpdatePlan, String> {
    if kind == Kind::Codex && crate::agent_updates::node_package(exe, "@openai/codex") {
        if let Some(npm) = npm {
            return Ok(UpdatePlan { title: "Update Codex", executable: npm, args: &["install", "-g", "@openai/codex@latest"] });
        }
    }
    let (title, executable, args): (_, _, &'static [&'static str]) = match crate::agent_updates::update_method(kind, exe)? {
        crate::agent_updates::UpdateMethod::SelfUpdate => (
            match kind {
                Kind::Codex => "Update Codex",
                Kind::ClaudeCode => "Update Claude Code",
                Kind::Antigravity => "Update the Antigravity CLI",
                Kind::GeminiCli | Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => {
                    return Err("this CLI does not have a publisher-supported self-updater".into())
                }
            },
            exe.to_path_buf(),
            &["update"],
        ),
        crate::agent_updates::UpdateMethod::GeminiNpm => (
            "Update the Gemini CLI",
            npm.ok_or("No npm was found beside the selected Gemini CLI. Use the package manager that installed it.")?,
            &["install", "-g", "@google/gemini-cli@latest"],
        ),
    };
    Ok(UpdatePlan { title, executable, args })
}

fn update_step(kind: Kind, exe: &Path) -> Result<Step, String> {
    let npm = (kind == Kind::GeminiCli).then(|| npm_next_to(exe)).flatten();
    let plan = update_plan(kind, exe, npm)?;
    Ok(Step { title: plan.title, command: with_own_path(&plan.executable, &plan.args.join(" ")) })
}

pub fn step(agent_id: &str, action: &str) -> Result<Step, String> {
    let agent = agents::by_id(agent_id).ok_or("unknown agent")?;
    let kind = agents::effective_kind(agent);
    let found = agents::find(kind);
    let windows = cfg!(windows);
    if action == "update" {
        let exe = found.ok_or_else(|| format!("{} isn't installed yet", agent.name))?;
        return update_step(kind, &exe);
    }
    let step = match (kind, action) {
        (Kind::Codex, "signin") => {
            let exe = found.ok_or("Codex isn't installed yet")?;
            Step {
                title: "Sign in to ChatGPT (Codex)",
                command: if windows { format!("& \"{}\" login", exe.display()) } else { format!("{} login", sh_quote(&exe)) },
            }
        }
        (Kind::Codex, "install") => Step {
            title: "Install Codex (ChatGPT's command-line tool)",
            command: npm_install("@openai/codex")?,
        },
        (Kind::ClaudeCode, "signin") => {
            let exe = found.ok_or("Claude Code isn't installed yet")?;
            Step {
                title: "Sign in to Claude (Claude Code)",
                command: if windows {
                    format!("& \"{}\" auth login", exe.display())
                } else {
                    format!("{} auth login", sh_quote(&exe))
                },
            }
        }
        (Kind::ClaudeCode, "install") => Step {
            title: "Install Claude Code",
            command: if windows {
                "irm https://claude.ai/install.ps1 | iex".into()
            } else {
                "curl -fsSL https://claude.ai/install.sh | bash".into()
            },
        },
        (Kind::GeminiCli, "signin") => {
            let exe = found.ok_or("the Gemini CLI isn't installed yet")?;
            Step {
                title: "Sign in to Gemini: choose \"Sign in with Google\", then type /quit",
                command: with_own_path(&exe, ""),
            }
        }
        (Kind::GeminiCli, "install") => Step {
            title: "Install the Gemini CLI (Google's command-line tool)",
            command: npm_install("@google/gemini-cli")?,
        },
        (Kind::Antigravity, "signin") => {
            let exe = found.ok_or("the Antigravity CLI isn't installed yet")?;
            Step {
                title: "Sign in to Gemini (Antigravity): choose Google OAuth, sign in in the browser, then type /quit",
                command: if windows { format!("& \"{}\"", exe.display()) } else { sh_quote(&exe) },
            }
        }
        (Kind::Antigravity, "install") => Step {
            title: "Install Google's Antigravity CLI (for Gemini)",
            command: if windows {
                "irm https://antigravity.google/cli/install.ps1 | iex".into()
            } else {
                "curl -fsSL https://antigravity.google/cli/install.sh | bash".into()
            },
        },
        (Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi, _) => {
            return Err(format!("{} uses an API key: paste it in the Add AI window", agent.name))
        }
        _ => return Err("unknown setup action".into()),
    };
    Ok(step)
}

/// Opens a terminal that explains the step, waits for Enter, and runs it.
pub fn open_in_terminal(step: &Step) -> Result<(), String> {
    let dir = std::env::temp_dir();
    #[cfg(target_os = "macos")]
    {
        let script = dir.join(format!("consilium-setup-{}.command", uuid::Uuid::new_v4()));
        std::fs::write(&script, posix_script(step)).map_err(|e| e.to_string())?;
        set_executable(&script)?;
        std::process::Command::new("open")
            .args(["-a", "Terminal"])
            .arg(&script)
            .spawn()
            .map_err(|e| format!("couldn't open Terminal: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        let script = dir.join(format!("consilium-setup-{}.sh", uuid::Uuid::new_v4()));
        std::fs::write(&script, posix_script(step)).map_err(|e| e.to_string())?;
        set_executable(&script)?;
        for (term, flag) in [("x-terminal-emulator", "-e"), ("gnome-terminal", "--"), ("konsole", "-e"), ("xterm", "-e")] {
            if std::process::Command::new(term).arg(flag).arg(&script).spawn().is_ok() {
                return Ok(());
            }
        }
        return Err(format!("no terminal app found; run this yourself: {}", step.command));
    }
    #[cfg(windows)]
    {
        let script = dir.join(format!("consilium-setup-{}.ps1", uuid::Uuid::new_v4()));
        let body = powershell_script(step);
        std::fs::write(&script, body).map_err(|e| e.to_string())?;
        std::process::Command::new("cmd")
            .args(["/c", "start", "Consilium setup", "powershell", "-NoExit", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .spawn()
            .map_err(|e| format!("couldn't open PowerShell: {e}"))?;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err("setup isn't supported on this system".into())
}

/// The PowerShell script the Windows setup window runs. It reports failure honestly
/// instead of always saying "Done", and retries an npm install once with a fresh cache
/// in %TEMP%: on some Windows PCs npm can't create folders in its usual cache
/// (`npm error syscall mkdir ... npm-cache\_cacache\tmp`, errno UNKNOWN), often because
/// antivirus or a damaged cache folder blocks it.
#[cfg_attr(not(windows), allow(dead_code))]
fn powershell_script(step: &Step) -> String {
    let title = step.title.replace('\'', "''");
    let shown = step.command.replace('\'', "''");
    let cmd = &step.command;
    let retry = if cmd.contains("npm") && cmd.contains(" install -g ") {
        format!(
            "if ($LASTEXITCODE -ne 0) {{\n  Write-Host ''\n  Write-Host 'npm failed; trying once more with a fresh download cache...'\n  $global:LASTEXITCODE = 0\n  {cmd} --cache \"$env:TEMP\\consilium-npm-cache\"\n}}\n"
        )
    } else {
        String::new()
    };
    format!(
        "Write-Host 'Consilium setup: {title}'\nWrite-Host ''\nWrite-Host 'This will run:'\nWrite-Host '  {shown}'\nif ([Console]::IsInputRedirected) {{ return }}\ntry {{\n  $confirmation = Read-Host 'Press Enter to continue, or close this window to cancel' -ErrorAction Stop\n}} catch {{ return }}\nif ($null -eq $confirmation -or $confirmation -ne '') {{ return }}\n$global:LASTEXITCODE = 0\n{cmd}\n{retry}Write-Host ''\nif ($LASTEXITCODE -ne 0) {{\n  Write-Host \"That didn't work (exit code $LASTEXITCODE). Send a picture of this window to Consilium so the council can fix it.\" -ForegroundColor Red\n}} else {{\n  Write-Host 'Done. Close this window and press refresh in Consilium.'\n}}\n"
    )
}

#[cfg(unix)]
fn posix_script(step: &Step) -> String {
    let shown = step.command.replace('\'', r"'\''");
    format!(
        "#!/bin/bash\nclear\necho 'Consilium setup: {title}'\necho\necho 'This will run:'\necho '  {shown}'\necho\nif [[ ! -t 0 ]] || ! IFS= read -r -p 'Press Enter to continue, or close this window to cancel. ' confirmation || [[ -n $confirmation ]]; then\n  rm -f \"$0\"\n  exit 1\nfi\n{cmd}\necho\necho 'Done. You can close this window and press refresh in Consilium.'\nrm -f \"$0\"\n",
        title = step.title.replace('\'', r"'\''"),
        cmd = step.command,
    )
}

#[cfg(unix)]
fn set_executable(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_steps_use_the_official_commands() {
        let s = step("claude", "install").unwrap();
        if cfg!(windows) {
            assert_eq!(s.command, "irm https://claude.ai/install.ps1 | iex");
        } else {
            assert_eq!(s.command, "curl -fsSL https://claude.ai/install.sh | bash");
        }
        // Codex installs through npm, run with Node's folder on PATH.
        if npm().is_some() {
            assert!(step("gpt", "install").unwrap().command.ends_with("install -g @openai/codex"));
        }
        // Gemini installs through Google's Antigravity installer (unless only the Gemini CLI is present).
        if agents::find(Kind::GeminiCli).is_none() || agents::find(Kind::Antigravity).is_some() {
            assert!(step("gemini", "install").unwrap().command.contains("antigravity.google/cli/install"));
        }
    }

    #[test]
    fn windows_npm_installs_retry_with_a_fresh_cache_and_report_failure() {
        let npm = Step { title: "Install Codex", command: "& \"C:\\Program Files\\nodejs\\npm.cmd\" install -g @openai/codex".into() };
        let ps = powershell_script(&npm);
        assert!(ps.contains("install -g @openai/codex --cache \"$env:TEMP\\consilium-npm-cache\""));
        assert!(ps.contains("if ($LASTEXITCODE -ne 0)"));
        assert!(ps.contains("That didn't work"));
        let other = Step { title: "Install Claude", command: "irm https://claude.ai/install.ps1 | iex".into() };
        assert!(!powershell_script(&other).contains("--cache"));
    }

    #[test]
    fn unknown_agents_and_actions_are_refused() {
        assert!(step("evil; rm -rf ~", "install").is_err());
        assert!(step("claude", "run-anything").is_err());
    }

    #[test]
    fn updates_keep_the_selected_publishers_channel_and_terminal_confirmation() {
        let antigravity = update_step(Kind::Antigravity, Path::new("/opt/agy")).unwrap();
        assert!(antigravity.command.ends_with(" update"));
        let windows = powershell_script(&antigravity);
        let command = windows.rfind(&antigravity.command).unwrap();
        for gate in ["[Console]::IsInputRedirected", "-ErrorAction Stop", "$null -eq $confirmation"] {
            assert!(windows.find(gate).unwrap() < command);
        }

        let bundled = Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex");
        assert!(update_step(Kind::Codex, bundled).unwrap_err().contains("bundled"));
    }

    #[test]
    fn gemini_update_requires_npm_beside_the_selected_launcher() {
        let dir = std::env::temp_dir().join(format!("consilium-gemini-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let launcher = dir.join("gemini");
        std::fs::write(&launcher, "/node_modules/@google/gemini-cli/dist/index.js").unwrap();
        let missing_npm = update_step(Kind::GeminiCli, &launcher).unwrap_err();
        let npm = dir.join("npm");
        std::fs::write(&npm, "").unwrap();
        let update = update_step(Kind::GeminiCli, &launcher).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert!(missing_npm.contains("No npm was found beside"));
        assert_eq!(update.command, with_own_path(&npm, "install -g @google/gemini-cli@latest"));
    }

    #[cfg(unix)]
    #[test]
    fn posix_terminal_setup_requires_input_and_preserves_its_path() {
        let path = std::env::temp_dir().join(format!("consilium-confirm-{}", uuid::Uuid::new_v4()));
        let step = Step { title: "Test confirmation", command: "exit 42".into() };
        std::fs::write(&path, posix_script(&step)).unwrap();
        let result = std::process::Command::new("/bin/bash")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(result.status.code(), Some(1));
        assert_eq!(with_own_path(Path::new("/x y/bin/gemini"), ""), r#"PATH='/x y/bin':"$PATH" '/x y/bin/gemini' "#);
    }

    #[cfg(unix)]
    #[test]
    fn paths_are_quoted_for_the_shell() {
        assert_eq!(sh_quote(Path::new("/a b/it's")), r"'/a b/it'\''s'");
    }
}
