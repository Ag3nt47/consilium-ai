//! Linux update transaction. Portable executables and AppImages keep their previous file until
//! the replacement frontend confirms its exact startup receipt. Package-manager installs retain
//! the verified package until confirmation; their database transaction remains the rollback
//! authority, so Consilium never copies an old binary behind dpkg or RPM's back.

use crate::build_id::Build;
use crate::profile_instance::{Acquisition, ProfileInstance};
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
    #[serde(default)]
    release: Option<crate::update::release_stage::Receipt>,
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
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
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
        let _ = writeln!(
            std::io::stderr(),
            "Consilium Linux update: {message} (log unavailable: {error})"
        );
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
        let release = crate::update::release_stage::read(&data, &reserved, &expected.version)?;
        let staged_digest = digest(&staged)?;
        if let Some(receipt) = &release {
            let name = staged.file_name().and_then(|name| name.to_str()).ok_or("Missing update asset")?;
            receipt.verify(&data, &expected, name, &staged_digest)?;
        }
        Ok(Request {
            id: id.clone(),
            mode,
            target: target.clone(),
            reserved: reserved.clone(),
            staged_digest,
            release,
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
    if let Some(receipt) = &request.release {
        let name = request.staged.file_name().and_then(|name| name.to_str()).ok_or("Missing update asset")?;
        receipt.verify(data, &request.expected, name, &request.staged_digest)?;
    }
    Ok(request)
}

#[derive(Debug)]
struct InstallationClaim {
    target: PathBuf,
    mode: Mode,
    file: std::fs::File,
    creator_pid: u32,
}

impl Drop for InstallationClaim {
    fn drop(&mut self) {
        // A concurrent fork may briefly inherit this descriptor. End this transaction's lease
        // explicitly rather than keeping it until every inherited descriptor has closed.
        if self.creator_pid == std::process::id() {
            let _ = self.file.unlock();
        }
    }
}

fn claim_installation(
    request: &Request,
    package_locks: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<InstallationClaim, String> {
    if std::fs::canonicalize(&request.target).ok().as_ref() != Some(&request.target) {
        return Err("the Linux installation target is no longer canonical".into());
    }
    let path = if request.mode.package() {
        // System-package directories need root permission. Coordinate this user's profiles in
        // their cache; dpkg/RPM's native lock remains the cross-user mutation authority.
        let dir = package_locks()?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("prepare Linux package update locks: {e}"))?;
        // as_encoded_bytes preserves the raw Unix path bytes, including non-UTF-8 names.
        let key: String = Sha256::digest(request.target.as_os_str().as_encoded_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        dir.join(format!("{key}.lock"))
    } else {
        let mut name = request
            .target
            .file_name()
            .ok_or("the Linux executable has no file name")?
            .to_os_string();
        name.push(".update.lock");
        request.target.with_file_name(name)
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| format!("open Linux installed-target update lock: {e}"))?;
    file.try_lock()
        .map_err(|e| format!("another profile is updating this Linux installation: {e}"))?;
    Ok(InstallationClaim {
        target: request.target.clone(),
        mode: request.mode,
        file,
        creator_pid: std::process::id(),
    })
}

#[cfg(target_os = "linux")]
fn package_lock_root() -> Result<PathBuf, String> {
    dirs::cache_dir()
        .map(|dir| dir.join(crate::IDENTIFIER).join("installation-locks"))
        .ok_or_else(|| "couldn't locate this user's Linux package update locks".into())
}

fn prepare_installation(
    data: &Path,
    payload: &serde_json::Value,
    package_locks: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<(Request, InstallationClaim), String> {
    let request: Request = serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
    let installation = claim_installation(&request, package_locks)?;
    let request = validate(data, payload)?;
    Ok((request, installation))
}

fn verify_claim(request: &Request, installation: &InstallationClaim) -> Result<(), String> {
    if installation.target == request.target && installation.mode == request.mode {
        Ok(())
    } else {
        Err("the Linux transaction does not own this installation's update lock".into())
    }
}

fn claim_profile(data: &Path) -> Result<ProfileInstance, String> {
    match ProfileInstance::acquire(data).map_err(|e| e.to_string())? {
        Acquisition::Acquired(guard) => Ok(guard),
        Acquisition::Busy { .. } => {
            Err("another GUI owns the Linux profile; recovery evidence retained".into())
        }
    }
}

fn verify_previous(request: &Request) -> Result<(), String> {
    if std::fs::canonicalize(&request.target).ok().as_ref() != Some(&request.target)
        || digest(&request.target)? != request.previous_digest
    {
        return Err("the previous Linux executable is missing or changed".into());
    }
    Ok(())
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
    let mut input = std::fs::File::open(source).map_err(|e| e.to_string())?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|e| format!("create prepared Linux executable: {e}"))?;
    std::io::copy(&mut input, &mut output).map_err(|e| {
        format!(
            "copy {} to {}: {e}",
            source.display(),
            destination.display()
        )
    })?;
    let permissions = input.metadata().map_err(|e| e.to_string())?.permissions();
    output
        .set_permissions(permissions)
        .map_err(|e| e.to_string())?;
    output
        .sync_all()
        .map_err(|e| format!("sync prepared Linux executable: {e}"))
}

#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<(), String> {
    let parent = path.parent().ok_or("the Linux executable has no parent directory")?;
    std::fs::File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|e| format!("sync Linux executable directory: {e}"))
}

// Windows only compiles this transaction for its portable unit test fixtures.
#[cfg(all(test, not(unix)))]
fn sync_parent(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn preserve_executable(source: &Path, destination: &Path, expected: &str) -> Result<(), String> {
    if destination.exists() {
        return Err(format!("Linux recovery path already exists: {}", destination.display()));
    }
    if let Err(link_error) = std::fs::hard_link(source, destination) {
        copy_executable(source, destination).map_err(|copy_error| {
            format!("preserve Linux executable (hard link: {link_error}; copy: {copy_error})")
        })?;
    }
    if digest(destination)? != expected {
        return Err("preserved Linux executable failed its digest check".into());
    }
    sync_parent(destination)
}

fn finish_ready(data: &Path, request: &Request) -> Result<(), String> {
    let mut warnings = Vec::new();
    if let Err(error) = std::fs::remove_file(&request.backup) {
        if error.kind() != std::io::ErrorKind::NotFound {
            warnings.push(format!("retire confirmed Linux backup: {error}"));
        }
    } else if let Err(error) = sync_parent(&request.backup) {
        warnings.push(error);
    }
    if let Err(error) = std::fs::remove_dir_all(&request.reserved) {
        if error.kind() != std::io::ErrorKind::NotFound {
            warnings.push(format!("retire confirmed Linux installer: {error}"));
        }
    }
    log(
        data,
        &format!(
            "Linux update {} frontend confirmed{}",
            request.id,
            if warnings.is_empty() {
                String::new()
            } else {
                format!("; cleanup deferred: {}", warnings.join("; "))
            }
        ),
    );
    Ok(())
}

fn launch_previous(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
    reason: &str,
) -> Result<(), String> {
    let guard = claim_profile(data).map_err(|error| format!("{reason}; {error}"))?;
    verify_previous(request).map_err(|error| {
        format!("{reason}; {error}; no old-build launch attempted; recovery evidence retained")
    })?;
    drop(guard);
    match launcher.launch(data, &request.target, request.mode, &request.previous) {
        LaunchOutcome::Ready => Err(format!(
            "{reason}; previous Linux build frontend confirmed"
        )),
        LaunchOutcome::Failed(error) | LaunchOutcome::Unknown(error) => Err(format!(
            "{reason}; previous Linux build did not confirm startup; recovery evidence retained: {error}"
        )),
    }
}

fn transact_portable(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
    installation: &InstallationClaim,
) -> Result<(), String> {
    transact_portable_with(
        data,
        request,
        launcher,
        installation,
        copy_executable,
        |from, to| std::fs::rename(from, to),
    )
}

fn transact_portable_with(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
    installation: &InstallationClaim,
    mut copy: impl FnMut(&Path, &Path) -> Result<(), String>,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    verify_claim(request, installation)?;
    let guard = claim_profile(data)?;
    verify_previous(request)?;
    let prepared = (|| -> Result<(), String> {
        if request.backup.exists() || request.failed.exists() {
            return Err("Linux recovery paths already exist; no executable was changed".into());
        }
        let incoming = sibling(&request.target, "incoming", &request.id)?;
        if incoming.exists() {
            return Err("Linux incoming path already exists; no executable was changed".into());
        }
        copy(&request.staged, &incoming)?;
        if digest(&incoming)? != request.staged_digest {
            return Err(
                "copied Linux executable failed its digest check; incoming file retained".into(),
            );
        }
        // The parent may have taken time to exit after readiness. Do not back up or replace
        // bytes changed by an external installer while the helper was waiting or copying.
        verify_previous(request)?;
        // Preserve the old inode (or a verified copy) first, then atomically replace the live
        // name in one rename. A crash can therefore never leave the install path empty.
        preserve_executable(&request.target, &request.backup, &request.previous_digest)?;
        rename(&incoming, &request.target)
            .map_err(|e| format!("publish Linux executable atomically: {e}"))?;
        sync_parent(&request.target)?;
        Ok(())
    })();
    drop(guard);
    if let Err(error) = prepared {
        // This also verifies the restored/unchanged bytes and claims the profile before an
        // old-build launch. A failed compensation or unknown owner preserves every copy.
        return launch_previous(data, request, launcher, &error);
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
            let guard = claim_profile(data)?;
            if digest(&request.target)? != request.staged_digest
                || digest(&request.backup)? != request.previous_digest
            {
                return Err(format!(
                    "{error}; Linux rollback files changed; every copy retained"
                ));
            }
            preserve_executable(&request.target, &request.failed, &request.staged_digest)?;
            rename(&request.backup, &request.target)
                .map_err(|e| format!("restore previous Linux executable atomically: {e}"))?;
            sync_parent(&request.target)?;
            drop(guard);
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
    installation: &InstallationClaim,
) -> Result<(), String> {
    verify_claim(request, installation)?;
    let guard = claim_profile(data)?;
    verify_previous(request)?;
    let staged = digest(&request.staged).and_then(|actual| {
        (actual == request.staged_digest)
            .then_some(())
            .ok_or_else(|| "the staged Linux package changed".to_string())
    });
    if let Err(error) = staged {
        drop(guard);
        return launch_previous(data, request, launcher, &error);
    }
    if let Err(error) = installer.install(request.mode, &request.staged) {
        // A nonzero package-manager result can follow a successful payload replacement and a
        // failed post-install script. Never launch those new bytes with the old build's nonce.
        let unchanged = verify_previous(request);
        drop(guard);
        if let Err(changed) = unchanged {
            return Err(format!(
                "{error}; package manager did not report success; {changed}; verified package retained for package-manager recovery"
            ));
        }
        return launch_previous(
            data,
            request,
            launcher,
            &format!("{error}; package manager did not report success"),
        );
    }
    drop(guard);
    match launcher.launch(data, &request.target, request.mode, &request.expected) {
        LaunchOutcome::Ready => finish_ready(data, request),
        LaunchOutcome::Failed(error) | LaunchOutcome::Unknown(error) => Err(format!(
            "Linux package installed but its frontend did not confirm startup; verified package retained for package-manager recovery: {error}"
        )),
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn worker_main(data: &Path, nonce: &str) -> Result<(), String> {
    let (context, (request, installation)) =
        crate::unix_handoff::enter_with_claim(data, nonce, "update", |payload| {
            prepare_installation(data, payload, package_lock_root)
        })?;
    let mut launcher = SystemLauncher;
    let result = if request.mode.package() {
        transact_package(
            &context.data,
            &request,
            &mut launcher,
            &mut SystemPackageInstaller,
            &installation,
        )
    } else {
        transact_portable(&context.data, &request, &mut launcher, &installation)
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
            release: None,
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

    fn installation(data: &Scratch, request: &Request) -> InstallationClaim {
        claim_installation(request, || Ok(data.0.join("package-locks"))).unwrap()
    }

    fn profile_request(base: &Request, data: &Path, id: &str) -> Request {
        let mut request = base.clone();
        request.id = id.into();
        request.reserved = data.join("update").join(format!("install-{id}"));
        std::fs::create_dir_all(&request.reserved).unwrap();
        request.staged = request.reserved.join("consilium");
        std::fs::write(&request.staged, b"new").unwrap();
        request.backup = sibling(&request.target, "backup", id).unwrap();
        request.failed = sibling(&request.target, "failed", id).unwrap();
        request
    }

    #[test]
    fn different_profiles_contend_on_the_same_installation_until_explicit_release() {
        for mode in [Mode::Portable, Mode::AppImage, Mode::Deb, Mode::Rpm] {
            let (data, mut base) = fixture();
            base.mode = mode;
            let first_data = data.0.join("profile-one");
            let second_data = data.0.join("profile-two");
            let first = profile_request(&base, &first_data, "11111111111111111111111111111111");
            let second = profile_request(&base, &second_data, "22222222222222222222222222222222");
            let locks = data.0.join("package-locks");
            let (_, owner) =
                prepare_installation(&first_data, &serde_json::to_value(&first).unwrap(), || {
                    Ok(locks.clone())
                })
                .unwrap();
            let error = prepare_installation(
                &second_data,
                &serde_json::to_value(&second).unwrap(),
                || Ok(locks.clone()),
            )
            .unwrap_err();
            assert!(error.contains("another profile"), "{mode:?}: {error}");
            assert_eq!(std::fs::read(&base.target).unwrap(), b"old");
            assert!(!first.backup.exists() && !second.backup.exists());

            let inherited_descriptor = owner.file.try_clone().unwrap();
            drop(owner);
            let (_, next) = prepare_installation(
                &second_data,
                &serde_json::to_value(&second).unwrap(),
                || Ok(locks.clone()),
            )
            .unwrap();
            assert!(claim_installation(&second, || Ok(locks.clone())).is_err());
            drop(inherited_descriptor);
            assert!(claim_installation(&second, || Ok(locks.clone())).is_err());
            drop(next);
        }
    }

    #[test]
    fn different_installations_do_not_share_a_package_cache_lease() {
        let (data, mut first) = fixture();
        first.mode = Mode::Deb;
        let mut second = first.clone();
        second.target = data.0.join("other-consilium");
        std::fs::write(&second.target, b"old").unwrap();
        let _first = installation(&data, &first);
        let _second = installation(&data, &second);
    }

    #[cfg(unix)]
    #[test]
    fn a_noncreator_drop_does_not_unlock_an_inherited_linux_installation_claim() {
        for mode in [Mode::Portable, Mode::Deb] {
            let (data, mut request) = fixture();
            request.mode = mode;
            let mut held = installation(&data, &request);
            assert_eq!(held.creator_pid, std::process::id());
            let inherited = held.file.try_clone().unwrap();
            // No actual fork here: this guard also owns a PathBuf, which must not be freed
            // in a multithreaded fork child. The File-only staging guard tests a real fork.
            held.creator_pid = std::process::id().wrapping_add(1);
            drop(held);
            assert!(claim_installation(&request, || Ok(data.0.join("package-locks"))).is_err());
            drop(inherited);
            let next = installation(&data, &request);
            drop(next);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_busy_installation_never_acknowledges_ready_to_a_live_parent() {
        let (data, base) = fixture();
        let first_data = data.0.join("profile-one");
        let second_data = data.0.join("profile-two");
        let first = profile_request(&base, &first_data, "11111111111111111111111111111111");
        let second = profile_request(&base, &second_data, "22222222222222222222222222222222");
        let locks = data.0.join("package-locks");
        let (_, _owner) =
            prepare_installation(&first_data, &serde_json::to_value(first).unwrap(), || {
                Ok(locks.clone())
            })
            .unwrap();
        let parent = crate::unix_handoff::capture(std::process::id())
            .unwrap()
            .unwrap();
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let attempt = second_data
            .join("watchdog")
            .join(format!("handoff-{nonce}"));
        std::fs::create_dir_all(&attempt).unwrap();
        std::fs::write(
            attempt.join("request.json"),
            serde_json::to_vec(&serde_json::json!({
                "nonce": nonce,
                "kind": "update",
                "data": second_data,
                "parent": parent,
                "payload": second,
                "stalled": false,
                "created_ms": crate::store::now_ms(),
            }))
            .unwrap(),
        )
        .unwrap();
        let result =
            crate::unix_handoff::enter_with_claim(&second_data, &nonce, "update", |payload| {
                prepare_installation(&second_data, payload, || Ok(locks.clone()))
            });
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("a busy installed target acknowledged a live parent"),
        };
        assert!(error.contains("another profile"), "{error}");
        assert!(!attempt.join("ready.json").exists());
        assert!(!attempt.join("armed.json").exists());
        assert_eq!(
            crate::unix_handoff::capture(parent.pid).unwrap(),
            Some(parent)
        );
        assert_eq!(std::fs::read(&base.target).unwrap(), b"old");
    }

    #[test]
    fn a_partial_copy_failure_reopens_the_known_previous_build() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = Script([LaunchOutcome::Ready].into());
        let error = transact_portable_with(
            &data.0,
            &request,
            &mut launcher,
            &installation,
            |_, incoming| {
                std::fs::write(incoming, b"partial").unwrap();
                Err("injected disk full while copying".into())
            },
            |_, _| panic!("copy failure must not rename an executable"),
        )
        .unwrap_err();
        assert!(
            error.contains("disk full") && error.contains("frontend confirmed"),
            "{error}"
        );
        assert!(launcher.0.is_empty(), "previous build was not launched");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert!(!request.backup.exists());
        assert!(request.reserved.exists());
    }

    #[test]
    fn publication_rename_failure_restores_and_reopens_the_previous_build() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let incoming = sibling(&request.target, "incoming", &request.id).unwrap();
        let mut launcher = Script([LaunchOutcome::Ready].into());
        let error = transact_portable_with(
            &data.0,
            &request,
            &mut launcher,
            &installation,
            copy_executable,
            |from, to| {
                if from == incoming && to == request.target {
                    Err(std::io::Error::other("injected publication rename failure"))
                } else {
                    std::fs::rename(from, to)
                }
            },
        )
        .unwrap_err();
        assert!(
            error.contains("publication rename failure") && error.contains("frontend confirmed"),
            "{error}"
        );
        assert!(launcher.0.is_empty());
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert_eq!(std::fs::read(&request.backup).unwrap(), b"old");
        assert_eq!(std::fs::read(incoming).unwrap(), b"new");
        assert!(request.reserved.exists());
    }

    #[test]
    fn failed_atomic_rollback_keeps_both_builds_without_launching_unverified_bytes() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = Script([LaunchOutcome::Failed("new GUI failed".into())].into());
        let error = transact_portable_with(
            &data.0,
            &request,
            &mut launcher,
            &installation,
            copy_executable,
            |from, to| {
                if from == request.backup && to == request.target {
                    Err(std::io::Error::other("injected atomic rollback failure"))
                } else {
                    std::fs::rename(from, to)
                }
            },
        )
        .unwrap_err();
        assert!(error.contains("atomic rollback failure"), "{error}");
        assert!(launcher.0.is_empty());
        assert_eq!(std::fs::read(&request.target).unwrap(), b"new");
        assert_eq!(std::fs::read(&request.backup).unwrap(), b"old");
        assert_eq!(std::fs::read(&request.failed).unwrap(), b"new");
        assert!(request.reserved.exists());
    }

    #[test]
    fn a_target_changed_after_ready_is_not_replaced_or_launched_as_the_old_build() {
        let (data, request) = fixture();
        let (_, installation) =
            prepare_installation(&data.0, &serde_json::to_value(&request).unwrap(), || {
                Ok(data.0.join("package-locks"))
            })
            .unwrap();
        std::fs::write(&request.target, b"external update").unwrap();
        let mut launcher = Script([].into());
        let error = transact_portable(&data.0, &request, &mut launcher, &installation).unwrap_err();
        assert!(error.contains("missing or changed"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"external update");
        assert!(!request.backup.exists() && !request.failed.exists());
        assert!(request.reserved.exists());
    }

    #[test]
    fn an_external_change_during_copy_is_not_backed_up_or_launched_as_the_old_build() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = Script([].into());
        let error = transact_portable_with(
            &data.0,
            &request,
            &mut launcher,
            &installation,
            |source, incoming| {
                copy_executable(source, incoming)?;
                std::fs::write(&request.target, b"external update").unwrap();
                Ok(())
            },
            |_, _| panic!("changed target must not be renamed"),
        )
        .unwrap_err();
        assert!(error.contains("no old-build launch attempted"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"external update");
        assert!(!request.backup.exists() && !request.failed.exists());
        assert!(request.reserved.exists());
    }

    #[test]
    fn an_unknown_profile_owner_prevents_any_portable_replacement_or_launch() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let _gui = claim_profile(&data.0).unwrap();
        let mut launcher = Script([].into());
        let error = transact_portable(&data.0, &request, &mut launcher, &installation).unwrap_err();
        assert!(error.contains("another GUI owns"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert!(!request.backup.exists() && !request.failed.exists());
        assert!(request.reserved.exists());
    }

    #[test]
    fn confirmed_frontend_retires_only_this_attempts_backup_and_stage() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = Script([LaunchOutcome::Ready].into());
        transact_portable(&data.0, &request, &mut launcher, &installation).unwrap();
        assert_eq!(std::fs::read(&request.target).unwrap(), b"new");
        assert!(!request.backup.exists());
        assert!(!request.reserved.exists());
    }

    #[test]
    fn failed_frontend_restores_and_confirms_the_previous_executable() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = Script(
            [
                LaunchOutcome::Failed("new GUI failed".into()),
                LaunchOutcome::Ready,
            ]
            .into(),
        );
        let error = transact_portable(&data.0, &request, &mut launcher, &installation).unwrap_err();
        assert!(
            error.contains("previous Linux build frontend confirmed"),
            "{error}"
        );
        assert_eq!(std::fs::read(&request.target).unwrap(), b"old");
        assert_eq!(std::fs::read(&request.failed).unwrap(), b"new");
        assert!(request.reserved.exists());
    }

    #[test]
    fn a_gui_winning_the_post_failure_profile_race_prevents_rollback() {
        struct RacingLauncher(Option<ProfileInstance>);
        impl Launcher for RacingLauncher {
            fn launch(
                &mut self,
                data: &Path,
                _: &Path,
                _: Mode,
                _: &Build,
            ) -> LaunchOutcome {
                self.0 = Some(claim_profile(data).expect("the competing GUI wins the race"));
                LaunchOutcome::Failed("candidate exited before confirmation".into())
            }
        }

        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = RacingLauncher(None);
        let error = transact_portable(&data.0, &request, &mut launcher, &installation).unwrap_err();
        assert!(error.contains("another GUI owns"), "{error}");
        assert_eq!(std::fs::read(&request.target).unwrap(), b"new");
        assert_eq!(std::fs::read(&request.backup).unwrap(), b"old");
        assert!(!request.failed.exists());
        assert!(request.reserved.exists());
    }

    #[test]
    fn unknown_frontend_ownership_preserves_installed_copy_backup_and_stage() {
        let (data, request) = fixture();
        let installation = installation(&data, &request);
        let mut launcher = Script([LaunchOutcome::Unknown("unidentified GUI".into())].into());
        let error = transact_portable(&data.0, &request, &mut launcher, &installation).unwrap_err();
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
    fn a_partial_package_failure_never_launches_new_bytes_with_the_previous_build_nonce() {
        struct PartialInstaller(PathBuf);
        impl PackageInstaller for PartialInstaller {
            fn install(&mut self, _: Mode, _: &Path) -> Result<(), String> {
                std::fs::write(&self.0, b"new package payload").unwrap();
                Err("post-install configuration failed".into())
            }
        }
        let (data, mut request) = fixture();
        request.mode = Mode::Deb;
        let installation = installation(&data, &request);
        let mut launcher = Script([].into());
        let error = transact_package(
            &data.0,
            &request,
            &mut launcher,
            &mut PartialInstaller(request.target.clone()),
            &installation,
        )
        .unwrap_err();
        assert!(
            error.contains("post-install configuration failed"),
            "{error}"
        );
        assert!(error.contains("package-manager recovery"), "{error}");
        assert!(!error.contains("frontend confirmed"));
        assert_eq!(
            std::fs::read(&request.target).unwrap(),
            b"new package payload"
        );
        assert!(!request.backup.exists() && !request.failed.exists());
        assert!(request.reserved.exists());
    }

    #[test]
    fn package_startup_failure_retains_the_verified_package_for_native_recovery() {
        let (data, mut request) = fixture();
        request.mode = Mode::Deb;
        let installation = installation(&data, &request);
        let mut launcher = Script([LaunchOutcome::Failed("no frontend".into())].into());
        let error = transact_package(
            &data.0,
            &request,
            &mut launcher,
            &mut Installer(Ok(())),
            &installation,
        )
        .unwrap_err();
        assert!(error.contains("package-manager recovery"), "{error}");
        assert!(request.reserved.exists());
    }

    #[test]
    fn package_manager_failure_reopens_and_confirms_the_unchanged_build() {
        let (data, mut request) = fixture();
        request.mode = Mode::Rpm;
        let installation = installation(&data, &request);
        let mut launcher = Script([LaunchOutcome::Ready].into());
        let error = transact_package(
            &data.0,
            &request,
            &mut launcher,
            &mut Installer(Err("package install refused".into())),
            &installation,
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
