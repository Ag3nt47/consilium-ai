//! A detached macOS update keeps its previous bundle until the new frontend confirms startup.
//! Every moved bundle has one unique, non-`.app` evidence path. Unknown live owners stop rollback.

use crate::build_id::Build;
use crate::profile_instance::{Acquisition, ProfileInstance};
use crate::startup_receipt::{self, LaunchOutcome};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    target: PathBuf,
    incoming: PathBuf,
    reserved: PathBuf,
    backup: PathBuf,
    expected: Build,
    previous: Build,
    incoming_digest: String,
    previous_digest: String,
}

fn executable(bundle: &Path) -> PathBuf {
    bundle.join("Contents").join("MacOS").join("consilium")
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

pub(crate) fn log(data: &Path, message: &str) -> Result<(), String> {
    let dir = data.join("update");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("install.log"))
        .map_err(|e| e.to_string())?;
    let line = format!("{} {message}\n", crate::store::now_ms());
    log.write_all(line.as_bytes())
        .and_then(|_| log.sync_data())
        .map_err(|e| e.to_string())
}

/// Validate the exact running bundle, rather than resolving an application by its display name.
pub(crate) fn installed_bundle(data: &Path, exe: &Path) -> Result<PathBuf, String> {
    let exe = std::fs::canonicalize(exe).map_err(|e| format!("locate running executable: {e}"))?;
    let app = exe
        .ancestors()
        .nth(3)
        .ok_or("can't find the running app bundle")?;
    if app.extension().and_then(|v| v.to_str()) != Some("app") || executable(app) != exe {
        return Err("Consilium isn't running from a complete installed .app bundle".into());
    }
    let data = std::fs::canonicalize(data).map_err(|e| e.to_string())?;
    if app.starts_with(data.join("update"))
        || app.starts_with("/Volumes")
        || app
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation")
    {
        return Err("Consilium is running from staging, a mounted image or App Translocation; open the installed app before updating".into());
    }
    Ok(app.to_path_buf())
}

#[cfg(target_os = "macos")]
fn unregister(path: &Path) {
    let _ = std::process::Command::new("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
        .arg("-u").arg(path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

/// Migrate only the known former staging paths; never erase a previous install or an active copy.
#[cfg(target_os = "macos")]
pub(crate) fn migrate_legacy_staging(data: &Path) -> Result<(), String> {
    let running = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    migrate_known_paths(data, running.as_deref(), unregister)
}

#[cfg(any(target_os = "macos", test))]
fn migrate_known_paths(
    data: &Path,
    running: Option<&Path>,
    mut unregister_path: impl FnMut(&Path),
) -> Result<(), String> {
    if data.join("update").join("installing.lock").exists() {
        return Ok(());
    }
    let dir = data.join("update");
    if !dir.is_dir() {
        return Ok(());
    }
    for name in [
        "Consilium.app",
        "Consilium.app.tmp",
        "Consilium.app.download",
        "Consilium.app.previous",
        "Consilium.app.failed",
    ] {
        let source = dir.join(name);
        if !source.exists() {
            continue;
        }
        let canonical = std::fs::canonicalize(&source).map_err(|e| e.to_string())?;
        if running.is_some_and(|exe| exe.starts_with(&canonical)) {
            continue;
        }
        let original_nested = source.join("Consilium.app");
        if original_nested.is_dir() {
            unregister_path(&original_nested);
        }
        unregister_path(&source);
        let destination = if name == "Consilium.app" && !crate::update::staged_app(data).exists() {
            crate::update::staged_app(data)
        } else {
            dir.join(format!("legacy-preserved-{}", uuid::Uuid::new_v4()))
        };
        std::fs::rename(&source, &destination)
            .map_err(|e| format!("preserve legacy staging {}: {e}", source.display()))?;
        // Older shell rollback could nest one full bundle inside the fixed failed directory.
        let nested = destination.join("Consilium.app");
        if nested.is_dir() {
            std::fs::rename(&nested, destination.join("nested-preserved"))
                .map_err(|e| format!("preserve nested failed bundle: {e}"))?;
        }
        log(
            data,
            &format!(
                "preserved legacy staging {} as {}",
                source.display(),
                destination.display()
            ),
        )?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn spawn(
    data: &Path,
    staged: &Path,
    target: &Path,
    expected: Build,
) -> Result<(), String> {
    let data = std::fs::canonicalize(data).map_err(|e| e.to_string())?;
    let running = installed_bundle(&data, &std::env::current_exe().map_err(|e| e.to_string())?)?;
    if std::fs::canonicalize(target).map_err(|e| e.to_string())? != running {
        return Err("update target differs from the running installed bundle".into());
    }
    let target = running;
    let staged = std::fs::canonicalize(staged).map_err(|e| e.to_string())?;
    if staged != crate::update::staged_app(&data) {
        return Err("the staged app is outside this profile's staging location".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let parent = target
        .parent()
        .ok_or("installed app has no parent directory")?;
    let reserved = data.join("update").join(format!("install-{id}.staged"));
    let incoming = parent.join(format!(".Consilium.incoming-{id}"));
    let backup = parent.join(format!(".Consilium.backup-{id}"));
    log(
        &data,
        &format!("preparing native update {id} for {}", expected.label()),
    )?;
    std::fs::rename(&staged, &reserved).map_err(|e| format!("reserve the staged update: {e}"))?;
    let prepared = (|| {
        if crate::update::bundle_version(&reserved).as_deref() != Some(expected.version.as_str()) {
            return Err("the staged version changed before its update handoff".to_string());
        }
        let copied = std::process::Command::new("/usr/bin/ditto")
            .arg(&reserved)
            .arg(&incoming)
            .output()
            .map_err(|e| e.to_string())?;
        if !copied.status.success() {
            return Err("couldn't prepare the update beside the installed app".to_string());
        }
        let verified = std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&incoming)
            .status()
            .map_err(|e| e.to_string())?;
        if !verified.success() {
            return Err("the prepared update did not pass signature verification".into());
        }
        let request = Request {
            id,
            target: target.clone(),
            incoming: incoming.clone(),
            reserved: reserved.clone(),
            backup,
            expected,
            previous: Build::this(),
            incoming_digest: digest(&executable(&incoming))?,
            previous_digest: digest(&executable(&target))?,
        };
        crate::unix_handoff::spawn(
            &data,
            "update",
            serde_json::to_value(request).map_err(|e| e.to_string())?,
            false,
        )
    })();
    if prepared.is_err() {
        // The GUI remains open if no helper was armed. Preserve a concurrently published stage.
        if !staged.exists() {
            let _ = std::fs::rename(&reserved, &staged);
        }
        if incoming.exists() {
            let _ = std::fs::remove_dir_all(&incoming);
        }
    }
    prepared
}

trait Launcher {
    fn launch(&mut self, data: &Path, exe: &Path, build: &Build) -> LaunchOutcome;
}

struct NativeLauncher;
impl Launcher for NativeLauncher {
    fn launch(&mut self, data: &Path, exe: &Path, build: &Build) -> LaunchOutcome {
        startup_receipt::launch(data, exe, build)
    }
}

fn claim_profile(data: &Path) -> Result<ProfileInstance, String> {
    match ProfileInstance::acquire(data).map_err(|e| e.to_string())? {
        Acquisition::Acquired(guard) => Ok(guard),
        Acquisition::Busy { .. } => {
            Err("another GUI owns the profile; preserving every update bundle".into())
        }
    }
}

struct InstallationClaim {
    _file: std::fs::File,
}

fn claim_installation(data: &Path, request: &Request) -> Result<InstallationClaim, String> {
    if installed_bundle(data, &executable(&request.target))? != request.target {
        return Err("the update target is not the requested installed bundle".into());
    }
    // Profiles can run independently, but their transactions must serialize a shared install.
    // The worker obtains this claim before acknowledging readiness to its still-running parent.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(request.target.with_extension("update.lock"))
        .map_err(|e| format!("open installed-target update lock: {e}"))?;
    file.try_lock()
        .map_err(|e| format!("another profile is updating this installed bundle: {e}"))?;
    Ok(InstallationClaim { _file: file })
}

#[cfg(target_os = "macos")]
fn exchange_bundles(first: &Path, second: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let first = std::ffi::CString::new(first.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let second =
        std::ffi::CString::new(second.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // Both directories were prepared on the same volume. The installed path never disappears.
    if unsafe { libc::renamex_np(first.as_ptr(), second.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(format!(
            "atomic bundle exchange failed: {}",
            std::io::Error::last_os_error()
        ))
    }
}

// The macOS production transaction uses the atomic API above. This reversible fallback lets
// other hosts run the same transaction/receipt filesystem tests against isolated fixtures.
#[cfg(not(target_os = "macos"))]
fn exchange_bundles(first: &Path, second: &Path) -> Result<(), String> {
    let saved = first.with_extension(format!("exchange-{}", uuid::Uuid::new_v4()));
    std::fs::rename(first, &saved).map_err(|e| e.to_string())?;
    if let Err(error) = std::fs::rename(second, first) {
        let _ = std::fs::rename(&saved, first);
        return Err(error.to_string());
    }
    if let Err(error) = std::fs::rename(&saved, second) {
        let _ = std::fs::rename(first, second);
        let _ = std::fs::rename(&saved, first);
        return Err(error.to_string());
    }
    Ok(())
}

fn validate(data: &Path, request: &Request) -> Result<(), String> {
    if uuid::Uuid::parse_str(&request.id).is_err() {
        return Err("invalid update attempt".into());
    }
    let parent = request
        .target
        .parent()
        .ok_or("update target has no parent")?;
    if installed_bundle(data, &executable(&request.target))? != request.target {
        return Err("update target is not the prepared installed bundle".into());
    }
    if request.target.extension().and_then(|e| e.to_str()) != Some("app")
        || request.incoming != parent.join(format!(".Consilium.incoming-{}", request.id))
        || request.backup != parent.join(format!(".Consilium.backup-{}", request.id))
        || request.reserved
            != data
                .join("update")
                .join(format!("install-{}.staged", request.id))
        || request.backup.exists()
        || request.target.starts_with(data.join("update"))
    {
        return Err("unsafe update paths or a preexisting backup; preserving the bundles".into());
    }
    if digest(&executable(&request.target))? != request.previous_digest
        || digest(&executable(&request.incoming))? != request.incoming_digest
    {
        return Err("an update executable changed after the handoff was prepared".into());
    }
    if std::fs::canonicalize(&request.incoming).ok().as_ref() != Some(&request.incoming)
        || std::fs::canonicalize(&request.reserved).ok().as_ref() != Some(&request.reserved)
    {
        return Err("an update snapshot was redirected after preparation".into());
    }
    Ok(())
}

fn transact(
    data: &Path,
    request: &Request,
    launcher: &mut impl Launcher,
    _installation: &InstallationClaim,
) -> Result<(), String> {
    let guard = claim_profile(data)?;
    validate(data, request)?;
    log(
        data,
        &format!(
            "update {} replacing {}",
            request.id,
            request.target.display()
        ),
    )?;
    std::fs::rename(&request.incoming, &request.backup)
        .map_err(|e| format!("prepare incoming bundle for atomic exchange: {e}"))?;
    if let Err(error) = exchange_bundles(&request.target, &request.backup) {
        drop(guard);
        log(
            data,
            &format!(
                "update {} exchange failed; installed and prepared bundles retained: {error}",
                request.id
            ),
        )?;
        if digest(&executable(&request.target)).ok().as_ref() == Some(&request.previous_digest) {
            let _ = launcher.launch(data, &executable(&request.target), &request.previous);
        }
        return Err(error);
    }
    drop(guard);
    match launcher.launch(data, &executable(&request.target), &request.expected) {
        LaunchOutcome::Ready => {
            log(
                data,
                &format!(
                    "update {} frontend confirmed; retiring its backup",
                    request.id
                ),
            )?;
            if let Err(error) = std::fs::remove_dir_all(&request.backup) {
                log(
                    data,
                    &format!(
                        "update {} retained backup after cleanup failure: {error}",
                        request.id
                    ),
                )?;
            }
            if let Err(error) = std::fs::remove_dir_all(&request.reserved) {
                log(
                    data,
                    &format!(
                        "update {} retained reserved source after cleanup failure: {error}",
                        request.id
                    ),
                )?;
            }
            Ok(())
        }
        LaunchOutcome::Unknown(error) => {
            log(
                data,
                &format!(
                    "update {} ownership unknown; retained installed copy and backup: {error}",
                    request.id
                ),
            )?;
            Err(error)
        }
        LaunchOutcome::Failed(error) => {
            // The launcher has retired its owned child. Reacquire to close the manual-launch gap.
            let guard = claim_profile(data)?;
            // Keep every rename on the installed bundle's volume, even with an external home.
            let failed = request
                .target
                .parent()
                .ok_or("installed bundle has no parent")?
                .join(format!(".Consilium.failed-{}", uuid::Uuid::new_v4()));
            log(
                data,
                &format!(
                    "update {} rolling back after {error}; failed copy: {}",
                    request.id,
                    failed.display()
                ),
            )?;
            exchange_bundles(&request.target, &request.backup).map_err(|e| {
                format!(
                    "restore previous bundle: {e}; preserved backup at {}",
                    request.backup.display()
                )
            })?;
            if let Err(error) = std::fs::rename(&request.backup, &failed) {
                log(
                    data,
                    &format!(
                        "update {} previous copy restored; failed copy retained at {}: {error}",
                        request.id,
                        request.backup.display()
                    ),
                )?;
            }
            drop(guard);
            match launcher.launch(data, &executable(&request.target), &request.previous) {
                LaunchOutcome::Ready => log(
                    data,
                    &format!(
                        "update {} previous frontend restored and confirmed",
                        request.id
                    ),
                )?,
                LaunchOutcome::Failed(why) | LaunchOutcome::Unknown(why) => log(
                    data,
                    &format!(
                        "update {} previous bundle restored; relaunch unconfirmed: {why}",
                        request.id
                    ),
                )?,
            }
            Err(format!(
                "new frontend did not start; previous bundle restored: {error}"
            ))
        }
    }
}

pub(crate) fn worker_main(data: &Path, nonce: &str) -> Result<(), String> {
    let (context, (request, installation)) =
        crate::unix_handoff::enter_with_claim(data, nonce, "update", |payload| {
            let request: Request =
                serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
            let installation = claim_installation(data, &request)?;
            validate(data, &request)?;
            Ok((request, installation))
        })?;
    let result = transact(&context.data, &request, &mut NativeLauncher, &installation);
    if let Err(error) = &result {
        let _ = log(data, &format!("native update worker stopped: {error}"));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Script(VecDeque<LaunchOutcome>);
    impl Launcher for Script {
        fn launch(&mut self, _: &Path, exe: &Path, _: &Build) -> LaunchOutcome {
            assert!(exe.is_file());
            self.0.pop_front().expect("unexpected launch")
        }
    }

    fn transact(
        data: &Path,
        request: &Request,
        launcher: &mut impl Launcher,
    ) -> Result<(), String> {
        let installation = claim_installation(data, request)?;
        super::transact(data, request, launcher, &installation)
    }

    fn fixture() -> (PathBuf, Request) {
        let data =
            std::env::temp_dir().join(format!("consilium-native-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(data.join("update")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let target = data.join("Consilium.app");
        let incoming = data.join(format!(".Consilium.incoming-{id}"));
        let reserved = data.join("update").join(format!("install-{id}.staged"));
        for (bundle, value) in [
            (&target, b"old".as_slice()),
            (&incoming, b"new".as_slice()),
            (&reserved, b"new".as_slice()),
        ] {
            std::fs::create_dir_all(executable(bundle).parent().unwrap()).unwrap();
            std::fs::write(executable(bundle), value).unwrap();
        }
        let data = std::fs::canonicalize(data).unwrap();
        let request = Request {
            id: id.clone(),
            target: std::fs::canonicalize(target).unwrap(),
            incoming: std::fs::canonicalize(incoming).unwrap(),
            reserved: std::fs::canonicalize(reserved).unwrap(),
            backup: data.join(format!(".Consilium.backup-{id}")),
            expected: Build {
                version: "2".into(),
                ..Build::default()
            },
            previous: Build {
                version: "1".into(),
                ..Build::default()
            },
            incoming_digest: digest(&executable(&data.join(format!(".Consilium.incoming-{id}"))))
                .unwrap(),
            previous_digest: digest(&executable(&data.join("Consilium.app"))).unwrap(),
        };
        (data, request)
    }

    #[test]
    fn accepted_but_unready_child_rolls_back_and_preserves_failed_bundle() {
        let (data, request) = fixture();
        let mut script = Script(
            [
                LaunchOutcome::Failed("no frontend acknowledgement".into()),
                LaunchOutcome::Ready,
            ]
            .into(),
        );
        assert!(transact(&data, &request, &mut script).is_err());
        assert_eq!(std::fs::read(executable(&request.target)).unwrap(), b"old");
        let failed: Vec<_> = std::fs::read_dir(&data)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".Consilium.failed-")
            })
            .collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(
            std::fs::read(executable(&failed[0].path())).unwrap(),
            b"new"
        );
        assert!(!failed[0].path().join("Consilium.app").exists());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn unknown_live_owner_preserves_installed_and_previous_copies() {
        let (data, request) = fixture();
        let mut script = Script([LaunchOutcome::Unknown("unidentified live GUI".into())].into());
        assert!(transact(&data, &request, &mut script).is_err());
        assert_eq!(std::fs::read(executable(&request.target)).unwrap(), b"new");
        assert_eq!(std::fs::read(executable(&request.backup)).unwrap(), b"old");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn confirmation_removes_only_this_attempts_backup_and_appends_logs() {
        let (data, request) = fixture();
        let evidence = data.join("update").join("failed-earlier");
        std::fs::create_dir(&evidence).unwrap();
        log(&data, "earlier attempt evidence").unwrap();
        let mut script = Script([LaunchOutcome::Ready].into());
        transact(&data, &request, &mut script).unwrap();
        assert!(!request.backup.exists());
        assert!(!request.reserved.exists());
        assert!(evidence.exists());
        let log = std::fs::read_to_string(data.join("update/install.log")).unwrap();
        assert!(log.contains("earlier attempt evidence") && log.contains("frontend confirmed"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn preexisting_backup_and_changed_executable_are_never_overwritten() {
        let (data, request) = fixture();
        std::fs::create_dir(&request.backup).unwrap();
        assert!(validate(&data, &request).is_err());
        std::fs::remove_dir(&request.backup).unwrap();
        std::fs::write(executable(&request.incoming), b"changed").unwrap();
        assert!(validate(&data, &request).is_err());
        assert_eq!(std::fs::read(executable(&request.target)).unwrap(), b"old");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn consecutive_failures_use_distinct_quarantines_without_nesting_or_overwriting_evidence() {
        let (data, request) = fixture();
        let earlier = data.join(".Consilium.failed-earlier");
        std::fs::create_dir(&earlier).unwrap();
        std::fs::write(earlier.join("evidence"), b"keep earlier failure").unwrap();
        for attempt in 0..2 {
            if attempt > 0 {
                std::fs::create_dir_all(executable(&request.incoming).parent().unwrap()).unwrap();
                std::fs::write(executable(&request.incoming), b"new").unwrap();
            }
            let mut script = Script(
                [
                    LaunchOutcome::Failed("unready".into()),
                    LaunchOutcome::Ready,
                ]
                .into(),
            );
            assert!(transact(&data, &request, &mut script).is_err());
            assert_eq!(std::fs::read(executable(&request.target)).unwrap(), b"old");
        }
        let failed: Vec<_> = std::fs::read_dir(&data)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".Consilium.failed-")
                    && e.path() != earlier
            })
            .collect();
        assert_eq!(failed.len(), 2);
        for entry in failed {
            assert_eq!(std::fs::read(executable(&entry.path())).unwrap(), b"new");
            assert!(!entry.path().join("Consilium.app").exists());
        }
        assert_eq!(
            std::fs::read(earlier.join("evidence")).unwrap(),
            b"keep earlier failure"
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn legacy_migration_preserves_a_running_bundle_then_migrates_when_inactive() {
        let (data, _) = fixture();
        let legacy = data.join("update/Consilium.app");
        std::fs::create_dir_all(executable(&legacy).parent().unwrap()).unwrap();
        std::fs::write(executable(&legacy), b"running legacy copy").unwrap();
        let running = std::fs::canonicalize(executable(&legacy)).unwrap();
        let mut unregistered = Vec::new();
        migrate_known_paths(&data, Some(&running), |p| {
            unregistered.push(p.to_path_buf())
        })
        .unwrap();
        assert!(legacy.exists());
        assert!(!crate::update::staged_app(&data).exists());
        assert!(unregistered.is_empty());
        migrate_known_paths(&data, None, |p| unregistered.push(p.to_path_buf())).unwrap();
        assert!(!legacy.exists());
        assert_eq!(
            std::fs::read(executable(&crate::update::staged_app(&data))).unwrap(),
            b"running legacy copy"
        );
        assert_eq!(unregistered, vec![legacy]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn active_transaction_blocks_legacy_migration_and_staged_target_cannot_be_installed() {
        let (data, _) = fixture();
        let legacy = data.join("update/Consilium.app");
        std::fs::create_dir_all(executable(&legacy).parent().unwrap()).unwrap();
        std::fs::write(executable(&legacy), b"legacy").unwrap();
        std::fs::write(
            data.join("update/installing.lock"),
            b"active transaction evidence",
        )
        .unwrap();
        migrate_known_paths(&data, None, |_| panic!("an active bundle was unregistered")).unwrap();
        assert!(legacy.exists());
        assert!(installed_bundle(&data, &executable(&legacy)).is_err());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn another_profile_updating_the_same_install_prevents_any_bundle_move() {
        let (data, request) = fixture();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(request.target.with_extension("update.lock"))
            .unwrap();
        held.try_lock().unwrap();
        let mut never_launch = Script(VecDeque::new());
        let error = transact(&data, &request, &mut never_launch).unwrap_err();
        assert!(error.contains("another profile"));
        assert_eq!(std::fs::read(executable(&request.target)).unwrap(), b"old");
        assert_eq!(
            std::fs::read(executable(&request.incoming)).unwrap(),
            b"new"
        );
        assert!(!request.backup.exists());
        drop(held);
        std::fs::remove_dir_all(data).unwrap();
    }
}
