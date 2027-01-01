use super::super::browser::arguments;
use super::*;
use crate::test_support::temp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn active_foreign_and_unreachable_profiles_survive_startup() {
    let folder = temp("web-agent-profiles");
    let data = folder.0.join("fresh");
    let active = Profile::create(&data).unwrap();
    assert!(Profile::abandoned(active.path.clone()).is_none());
    let stale = Profile::create(&data).unwrap().path;
    let foreign = data.join(ROOT).join(Uuid::new_v4().to_string());
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("keep"), b"private").unwrap();
    assert!(Profile::abandoned(foreign.clone()).is_none());
    assert!(Profile::abandoned(stale.clone()).is_some());
    fs::write(stale.join("DevToolsActivePort"), "9010\n/not-a-browser").unwrap();
    assert!(endpoint(&stale).is_none());
    recover_profiles(&data);
    assert!(active.still_owned().unwrap());
    assert!(stale.exists());
    assert_eq!(fs::read(foreign.join("keep")).unwrap(), b"private");
}

#[test]
fn a_new_profile_or_a_second_profile_flag_does_not_match() {
    let data = temp("web-agent-ownership");
    let profile = Profile::create(&data.0).unwrap();
    let mut args = arguments(&profile.path, &profile.session, &[], false);
    assert!(profile.matches(&args));
    args.push("--user-data-dir=somewhere-else".into());
    assert!(!profile.matches(&args));
    let path = profile.path.clone();
    let marker = path.join(MARKER);
    drop(profile);
    fs::write(marker, format!("{} {}", Uuid::new_v4(), Uuid::new_v4())).unwrap();
    assert!(Profile::abandoned(path).is_none());
}

#[test]
fn an_interrupted_cleanup_keeps_the_lease_and_retries_only_after_release() {
    let data = temp("web-agent-retired");
    let mut profile = Profile::create(&data.0).unwrap();
    let path = profile.path.clone();
    fs::write(path.join("first"), b"finished").unwrap();
    profile.mark_closed().unwrap();
    assert!(!profile.clear_children().unwrap());
    assert!(profile.still_owned().unwrap());
    fs::write(path.join("late"), b"shutdown").unwrap();
    recover_profiles(&data.0);
    assert!(path.join("late").exists());
    drop(profile);
    recover_profiles(&data.0);
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn cleanup_unlinks_but_never_follows_browser_links() {
    use std::os::unix::fs::symlink;
    let data = temp("web-agent-child-links");
    let profile = Profile::create(&data.0).unwrap();
    let target = data.0.join("private");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("keep"), b"unrelated").unwrap();
    symlink(&target, profile.path.join("SingletonSocket")).unwrap();
    let nested = profile.path.join("Default");
    fs::create_dir(&nested).unwrap();
    symlink(&target, nested.join("linked")).unwrap();
    profile.finish().unwrap();
    assert!(target.join("keep").exists());
}

#[test]
fn preflight_checks_nested_directories_before_removal() {
    let data = temp("web-agent-deep");
    let profile = Profile::create(&data.0).unwrap();
    let nested = profile.path.join("Default").join("Cache");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("keep"), b"file").unwrap();
    assert!(check_tree(&profile.path, 2).is_err());
    assert!(nested.join("keep").exists());
    check_tree(&profile.path, 3).unwrap();
}

#[cfg(unix)]
#[test]
fn moving_the_marker_does_not_transfer_ownership_to_a_replacement_directory() {
    let data = temp("web-agent-replaced");
    let profile = Profile::create(&data.0).unwrap();
    let original = data.0.join("original");
    fs::rename(&profile.path, &original).unwrap();
    fs::create_dir(&profile.path).unwrap();
    fs::rename(original.join(MARKER), profile.path.join(MARKER)).unwrap();
    let unrelated = profile.path.join("keep");
    fs::write(&unrelated, b"private").unwrap();
    assert!(!profile.still_owned().unwrap());
    assert!(profile.finish().is_err());
    assert!(unrelated.exists());
}

#[cfg(unix)]
#[test]
fn no_profile_or_root_link_is_followed() {
    use std::os::unix::fs::symlink;
    let data = temp("web-agent-redirect");
    let owned = Profile::create(&data.0).unwrap().path;
    let elsewhere = data.0.join("elsewhere");
    fs::rename(&owned, &elsewhere).unwrap();
    symlink(&elsewhere, &owned).unwrap();
    assert!(Profile::abandoned(owned).is_none());
    let other = temp("web-agent-root");
    symlink(data.0.join(ROOT), other.0.join(ROOT)).unwrap();
    assert!(Profile::create(&other.0).is_err());
    recover_profiles(&other.0);
    assert!(elsewhere.join(MARKER).exists());
}

// Exercise the actual handshake and both CDP messages without requiring a Chrome download.
#[tokio::test]
async fn only_the_abandoned_launch_can_be_closed_on_its_verified_connection() {
    // Share the browser-test turn before starting the clock. In particular, do
    // not race an installed Chromium launch while handing over the profile lock.
    let _turn = super::super::tests::TURN.lock().await;
    for correct in [false, true] {
        let data = temp("web-agent-orphan");
        let browser = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let profile = Profile::create(&data.0).unwrap();
        let path = profile.path.clone();
        let token = if correct {
            profile.session.clone()
        } else {
            Uuid::new_v4().to_string()
        };
        let flags = arguments(&path, &token, &[], false);
        let port = browser.local_addr().unwrap().port();
        let address = format!("/devtools/browser/{}", Uuid::new_v4());
        fs::write(
            path.join("DevToolsActivePort"),
            format!("{port}\n{address}"),
        )
        .unwrap();
        drop(profile); // Simulate a crash releasing the lifetime lock.
        let root = data.0.clone();
        let mut recover = tokio::task::spawn_blocking(move || recover_profiles(&root));
        // Give the real identity probe and shutdown their separate budgets.
        // Fail immediately if recovery returned without contacting this profile.
        let (mut client, _) = tokio::select! {
            result = &mut recover => {
                result.expect("profile recovery crashed");
                panic!("recovery skipped the abandoned profile (matching launch: {correct})");
            }
            result = tokio::time::timeout(VERIFY, browser.accept()) => {
                result.expect("recovery did not connect to the test browser").unwrap()
            }
        };
        let profile_path = path.clone();
        let fake = async move {
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(client.read_u8().await.unwrap());
            }
            assert!(request.starts_with(format!("GET {address} HTTP/1.1").as_bytes()));
            client
                .write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
                .await
                .unwrap();
            let mut parts = Vec::new();
            let Message::Text(check) = socket::receive(&mut client, &mut parts).await.unwrap()
            else {
                panic!()
            };
            assert_eq!(
                serde_json::from_str::<Value>(&check).unwrap()["method"],
                "Browser.getBrowserCommandLine"
            );
            let reply = json!({"id":1,"result":{"arguments": flags}});
            if correct {
                // A cold browser may still be starting when its port appears.
                tokio::time::sleep(Duration::from_millis(2200)).await;
            }
            // A control packet can arrive during the browser's first response.
            client.write_all(&[0x89, 1, b'!']).await.unwrap();
            socket::send(&mut client, &reply.to_string()).await.unwrap();
            let mut pong = [0; 7];
            client.read_exact(&mut pong).await.unwrap();
            assert_eq!(&pong[..2], &[0x8a, 0x81]);
            assert_eq!(pong[6] ^ pong[2], b'!');
            if !correct {
                assert!(socket::receive(&mut client, &mut parts).await.is_err());
                return;
            }
            let Message::Text(close) = socket::receive(&mut client, &mut parts).await.unwrap()
            else {
                panic!()
            };
            assert_eq!(
                serde_json::from_str::<Value>(&close).unwrap()["method"],
                "Browser.close"
            );
            socket::send(&mut client, r#"{"id":2,"result":{}}"#)
                .await
                .unwrap();
            drop(client);
            tokio::time::sleep(Duration::from_millis(150)).await;
            // A final write made after the browser closed its control socket.
            fs::create_dir_all(path.join("Default")).unwrap();
            fs::write(path.join("Default/Preferences"), b"last write").unwrap();
        };
        tokio::time::timeout(VERIFY + SHUTDOWN + Duration::from_secs(5), async {
            let ((), result) = tokio::join!(fake, recover);
            result.expect("profile recovery crashed");
        })
        .await
        .expect("profile verification, shutdown or final cleanup stalled");
        assert_eq!(profile_path.exists(), !correct);
    }
}

// The same installed browser used by the Web Agent tests, with no site or account.
#[test]
fn recovery_closes_a_real_browser_only_after_the_owner_exits() {
    use std::process::{Child, Command, Stdio};
    use std::thread::sleep;
    let Some(installed) = super::super::browser::find() else {
        eprintln!("skipped: no Chromium browser is installed here");
        return;
    };
    let _turn = super::super::tests::TURN.blocking_lock();
    struct Guard(Child);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let folder = temp("browser-recovery");
    let profile = Profile::create(&folder.0).unwrap();
    let path = profile.path.clone();
    let mut child = Guard(
        Command::new(installed.path)
            .args(arguments(&path, &profile.session, &[], false))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while endpoint(&path).is_none() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "browser exited before startup"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "browser failed to open its control socket"
        );
        sleep(Duration::from_millis(50));
    }
    recover_profiles(&folder.0);
    assert!(child.0.try_wait().unwrap().is_none());
    assert!(profile.still_owned().unwrap());

    // Wait for the browser to process a real command before simulating the
    // crash. A port file alone does not mean startup has finished.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let stream = tokio::time::timeout(Duration::from_secs(30), profile.verified_connection())
            .await
            .expect("browser did not answer its initial identity probe")
            .expect("browser failed its initial identity check");
        drop(stream);
    });

    // Dropping only the lease models a crash, leaving the real browser running.
    drop(profile);
    recover_profiles(&folder.0);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while child.0.try_wait().unwrap().is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "abandoned browser is still running"
        );
        sleep(Duration::from_millis(50));
    }
    assert!(!path.exists(), "the browser left its profile behind");
}
