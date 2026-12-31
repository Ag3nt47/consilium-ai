//! Immutable Windows install inputs and the parent's nonce-bound helper arm.

use crate::build_id::Build;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

const CONTROL_LIMIT: u64 = 64 * 1024;

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > CONTROL_LIMIT {
        return Err("update metadata is not a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(CONTROL_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > CONTROL_LIMIT {
        return Err("update metadata grew beyond its size limit".into());
    }
    Ok(bytes)
}

fn resolved(path: &Path) -> Result<PathBuf, String> {
    let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let path = crate::profile_instance::windows_path(&path);
    Ok(path)
}

fn same_location(actual: &Path, logical: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let fold = |unit: u16| {
            if (u16::from(b'A')..=u16::from(b'Z')).contains(&unit) {
                unit + u16::from(b'a' - b'A')
            } else {
                unit
            }
        };
        actual
            .as_os_str()
            .encode_wide()
            .map(fold)
            .eq(logical.as_os_str().encode_wide().map(fold))
    }
    #[cfg(not(windows))]
    {
        actual == logical
    }
}

fn staging_child(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let logical = parent.join(name);
    let metadata = std::fs::symlink_metadata(&logical).map_err(|e| e.to_string())?;
    let redirected = metadata.file_type().is_symlink();
    #[cfg(windows)]
    let redirected = {
        use std::os::windows::fs::MetadataExt;
        // Junctions and other reparse points need not report FileType::is_symlink().
        redirected || metadata.file_attributes() & 0x400 != 0
    };
    if redirected || !metadata.is_dir() {
        return Err(format!(
            "the Windows staging directory {name} is redirected or not a directory"
        ));
    }
    let actual = resolved(&logical)?;
    if !same_location(&actual, &logical) {
        return Err(format!(
            "the Windows staging directory {name} resolves outside its expected parent"
        ));
    }
    Ok(actual)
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

fn version(dir: &Path) -> Result<String, String> {
    let bytes = read_bounded(&dir.join("VERSION"))?;
    let version = std::str::from_utf8(&bytes)
        .map_err(|e| e.to_string())?
        .trim();
    if version.is_empty() {
        return Err("the Windows stage has no version".into());
    }
    Ok(version.into())
}

fn captured_build(data: &Path, version: &str) -> Result<Build, String> {
    let path = super::build_stamp(data);
    let stamped = if path.try_exists().map_err(|e| e.to_string())? {
        let value = serde_json::from_slice(&read_bounded(&path)?).map_err(|e| e.to_string())?;
        Some(Build::from_peer(&value).ok_or("the Windows build stamp is invalid")?)
    } else {
        None
    };
    Ok(stamped
        .filter(|build| build.version == version)
        .unwrap_or_else(|| Build {
            version: version.into(),
            ..Build::default()
        }))
}

#[derive(Serialize)]
struct ReservationRecord<'a> {
    asset: &'a Path,
    digest: &'a str,
    build: &'a Build,
}

pub(crate) struct Reservation {
    pub(crate) asset: PathBuf,
    pub(crate) dir: PathBuf,
    pub(crate) build: Build,
    pub(crate) digest: String,
}

impl Reservation {
    pub(crate) fn reserve(data: &Path, selected: &Path, expected: &Build) -> Result<Self, String> {
        Self::reserve_with(data, selected, expected, |_| Ok(()))
    }

    fn reserve_with(
        data: &Path,
        selected: &Path,
        expected: &Build,
        after_move: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Self, String> {
        let data = resolved(data)?;
        // The selected profile may itself be an alias. Its staging children must be ordinary
        // directories: renaming a canonicalized junction target could move unrelated files.
        let update = staging_child(&data, "update")?;
        let next = staging_child(&update, "next")?;
        if !std::fs::symlink_metadata(selected)
            .map_err(|e| e.to_string())?
            .is_file()
        {
            return Err("the selected Windows update is not a regular file".into());
        }
        let selected = resolved(selected)?;
        if selected.parent() != Some(next.as_path())
            || !std::fs::symlink_metadata(&selected)
                .map_err(|e| e.to_string())?
                .is_file()
        {
            return Err("the selected Windows update is outside this profile's stage".into());
        }
        if !selected
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("consilium.exe")
                    || name.eq_ignore_ascii_case("Consilium-Windows-Setup.exe")
            })
        {
            return Err("the selected Windows stage has an unexpected asset name".into());
        }
        let staged_version = version(&next)?;
        let release = super::release_stage::read(&data, &next, &staged_version)?;
        let build = match &release {
            Some(receipt) => receipt.build.clone(),
            None => captured_build(&data, &staged_version)?,
        };
        if &build != expected {
            return Err("the staged Windows build changed before reservation".into());
        }
        let selected_digest = digest(&selected)?;
        let file_name = selected
            .file_name()
            .ok_or("the Windows update has no file name")?;
        let dir = update.join(format!("windows-install-{}", uuid::Uuid::new_v4()));
        if dir.try_exists().map_err(|e| e.to_string())? {
            return Err("the Windows update reservation already exists".into());
        }
        std::fs::rename(&next, &dir).map_err(|e| format!("reserve Windows update: {e}"))?;
        let asset = dir.join(file_name);
        let result = (|| {
            after_move(&dir)?;
            if resolved(&dir)? != dir
                || resolved(&asset)?.parent() != Some(dir.as_path())
                || version(&dir)? != build.version
                || digest(&asset)? != selected_digest
            {
                return Err("the selected Windows stage changed while being reserved".to_string());
            }
            if let Some(receipt) = &release {
                receipt.verify(&data, &build, &file_name.to_string_lossy(), &selected_digest)?;
                if super::release_stage::read(&data, &dir, &build.version)?.as_ref() != Some(receipt) {
                    return Err("The installer source changed during reservation.".into());
                }
            }
            let reservation = Self {
                asset,
                dir: dir.clone(),
                build,
                digest: selected_digest,
            };
            let record = serde_json::to_vec(&ReservationRecord {
                asset: &reservation.asset,
                digest: &reservation.digest,
                build: &reservation.build,
            })
            .map_err(|e| e.to_string())?;
            crate::store::write_atomic(&dir.join("reservation.json"), &record)
                .map_err(|e| e.to_string())?;
            Ok(reservation)
        })();
        // Never restore over a publisher's newer `next`, and never discard the private inputs.
        result.map_err(|error| {
            format!(
                "{error}; Windows recovery reservation retained at {}",
                dir.display()
            )
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ready {
    pub(crate) nonce: String,
    pub(crate) helper_pid: u32,
    pub(crate) helper_started_ticks: u64,
    pub(crate) parent_pid: u32,
    pub(crate) parent_started_ticks: u64,
}

pub(crate) fn ready_path(data: &Path, nonce: &str) -> PathBuf {
    data.join("watchdog")
        .join(format!("startup-{nonce}"))
        .join("update-helper-ready.json")
}

pub(crate) fn arm_path(data: &Path, nonce: &str) -> PathBuf {
    data.join("watchdog")
        .join(format!("startup-{nonce}"))
        .join("update-helper-armed.json")
}

fn validate_ready(
    bytes: &[u8],
    nonce: &str,
    helper_pid: u32,
    parent_pid: u32,
    parent_started_ticks: u64,
    mut live_generation: impl FnMut(u32) -> Result<u64, String>,
) -> Result<Ready, String> {
    if bytes.len() as u64 > CONTROL_LIMIT {
        return Err("Windows helper control file exceeds its size limit".into());
    }
    if uuid::Uuid::parse_str(nonce)
        .map_err(|e| e.to_string())?
        .to_string()
        != nonce
    {
        return Err("invalid Windows helper nonce".into());
    }
    let ready: Ready = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if ready.nonce != nonce
        || helper_pid == 0
        || ready.helper_pid != helper_pid
        || parent_pid == 0
        || ready.parent_pid != parent_pid
        || parent_started_ticks == 0
        || ready.parent_started_ticks != parent_started_ticks
        || ready.helper_started_ticks == 0
    {
        return Err("Windows helper readiness belongs to a different attempt or process".into());
    }
    if live_generation(helper_pid)? != ready.helper_started_ticks {
        return Err("the Windows helper process generation changed".into());
    }
    Ok(ready)
}

#[cfg(windows)]
fn live_helper_generation(pid: u32) -> Result<u64, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE,
    };
    let expected = crate::restart::windows::started_ticks(pid)?;
    // SYNCHRONIZE pins the liveness check to the same kernel process used for birth time.
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if process.is_null() {
        return Err(format!(
            "can't open Windows helper {pid}: {}",
            std::io::Error::last_os_error()
        ));
    }
    let result = (|| {
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        if unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) }
            == 0
        {
            return Err(format!(
                "can't identify Windows helper: {}",
                std::io::Error::last_os_error()
            ));
        }
        let ticks = ((u64::from(creation.dwHighDateTime) << 32)
            | u64::from(creation.dwLowDateTime))
            + 504_911_232_000_000_000;
        if ticks != expected || unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT {
            return Err("the Windows helper exited or changed generation".into());
        }
        Ok(ticks)
    })();
    unsafe { CloseHandle(process) };
    result
}

#[cfg(windows)]
pub(crate) fn wait_ready(
    data: &Path,
    nonce: &str,
    helper_pid: u32,
    parent_started_ticks: u64,
) -> Result<Ready, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let failure = loop {
        let result = read_bounded(&ready_path(data, nonce)).and_then(|bytes| {
            validate_ready(
                &bytes,
                nonce,
                helper_pid,
                std::process::id(),
                parent_started_ticks,
                live_helper_generation,
            )
        });
        match result {
            Ok(ready) => return Ok(ready),
            Err(error) if std::time::Instant::now() >= deadline => break error,
            Err(_) => {}
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    Err(format!(
        "Windows helper was not armed; Consilium stayed open: {failure}"
    ))
}

fn arm_with(
    data: &Path,
    ready: &Ready,
    parent_pid: u32,
    parent_started_ticks: u64,
    live_generation: impl FnMut(u32) -> Result<u64, String>,
) -> Result<(), String> {
    let current = validate_ready(
        &read_bounded(&ready_path(data, &ready.nonce))?,
        &ready.nonce,
        ready.helper_pid,
        parent_pid,
        parent_started_ticks,
        live_generation,
    )?;
    if &current != ready {
        return Err("Windows helper readiness changed before arming".into());
    }
    let bytes = serde_json::to_vec(ready).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&arm_path(data, &ready.nonce), &bytes).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub(crate) fn arm(data: &Path, ready: &Ready) -> Result<(), String> {
    arm_with(
        data,
        ready,
        std::process::id(),
        crate::restart::windows::started_ticks(std::process::id())?,
        live_helper_generation,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "consilium-windows-reservation-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(resolved(&dir).unwrap())
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn build(number: u64) -> Build {
        Build {
            version: "2.0.0".into(),
            number,
            commit: format!("{number:08x}"),
        }
    }

    fn stage(data: &Path, name: &str, bytes: &[u8], build: &Build) -> PathBuf {
        let next = super::super::staged_dir(data);
        std::fs::create_dir_all(&next).unwrap();
        std::fs::write(next.join("VERSION"), format!("{}\n", build.version)).unwrap();
        std::fs::write(
            super::super::build_stamp(data),
            serde_json::to_vec(build).unwrap(),
        )
        .unwrap();
        let asset = next.join(name);
        std::fs::write(&asset, bytes).unwrap();
        if name == "Consilium-Windows-Setup.exe" {
            std::fs::write(data.join("update-source.json"), r#"{"repository":"alice/app"}"#).unwrap();
            let hash = digest(&asset).unwrap();
            let receipt = crate::update::release_stage::Receipt {
                repository: "alice/app".into(), build: build.clone(), asset: name.into(),
                download_sha256: hash.clone(), payload_sha256: hash,
            };
            std::fs::write(next.join("RELEASE.json"), serde_json::to_vec(&receipt).unwrap()).unwrap();
        }
        asset
    }

    #[cfg(any(unix, windows))]
    fn redirect_directory(link: &Path, target: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let output = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .creation_flags(0x0800_0000)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn redirected_staging_children_are_rejected_without_moving_external_inputs() {
        for child in ["update", "next"] {
            let data = Scratch::new();
            let profile = data.0.join("profile");
            let external = data.0.join("external-inputs");
            std::fs::create_dir(&profile).unwrap();
            std::fs::create_dir(&external).unwrap();
            let (link, original_stage) = if child == "update" {
                let next = external.join("next");
                std::fs::create_dir(&next).unwrap();
                (profile.join("update"), next)
            } else {
                std::fs::create_dir(profile.join("update")).unwrap();
                (profile.join("update").join("next"), external.clone())
            };
            redirect_directory(&link, &external);
            std::fs::write(original_stage.join("VERSION"), "2.0.0\n").unwrap();
            std::fs::write(original_stage.join("consilium.exe"), b"external asset").unwrap();
            std::fs::write(
                super::super::build_stamp(&profile),
                serde_json::to_vec(&build(2)).unwrap(),
            )
            .unwrap();
            let selected = super::super::staged_dir(&profile).join("consilium.exe");
            let error = match Reservation::reserve(&profile, &selected, &build(2)) {
                Err(error) => error,
                Ok(_) => panic!("redirected {child} was reserved"),
            };
            assert!(error.contains("redirected"), "{child}: {error}");
            assert!(original_stage.is_dir(), "external directory was moved");
            assert_eq!(
                std::fs::read(original_stage.join("consilium.exe")).unwrap(),
                b"external asset"
            );
            assert!(same_location(
                &resolved(&link).unwrap(),
                &resolved(&external).unwrap()
            ));
            for directory in [&profile, &profile.join("update"), &external] {
                assert!(
                    !std::fs::read_dir(directory).unwrap().any(|entry| {
                        entry
                            .unwrap()
                            .file_name()
                            .to_string_lossy()
                            .starts_with("windows-install-")
                    }),
                    "a reservation was created for redirected {child}"
                );
            }
            #[cfg(unix)]
            std::fs::remove_file(&link).unwrap();
            #[cfg(windows)]
            std::fs::remove_dir(&link).unwrap();
            assert_eq!(
                std::fs::read(original_stage.join("consilium.exe")).unwrap(),
                b"external asset"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn ordinary_staging_case_aliases_keep_the_same_directory_identity() {
        let data = Scratch::new();
        std::fs::create_dir_all(data.0.join("UPdate/NEXt")).unwrap();
        let selected = stage(&data.0, "consilium.exe", b"abc", &build(2));
        let reservation = Reservation::reserve(&data.0, &selected, &build(2)).unwrap();
        assert_eq!(std::fs::read(reservation.asset).unwrap(), b"abc");
        assert!(same_location(
            reservation.dir.parent().unwrap(),
            &data.0.join("UPDATE")
        ));
    }

    #[test]
    fn changing_repository_during_installer_reservation_refuses_the_handoff() {
        let data = Scratch::new();
        let selected = stage(&data.0, "Consilium-Windows-Setup.exe", b"installer", &build(2));
        let result = Reservation::reserve_with(&data.0, &selected, &build(2), |_| {
            std::fs::write(data.0.join("update-source.json"), r#"{"repository":"bob/app"}"#).unwrap();
            Ok(())
        });
        assert!(result.is_err());
    }

    #[test]
    fn reserved_inputs_and_backup_survive_a_new_publisher_and_private_cleanup_keeps_newer_stage() {
        for name in ["consilium.exe", "Consilium-Windows-Setup.exe"] {
            let data = Scratch::new();
            let selected = stage(&data.0, name, b"abc", &build(2));
            let reservation = Reservation::reserve(&data.0, &selected, &build(2)).unwrap();
            assert_eq!(reservation.build, build(2));
            assert_eq!(
                reservation.digest,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            );
            assert_eq!(std::fs::read(&reservation.asset).unwrap(), b"abc");
            assert_eq!(version(&reservation.dir).unwrap(), "2.0.0");
            let backup = reservation.dir.join("previous.exe");
            std::fs::write(&backup, b"previous").unwrap();
            let newer = stage(&data.0, name, b"newer", &build(3));
            assert_eq!(std::fs::read(&backup).unwrap(), b"previous");
            assert_eq!(std::fs::read(&reservation.asset).unwrap(), b"abc");
            std::fs::remove_dir_all(&reservation.dir).unwrap();
            assert_eq!(std::fs::read(newer).unwrap(), b"newer");
            assert_eq!(captured_build(&data.0, "2.0.0").unwrap(), build(3));
        }
    }

    #[test]
    fn another_source_build_with_the_same_version_is_rejected_without_downgrading_metadata() {
        let data = Scratch::new();
        let selected = stage(&data.0, "consilium.exe", b"abc", &build(3));
        let error = match Reservation::reserve(&data.0, &selected, &build(2)) {
            Err(error) => error,
            Ok(_) => panic!("another compiled build was silently selected"),
        };
        assert!(error.contains("build changed"), "{error}");
        assert_eq!(std::fs::read(selected).unwrap(), b"abc");
        assert_eq!(captured_build(&data.0, "2.0.0").unwrap(), build(3));
    }

    #[test]
    fn a_failed_reservation_keeps_private_evidence_and_never_restores_over_a_newer_publisher() {
        let data = Scratch::new();
        let selected = stage(&data.0, "consilium.exe", b"abc", &build(2));
        let mut reserved = None;
        let result = Reservation::reserve_with(&data.0, &selected, &build(2), |dir| {
            reserved = Some(dir.to_path_buf());
            stage(&data.0, "consilium.exe", b"newer", &build(3));
            std::fs::write(dir.join("consilium.exe"), b"changed private asset").unwrap();
            Ok(())
        });
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("changed reservation accepted"),
        };
        assert!(error.contains("reservation retained"), "{error}");
        assert_eq!(
            std::fs::read(reserved.unwrap().join("consilium.exe")).unwrap(),
            b"changed private asset"
        );
        assert_eq!(
            std::fs::read(super::super::staged_dir(&data.0).join("consilium.exe")).unwrap(),
            b"newer"
        );
        assert_eq!(captured_build(&data.0, "2.0.0").unwrap(), build(3));
    }

    fn ready() -> Ready {
        Ready {
            nonce: uuid::Uuid::new_v4().to_string(),
            helper_pid: 7,
            helper_started_ticks: 100,
            parent_pid: 42,
            parent_started_ticks: 200,
        }
    }

    fn write_ready(data: &Path, ready: &Ready) {
        let path = ready_path(data, &ready.nonce);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(ready).unwrap()).unwrap();
    }

    #[test]
    fn ready_requires_all_five_fields_and_the_live_helper_generation() {
        let expected = ready();
        let accepted = validate_ready(
            &serde_json::to_vec(&expected).unwrap(),
            &expected.nonce,
            7,
            42,
            200,
            |_| Ok(100),
        )
        .unwrap();
        assert_eq!(accepted, expected);
        for field in [
            "nonce",
            "helper_pid",
            "helper_started_ticks",
            "parent_pid",
            "parent_started_ticks",
        ] {
            let mut wrong = expected.clone();
            match field {
                "nonce" => wrong.nonce = uuid::Uuid::new_v4().to_string(),
                "helper_pid" => wrong.helper_pid = 8,
                "helper_started_ticks" => wrong.helper_started_ticks = 101,
                "parent_pid" => wrong.parent_pid = 43,
                "parent_started_ticks" => wrong.parent_started_ticks = 201,
                _ => unreachable!(),
            }
            assert!(
                validate_ready(
                    &serde_json::to_vec(&wrong).unwrap(),
                    &expected.nonce,
                    7,
                    42,
                    200,
                    |_| Ok(100)
                )
                .is_err(),
                "accepted wrong {field}"
            );
        }
        assert!(validate_ready(
            &serde_json::to_vec(&expected).unwrap(),
            &expected.nonce,
            7,
            42,
            200,
            |_| Err("helper exited".into())
        )
        .is_err());
    }

    #[test]
    fn unknown_fields_bom_and_oversized_control_files_are_rejected() {
        let expected = ready();
        let mut value = serde_json::to_value(&expected).unwrap();
        value["unexpected"] = true.into();
        for bytes in [
            serde_json::to_vec(&value).unwrap(),
            [
                b"\xef\xbb\xbf".as_slice(),
                serde_json::to_vec(&expected).unwrap().as_slice(),
            ]
            .concat(),
            vec![b' '; CONTROL_LIMIT as usize + 1],
        ] {
            assert!(
                validate_ready(&bytes, &expected.nonce, 7, 42, 200, |_| panic!(
                    "invalid input reached the process probe"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn arm_rechecks_readiness_and_liveness_before_writing_the_exact_ready_record() {
        let data = Scratch::new();
        let expected = ready();
        write_ready(&data.0, &expected);
        assert!(arm_with(&data.0, &expected, 42, 200, |_| Err("helper exited".into())).is_err());
        assert!(!arm_path(&data.0, &expected.nonce).exists());
        assert!(arm_with(&data.0, &expected, 42, 200, |_| Ok(101)).is_err());
        assert!(!arm_path(&data.0, &expected.nonce).exists());
        let mut changed = expected.clone();
        changed.helper_started_ticks = 101;
        write_ready(&data.0, &changed);
        assert!(arm_with(&data.0, &expected, 42, 200, |_| Ok(101)).is_err());
        assert!(!arm_path(&data.0, &expected.nonce).exists());
        write_ready(&data.0, &expected);
        arm_with(&data.0, &expected, 42, 200, |_| Ok(100)).unwrap();
        let bytes = read_bounded(&arm_path(&data.0, &expected.nonce)).unwrap();
        assert!(!bytes.starts_with(b"\xef\xbb\xbf"));
        assert_eq!(serde_json::from_slice::<Ready>(&bytes).unwrap(), expected);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes)
                .unwrap()
                .as_object()
                .unwrap()
                .len(),
            5
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_live_helper_probe_is_bound_to_the_current_kernel_process() {
        let pid = std::process::id();
        assert_eq!(
            live_helper_generation(pid).unwrap(),
            crate::restart::windows::started_ticks(pid).unwrap()
        );
    }
}
