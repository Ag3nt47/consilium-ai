use super::*;

fn fixture() -> (crate::test_support::Folder, PathBuf) {
    let folder = crate::test_support::temp("worker-launch");
    let jobs = folder.0.join(super::super::FOLDER);
    fs::create_dir(&jobs).unwrap();
    let path = jobs.join(format!("{}.json", uuid::Uuid::new_v4()));
    (folder, path)
}

#[tokio::test]
async fn a_live_job_owns_the_lock_and_only_its_scoped_turn_tracks_processes() {
    let (_folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    assert!(Lease::take(&path).unwrap().is_none());
    assert!(current().is_none());
    lease
        .during(async {
            tokio::task::yield_now().await;
            assert!(Arc::ptr_eq(&lease, &current().unwrap()));
            assert!(tokio::spawn(async { current().is_none() }).await.unwrap());
        })
        .await;
    assert!(current().is_none());
    let mut missing = Command::new(path.with_extension("missing"));
    assert!(lease.spawn(&mut missing).is_err());
    assert!(lease.read().unwrap().is_none());
    drop(lease);
    assert!(Lease::take(&path).unwrap().is_some());
}

#[test]
fn a_corrupt_or_unfinished_launch_never_permits_another() {
    let (_folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    fs::write(&lease.path, b"{").unwrap();
    assert!(lease.recover().is_err());
    assert_eq!(fs::read(&lease.path).unwrap(), b"{");
    let pending = Receipt {
        owner: std::process::id(),
        nonce: uuid::Uuid::new_v4().to_string(),
        pid: None,
        generation: None,
    };
    lease.write(&pending).unwrap();
    assert!(lease.recover().is_err());
    assert_eq!(lease.read().unwrap(), Some(pending));
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn sleeper() -> Command {
    #[cfg(unix)]
    let mut child = Command::new("/bin/sleep");
    #[cfg(unix)]
    child.arg("45");
    #[cfg(windows)]
    let mut child = Command::new("cmd.exe");
    #[cfg(windows)]
    child
        .args(["/D", "/Q", "/C", "set /p consilium_worker_fixture="])
        .stdin(std::process::Stdio::piped());
    child
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[tokio::test]
async fn an_active_owner_is_not_reaped_even_if_the_lock_is_missing() {
    let (folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    // Simulate a lost lock independently of the Windows job's kill-on-close behavior.
    let mut child = lease
        .launch(
            &mut sleeper(),
            Receipt {
                owner: std::process::id(),
                nonce: uuid::Uuid::new_v4().to_string(),
                pid: None,
                generation: None,
            },
        )
        .unwrap();
    drop(lease);
    super::super::recover_programs(&folder.0);
    let lease = Lease::take(&path).unwrap().unwrap();
    assert!(lease.recover().is_err());
    assert!(child.try_wait().unwrap().is_none());
    child.kill().await.unwrap();
    lease.recover().unwrap();
    assert!(lease.read().unwrap().is_none());
}

#[cfg(any(target_os = "linux", windows))]
#[tokio::test]
async fn only_the_exact_orphan_with_the_matching_launch_marker_is_stopped() {
    if !native::stop_supported() {
        return;
    }
    let (folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    // Use a real, already reaped child as the recorded prior session.
    let mut old = sleeper().kill_on_drop(true).spawn().unwrap();
    let owner = old.id().unwrap();
    old.kill().await.unwrap();
    drop(old);
    let mut child = lease
        .launch(
            &mut sleeper(),
            Receipt {
                owner,
                nonce: uuid::Uuid::new_v4().to_string(),
                pid: None,
                generation: None,
            },
        )
        .unwrap();
    let saved = lease.read().unwrap().unwrap();
    assert_eq!(saved.pid, child.id());
    assert!(saved.generation.is_some());
    // The exec handoff may finish after spawn. Simulate an already running provider.
    #[cfg(target_os = "linux")]
    {
        let pid = child.id().unwrap();
        native::wait_for_exec(pid, Path::new("/bin/sleep"));
        let expected = format!("{MARKER}={}", lease.marker(&saved));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !fs::read(format!("/proc/{pid}/environ"))
            .unwrap()
            .split(|b| *b == 0)
            .any(|entry| entry == expected.as_bytes())
        {
            assert!(
                std::time::Instant::now() < deadline,
                "fixture environment never became visible"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
    let mut wrong = lease.read().unwrap().unwrap();
    wrong.generation = Some("reused".into());
    lease.write(&wrong).unwrap();
    assert!(lease.recover().is_err());
    wrong.generation.clone_from(&saved.generation);
    wrong.nonce = uuid::Uuid::new_v4().to_string();
    lease.write(&wrong).unwrap();
    assert!(lease.recover().is_err());
    assert!(child.try_wait().unwrap().is_none());
    lease.write(&saved).unwrap();
    super::super::recover_programs(&folder.0);
    assert!(
        child.try_wait().unwrap().is_none(),
        "an active lease still protects it"
    );
    drop(lease);
    super::super::recover_programs(&folder.0);
    let status = tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(!status.success());
    assert!(!path.with_extension("program").exists());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn an_exited_wrapper_with_a_live_group_member_cannot_release_the_folder() {
    let (_folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    let mut leader = lease.spawn(sleeper().process_group(0)).unwrap();
    let group = i32::try_from(leader.id().unwrap()).unwrap();
    let mut member = sleeper()
        .process_group(group)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    leader.kill().await.unwrap();
    assert!(lease.recover().is_err());
    assert!(lease.read().unwrap().is_some());
    assert!(member.try_wait().unwrap().is_none());
    member.kill().await.unwrap();
    lease.recover().unwrap();
    assert!(lease.read().unwrap().is_none());
}

#[cfg(windows)]
#[tokio::test]
async fn a_windows_worker_is_in_a_private_job_that_closes_with_its_lease() {
    let (_folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    let mut child = lease.spawn(&mut sleeper()).unwrap();
    assert!(child.try_wait().unwrap().is_none());
    drop(lease);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "worker still running after its private job closed"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let lease = Lease::take(&path).unwrap().unwrap();
    lease.recover().unwrap();
    assert!(lease.read().unwrap().is_none());
}
