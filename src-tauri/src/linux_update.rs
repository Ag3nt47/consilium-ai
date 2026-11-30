//! Linux update transaction. Portable executables and AppImages keep their previous file until
//! the replacement frontend confirms its exact startup receipt. Package-manager installs retain
//! the verified package until confirmation; their database transaction remains the rollback
//! authority, so Consilium never copies an old binary behind dpkg or RPM's back.

use crate::build_id::Build;
#[cfg(target_os = "linux")]
use crate::startup_receipt;
use crate::startup_receipt::LaunchOutcome;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Mode {
    Portable,
    AppImage,
    Deb,
    Rpm,
}

impl Mode {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn package(self) -> bool {
        matches!(self, Self::Deb | Self::Rpm)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    mode: Mode,
    target: PathBuf,
    reserved: PathBuf,
    staged: PathBuf,
    backup: PathBuf,
    failed: PathBuf,
    expected: Build,
    previous: Build,
    staged_digest: String,
    previous_digest: String,
}

fn digest(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn log(data: &Path, message: &str) {
    let path = data.join("update/install.log");
    let result = (|| -> Result<(), std::io::Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        writeln!(file, "{} {message}", crate::store::now_ms())?;
        file.sync_data()
    })();
    if let Err(error) = result {
        eprintln!("Consilium Linux update: {message} (log unavailable: {error})");
    }
}

fn sibling(target: &Path, label: &str, id: &str) -> Result<PathBuf, String> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("the installed executable has no usable file name")?;
    Ok(target.with_file_name(format!(".{name}.{label}-{id}")))
}

#[cfg(target_os = "linux")]
pub(crate) fn spawn(
    data: &Path,
    staged: &Path,
    target: &Path,
    mode: Mode,
    expected: Build,
) -> Result<(), String> {
    let data = std::fs::canonicalize(data).map_err(|e| e.to_string())?;
    let target = std::fs::canonicalize(target).map_err(|e| e.to_string())?;
    let next = std::fs::canonicalize(crate::update::staged_dir(&data))
        .map_err(|e| format!("locate staged Linux update: {e}"))?;
    let staged = std::fs::canonicalize(staged)
        .map_err(|e| format!("locate staged Linux executable: {e}"))?;
    if staged.parent() != Some(next.as_path()) {
        return Err("the Linux update is outside this profile's staging directory".into());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let reserved = data.join("update").join(format!("install-{id}"));
    if reserved.exists() {
        return Err("the Linux update reservation already exists".into());
    }
    std::fs::rename(&next, &reserved).map_err(|e| format!("reserve staged Linux update: {e}"))?;
    let staged = reserved.join(
        staged
            .file_name()
            .ok_or("the staged Linux executable has no file name")?,
    );
    let request = (|| -> Result<Request, String> {
        Ok(Request {
            id: id.clone(),
            mode,
            target: target.clone(),
            reserved: reserved.clone(),
            staged_digest: digest(&staged)?,
            previous_digest: digest(&target)?,
            staged,
            backup: sibling(&target, "backup", &id)?,
            failed: sibling(&target, "failed", &id)?,
            expected,
            previous: Build::this(),
        })
    })();
    let result = request.and_then(|request| {
        let payload = serde_json::to_value(request).map_err(|e| e.to_string())?;
        crate::unix_handoff::spawn(&data, "update", payload, false)
    });
    if result.is_err() && !crate::update::staged_dir(&data).exists() {
        let _ = std::fs::rename(&reserved, crate::update::staged_dir(&data));
    }
    result
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn validate(data: &Path, value: &serde_json::Value) -> Result<Request, String> {
    let request: Request = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    if request.id.len() != 32 || !request.id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid Linux update attempt id".into());
    }
    let reserved = data.join("update").join(format!("install-{}", request.id));
    if request.reserved != reserved
        || std::fs::canonicalize(&request.reserved).ok().as_ref() != Some(&request.reserved)
        || request.staged.parent() != Some(request.reserved.as_path())
        || request.backup != sibling(&request.target, "backup", &request.id)?
        || request.failed != sibling(&request.target, "failed", &request.id)?
        || request.backup.exists()
        || request.failed.exists()
    {
        return Err("unsafe Linux update paths or preexisting recovery evidence".into());
    }
    if std::fs::canonicalize(&request.target).ok().as_ref() != Some(&request.target)
        || digest(&request.target)? != request.previous_digest
        || digest(&request.staged)? != request.staged_digest
    {
        return Err("the installed or staged Linux executable changed before handoff".into());
    }
    Ok(request)
}

trait Launcher {
    fn launch(&mut self, data: &Path, target: &Path, mode: Mode, build: &Build) -> LaunchOutcome;
}

#[cfg(target_os = "linux")]
struct SystemLauncher;

#[cfg(target_os = "linux")]
impl Launcher for SystemLauncher {
    fn launch(&mut self, data: &Path, target: &Path, mode: Mode, build: &Build) -> LaunchOutcome {
        if mode == Mode::AppImage {
            startup_receipt::launch_appimage(data, target, build)
        } else {
            startup_receipt::launch(data, target, build)
        }
    }
}

trait PackageInstaller {
    fn install(&mut self, mode: Mode, package: &Path) -> Result<(), String>;
}

#[cfg(target_os = "linux")]
struct SystemPackageInstaller;

#[cfg(target_os = "linux")]
impl PackageInstaller for SystemPackageInstaller {
    fn install(&mut self, mode: Mode, package: &Path) -> Result<(), String> {
        use std::process::{Command, Stdio};
        let status = match mode {
            Mode::Deb => {
                let apt = Command::new("pkexec")
                    .args(["apt-get", "install", "-y"])
                    .arg(package)
                    .stdin(Stdio::null())
                    .status();
                match apt {
                    Ok(status) if status.success() => Ok(status),
                    _ => Command::new("pkexec")
                        .args(["dpkg", "-i"])
                        .arg(package)
                        .stdin(Stdio::null())
                        .status(),
                }
            }
            Mode::Rpm if Path::new("/usr/bin/dnf").is_file() => Command::new("pkexec")
                .args(["dnf", "install", "-y"])
                .arg(package)
                .stdin(Stdio::null())
                .status(),
            Mode::Rpm if Path::new("/usr/bin/zypper").is_file() => Command::new("pkexec")
                .args([
                    "zypper",
                    "--non-interactive",
                    "install",
                    "--allow-unsigned-rpm",
                ])
                .arg(package)
                .stdin(Stdio::null())
                .status(),
            Mode::Rpm => Command::new("pkexec")
                .args(["rpm", "-U"])
                .arg(package)
                .stdin(Stdio::null())
                .status(),
            _ => return Err("not a Linux package-manager update".into()),
        }
        .map_err(|e| format!("start package manager: {e}"))?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| format!("package manager exited with {status}"))
    }
}

fn copy_executable(source: &Path, destination: &Path) -> Result<(), String> {
    std::fs::copy(source, destination).map_err(|e| {
        format!(
            "copy {} to {}: {e}",
            source.display(),
            destination.display()
        )
    })?;
    let permissions = std::fs::metadata(source)
        .map_err(|e| e.to_string())?
        .permissions();
    std::fs::set_permissions(destination, permissions).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // FlushFileBuffers requires a handle opened for writing on Windows. The Linux updater never
    // runs there, but its transaction tests do so that rollback behavior stays portable.
    #[cfg(windows)]
    options.write(true);
    options
        .open(destination)
        .and_then(|file| file.sync_all())
        .map_err(|e| format!("sync prepared Linux executable: {e}"))
}

fn finish_ready(data: &Path, request: &Request) -> Result<(), String> {
    if request.backup.exists() {
        std::fs::remove_file(&request.backup)
            .map_err(|e| format!("retire confirmed Linux backup: {e}"))?;
    }
    std::fs::remove_dir_all(&request.reserved)
        .map_err(|e| format!("retire confirmed Linux installer: {e}"))?;
    log(
        data,
        &format!("Linux update {} frontend confirmed", request.id),
    );
    Ok(())
}

fn launch_previous(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
    reason: &str,
) -> Result<(), String> {
    match launcher.launch(data, &request.target, request.mode, &request.previous) {
        LaunchOutcome::Ready => Err(format!(
            "{reason}; previous Linux build restored and its frontend confirmed"
        )),
        LaunchOutcome::Failed(error) | LaunchOutcome::Unknown(error) => Err(format!(
            "{reason}; previous Linux build was restored but did not confirm startup: {error}"
        )),
    }
}

fn transact_portable(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
) -> Result<(), String> {
    if request.backup.exists() || request.failed.exists() {
        return Err("Linux recovery paths already exist; no executable was changed".into());
    }
    let incoming = sibling(&request.target, "incoming", &request.id)?;
    if incoming.exists() {
        return Err("Linux incoming path already exists; no executable was changed".into());
    }
    copy_executable(&request.staged, &incoming)?;
    if digest(&incoming)? != request.staged_digest {
        let _ = std::fs::remove_file(&incoming);
        return Err("copied Linux executable failed its digest check".into());
    }
    std::fs::rename(&request.target, &request.backup)
        .map_err(|e| format!("preserve previous Linux executable: {e}"))?;
    if let Err(error) = std::fs::rename(&incoming, &request.target) {
        let restored = std::fs::rename(&request.backup, &request.target);
        return Err(format!(
            "publish Linux executable: {error}; restored previous executable: {restored:?}"
        ));
    }
    log(
        data,
        &format!("Linux update {} executable replaced", request.id),
    );
    match launcher.launch(data, &request.target, request.mode, &request.expected) {
        LaunchOutcome::Ready => finish_ready(data, request),
        LaunchOutcome::Unknown(error) => Err(format!(
            "new Linux frontend ownership is unknown; installed copy and backup retained: {error}"
        )),
        LaunchOutcome::Failed(error) => {
            std::fs::rename(&request.target, &request.failed)
                .map_err(|e| format!("preserve failed Linux executable: {e}"))?;
            std::fs::rename(&request.backup, &request.target)
                .map_err(|e| format!("restore previous Linux executable: {e}"))?;
            log(
                data,
                &format!("Linux update {} rolled back after {error}", request.id),
            );
            launch_previous(data, request, launcher, &error)
        }
    }
}

fn transact_package(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
    installer: &mut impl PackageInstaller,
) -> Result<(), String> {
    if let Err(error) = installer.install(request.mode, &request.staged) {
        return launch_previous(
            data,
            request,
            launcher,
            &format!("{error}; package manager did not report success"),
        );
    }
    match launcher.launch(data, &request.target, request.mode, &request.expected) {
        LaunchOutcome::Ready => finish_ready(data, request),
        LaunchOutcome::Failed(error) | LaunchOutcome::Unknown(error) => Err(format!(
            "Linux package installed but its frontend did not confirm startup; verified package retained for package-manager recovery: {error}"
        )),
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn worker_main(data: &Path, nonce: &str) -> Result<(), String> {
    let (context, request) =
        crate::unix_handoff::enter_with_claim(data, nonce, "update", |payload| {
            validate(data, payload)
        })?;
    let mut launcher = SystemLauncher;
    let result = if request.mode.package() {
        transact_package(
            &context.data,
            &request,
            &mut launcher,
            &mut SystemPackageInstaller,
        )
    } else {
        transact_portable(&context.data, &request, &mut launcher)
    };
    if let Err(error) = &result {
        log(
            &context.data,
            &format!("Linux update {}: {error}", request.id),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("consilium-linux-update-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(std::fs::canonicalize(path).unwrap())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct Script(VecDeque<LaunchOutcome>);

    impl Launcher for Script {
        fn launch(&mut self, _: &Path, _: &Path, _: Mode, _: &Build) -> LaunchOutcome {
            self.0.pop_front().expect("unexpected launch")
        }
    }

    fn fixture() -> (Scratch, Request) {
        let scratch = Scratch::new();
        let target = scratch.0.join("consilium");
        let reserved = scratch
            .0
            .join("update/install-0123456789abcdef0123456789abcdef");
        std::fs::create_dir_all(&reserved).unwrap();
        let staged = reserved.join("Consilium.AppImage");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(&staged, b"new").unwrap();
        let request = Request {
            id: "0123456789abcdef0123456789abcdef".into(),
            mode: Mode::AppImage,
            backup: sibling(&target, "backup", "0123456789abcdef0123456789abcdef").unwrap(),
            failed: sibling(&target, "failed", "0123456789abcdef0123456789abcdef").unwrap(),
            target,
            reserved,
            staged_digest: digest(&staged).unwrap(),
            previous_digest: digest(&scratch.0.join("consilium")).unwrap(),
            staged,
            expected: Build {
                version: "2".into(),
                number: 2,
                commit: "new".into(),
            },
            previous: Build {
                version: "1".into(),
                number: 1,
                commit: "old".into(),
            },
        };
        (scratch, request)
    }

    #[test]
    fn confirmed_frontend_retires_only_this_attempts_backup_and_stage() {
        let (data, request) = fixture();
        let mut launcher = Script([LaunchOutcome::Ready].into());
        transact_portable(&data.0, &request, &mut launcher).unwrap();
        assert_eq!(std::fs::read(&request.target).unwrap(), b"new");
        assert!(!request.backup.exists());
        assert!(!request.reserved.exists());
    }

    #[test]
    fn failed_frontend_restores_and_confirms_the_previous_executable() {
        let (data, request) = fixture();
        let mut launcher = Script(
            [
                LaunchOutcome::Failed("new GUI failed".into()),
                LaunchOutcome::Ready,
            ]
            .into(),
        );
        let error = transact_portable(&data.0, &request, &mut launcher).unwrap_err();
        assert!(error.contains("previous Linux build restored"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert_eq!(std::fs::read(&request.failed).unwrap(), b"new");
        assert!(request.reserved.exists());
    }

    #[test]
    fn unknown_frontend_ownership_preserves_installed_copy_backup_and_stage() {
        let (data, request) = fixture();
        let mut launcher = Script([LaunchOutcome::Unknown("unidentified GUI".into())].into());
        let error = transact_portable(&data.0, &request, &mut launcher).unwrap_err();
        assert!(error.contains("ownership is unknown"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"new");
        assert_eq!(std::fs::read(&request.backup).unwrap(), b"old");
        assert!(request.reserved.exists());
    }

    #[test]
    fn changed_handoff_files_are_rejected_before_the_transaction() {
        let (data, request) = fixture();
        let value = serde_json::to_value(&request).unwrap();
        validate(&data.0, &value).unwrap();

        std::fs::write(&request.staged, b"tampered").unwrap();
        let error = validate(&data.0, &value).unwrap_err();
        assert!(error.contains("changed before handoff"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert!(!request.backup.exists());
        assert!(!request.failed.exists());
    }

    struct Installer(Result<(), String>);

    impl PackageInstaller for Installer {
        fn install(&mut self, _: Mode, _: &Path) -> Result<(), String> {
            self.0.clone()
        }
    }

    #[test]
    fn package_startup_failure_retains_the_verified_package_for_native_recovery() {
        let (data, mut request) = fixture();
        request.mode = Mode::Deb;
        let mut launcher = Script([LaunchOutcome::Failed("no frontend".into())].into());
        let error =
            transact_package(&data.0, &request, &mut launcher, &mut Installer(Ok(()))).unwrap_err();
        assert!(error.contains("package-manager recovery"), "{error}");
        assert!(request.reserved.exists());
    }

    #[test]
    fn package_manager_failure_reopens_and_confirms_the_unchanged_build() {
        let (data, mut request) = fixture();
        request.mode = Mode::Rpm;
        let mut launcher = Script([LaunchOutcome::Ready].into());
        let error = transact_package(
            &data.0,
            &request,
            &mut launcher,
            &mut Installer(Err("package install refused".into())),
        )
        .unwrap_err();
        assert!(
            error.contains("package manager did not report success"),
            "{error}"
        );
        assert!(error.contains("frontend confirmed"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert!(request.reserved.exists());
    }
}
