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
    let missing = Command::new(path.with_extension("missing"));
    assert!(lease
        .spawn(missing, &CancellationToken::new())
        .await
        .is_err());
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

// Model an already running program from a previous app, separately from
// the new Windows job guard that would close it with the lease.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn previous_launch(lease: &Lease, owner: u32) -> Child {
    let mut receipt = Receipt {
        owner,
        nonce: uuid::Uuid::new_v4().to_string(),
        pid: None,
        generation: None,
    };
    let child = sleeper()
        .env(MARKER, lease.marker(&receipt))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid = child.id().unwrap();
    receipt.pid = Some(pid);
    receipt.generation = generation(pid).unwrap();
    lease.write(&receipt).unwrap();
    child
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[tokio::test]
async fn an_active_owner_is_not_reaped_even_if_the_lock_is_missing() {
    let (folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    let mut child = previous_launch(&lease, std::process::id());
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
    let mut child = previous_launch(&lease, owner);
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
    let mut command = sleeper();
    command.process_group(0);
    let mut leader = lease
        .spawn(command, &CancellationToken::new())
        .await
        .unwrap();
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
    let mut child = lease
        .spawn(sleeper(), &CancellationToken::new())
        .await
        .unwrap();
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

#[cfg(unix)]
#[test]
fn only_a_confirmed_missing_group_allows_a_retry() {
    let error = |code| Err(std::io::Error::from_raw_os_error(code));
    let mut probes = [
        Ok(()),
        error(libc::EPERM),
        error(libc::EINTR),
        error(libc::ESRCH),
    ]
    .into_iter();
    let mut pauses = 0;
    wait_for_group_exit(
        || probes.next().unwrap(),
        || {
            pauses += 1;
            true
        },
    )
    .unwrap();
    assert_eq!(pauses, 3);
    assert!(probes.next().is_none());

    for code in [libc::EPERM, libc::EINTR] {
        let mut pauses = 0;
        let result = wait_for_group_exit(
            || error(code),
            || {
                pauses += 1;
                pauses < 3
            },
        );
        assert_eq!(result.unwrap_err(), UNCERTAIN);
        assert_eq!(pauses, 3);
    }
    assert!(wait_for_group_exit(
        || error(libc::EINVAL),
        || panic!("unexpected probe error must stop")
    )
    .is_err());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_transient_group_can_exit_on_the_runtime_thread_during_an_offloaded_retry() {
    use std::future::{poll_fn, Future};
    use std::task::Poll;

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap()
        .block_on(async {
            let (_folder, path) = fixture();
            let lease = Lease::take(&path).unwrap().unwrap();
            let cancel = CancellationToken::new();
            let mut command = sleeper();
            command.process_group(0);
            let mut leader = lease.spawn(command, &cancel).await.unwrap();
            let group = i32::try_from(leader.id().unwrap()).unwrap();
            let mut helper = sleeper()
                .process_group(group)
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            leader.kill().await.unwrap();
            // Occupy the sole blocking thread so retry must yield to the runtime.
            // This tests the handoff without racing a scheduler against the grace period.
            let (ready, busy) = tokio::sync::oneshot::channel();
            let (release, gate) = std::sync::mpsc::channel();
            let blocker = tokio::task::spawn_blocking(move || {
                ready.send(()).unwrap();
                gate.recv_timeout(std::time::Duration::from_secs(20))
            });
            busy.await.unwrap();
            let original = lease.read().unwrap().unwrap();
            let mut retry = std::pin::pin!(lease.spawn(sleeper(), &cancel));
            poll_fn(|cx| {
                assert!(retry.as_mut().poll(cx).is_pending());
                Poll::Ready(())
            })
            .await;
            assert!(helper.try_wait().unwrap().is_none());
            assert_eq!(lease.read().unwrap().as_ref(), Some(&original));
            helper.kill().await.unwrap();
            release.send(()).unwrap();
            blocker.await.unwrap().unwrap();
            let mut next = retry.await.unwrap();
            assert_eq!(lease.read().unwrap().unwrap().pid, next.id());
            next.kill().await.unwrap();
            lease.recover().unwrap();
        });
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[tokio::test]
async fn a_cancelled_worker_does_not_launch_late_from_the_blocking_queue() {
    let (_folder, path) = fixture();
    let lease = Lease::take(&path).unwrap().unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let failed = lease.spawn(sleeper(), &cancel).await;
    assert!(matches!(failed, Err(message) if message == "stopped"));
    assert!(lease.read().unwrap().is_none());
}

#[cfg(windows)]
#[tokio::test]
async fn a_windows_wrapper_cannot_start_before_private_job_assignment_and_resume() {
    let (folder, _) = fixture();
    let marker = folder.0.join("started");
    let mut command = Command::new("cmd.exe");
    command
        .current_dir(&folder.0)
        .args([
            "/D",
            "/Q",
            "/C",
            "echo started>started & set /p consilium_worker_fixture=",
        ])
        .stdin(std::process::Stdio::piped());
    let job = crate::windows_job::Job::prepare_worker(&mut command).unwrap();
    let mut child = command.spawn().unwrap();
    assert!(
        job.resume_worker(&child).is_err(),
        "an unassigned child must not run"
    );
    job.assign_worker(&child).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(
        !marker.exists(),
        "the wrapper ran before we released its primary thread"
    );
    job.resume_worker(&child).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !marker.exists() {
            assert!(child.try_wait().unwrap().is_none());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(job);
    tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
}
