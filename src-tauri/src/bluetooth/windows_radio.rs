//! Public Windows.Devices.Radios radio control. The native Bluetooth opt-in
//! authorizes enable-only recovery, subject to Windows radio access and hardware policy.
use super::RadioAuthorization;
use std::{
    future::Future,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
type AccessResult = Result<(), String>;
static ACCESS: Mutex<Option<(u64, AccessResult)>> = Mutex::new(None);

pub(super) fn initialize(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

fn manual(detail: impl std::fmt::Display) -> String {
    format!("{detail}. Enable Bluetooth in Windows Settings → Bluetooth & devices.")
}

fn cancelled() -> String {
    "Automatic Bluetooth recovery was cancelled.".into()
}

async fn bounded<T>(
    authorized: &RadioAuthorization,
    timeout: Duration,
    operation: &str,
    work: impl Future<Output = windows_core::Result<T>>,
    cancel_native: impl FnOnce(),
) -> Result<T, String> {
    tokio::select! {
        biased;
        _ = authorized.cancelled() => {
            cancel_native();
            Err(cancelled())
        },
        result = tokio::time::timeout(timeout, work) => match result {
            Ok(result) => result.map_err(|error| manual(format!("{operation}: {error}"))),
            Err(_) => {
                cancel_native();
                Err(manual(format!("{operation} timed out")))
            }
        }
    }
}

/// Call the permission API from the UI dispatch context where Windows can display
/// consent if required. Never block the main thread waiting for the WinRT operation.
async fn request_access(authorized: &RadioAuthorization) -> AccessResult {
    let app = APP
        .get()
        .ok_or_else(|| manual("Windows radio dispatcher is unavailable"))?;
    let (sender, receiver) = oneshot::channel();
    let dispatch = CancellationToken::new();
    let _cancel_dispatch = dispatch.clone().drop_guard();
    let permission = authorized.clone();
    app.run_on_main_thread(move || {
        if dispatch.is_cancelled() || permission.is_cancelled() {
            return;
        }
        if let Err(Ok(operation)) = sender.send(Radio::RequestAccessAsync()) {
            let _ = operation.Cancel();
        }
    })
    .map_err(|error| manual(format!("Request Windows Bluetooth access: {error}")))?;
    let operation = tokio::select! {
        biased;
        _ = authorized.cancelled() => return Err(cancelled()),
        result = tokio::time::timeout(Duration::from_secs(3), receiver) => {
            result.map_err(|_| manual("Windows radio permission dispatch timed out"))?
                .map_err(|_| manual("Windows radio permission dispatch was interrupted"))?
                .map_err(|error| manual(format!("Windows radio permission: {error}")))?
        }
    };
    let cancel = operation.clone();
    let access = bounded(
        authorized,
        Duration::from_secs(15),
        "Windows radio permission",
        async { operation.await },
        || {
            let _ = cancel.Cancel();
        },
    )
    .await?;
    access_result(access)
}

fn access_result(access: RadioAccessStatus) -> AccessResult {
    if access == RadioAccessStatus::Allowed {
        Ok(())
    } else {
        Err(manual(format!("Windows did not allow Bluetooth radio control ({access:?}); use the Consilium Bluetooth toggle to retry after granting permission")))
    }
}

async fn permission(authorized: &RadioAuthorization, epoch: u64) -> AccessResult {
    if let Some(saved) = ACCESS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .filter(|(id, _)| *id == epoch)
        .map(|(_, outcome)| outcome.clone())
    {
        return saved;
    }
    let result = request_access(authorized).await;
    if !authorized.is_cancelled() {
        // A rejected/missing permission must not cause a system consent prompt every 30 seconds.
        // A new explicit Consilium Bluetooth opt-in generation is eligible to retry.
        *ACCESS.lock().unwrap_or_else(|p| p.into_inner()) = Some((epoch, result.clone()));
    }
    result
}

fn choose_radio(states: &[RadioState]) -> Result<Option<usize>, String> {
    if states.contains(&RadioState::On) {
        return Ok(None);
    }
    states.iter().position(|state| *state == RadioState::Off).map(Some)
        .ok_or_else(|| manual("No software-disabled Bluetooth radio is available; the adapter may be missing or hardware-blocked"))
}

pub(super) async fn recover_radio_power(
    authorized: RadioAuthorization,
    epoch: u64,
) -> Result<bool, String> {
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    let operation = Radio::GetRadiosAsync().map_err(manual)?;
    let cancel = operation.clone();
    // The WinRT collection is apartment-bound; copy out the agile Radio handles before
    // awaiting consent or power operations on the async runtime.
    let (radios, states) = {
        let all = bounded(
            &authorized,
            Duration::from_secs(5),
            "Enumerate Windows radio devices",
            async { operation.await },
            || {
                let _ = cancel.Cancel();
            },
        )
        .await?;
        let mut radios = Vec::new();
        let mut states = Vec::new();
        let count = all.Size().map_err(manual)?;
        if count > 64 {
            return Err(manual("Windows reported an invalid radio count"));
        }
        for index in 0..count {
            let radio = all.GetAt(index).map_err(manual)?;
            if radio.Kind().map_err(manual)? == RadioKind::Bluetooth {
                states.push(radio.State().map_err(manual)?);
                radios.push(radio);
            }
        }
        (radios, states)
    };
    let Some(index) = choose_radio(&states)? else {
        return Ok(false);
    };
    let radio = &radios[index];
    permission(&authorized, epoch).await?;
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    // Re-check because the user or system may have changed the radio while consent was pending.
    match radio.State().map_err(manual)? {
        RadioState::On => return Ok(false),
        RadioState::Off => {}
        _ => {
            return Err(manual(
                "The selected Windows Bluetooth adapter is no longer recoverable",
            ))
        }
    }
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    let operation = radio.SetStateAsync(RadioState::On).map_err(manual)?;
    let cancel = operation.clone();
    let access = bounded(
        &authorized,
        Duration::from_secs(5),
        "Enable Windows Bluetooth",
        async { operation.await },
        || {
            let _ = cancel.Cancel();
        },
    )
    .await?;
    if let Err(error) = access_result(access) {
        if !authorized.is_cancelled() {
            *ACCESS.lock().unwrap_or_else(|p| p.into_inner()) = Some((epoch, Err(error.clone())));
        }
        return Err(error);
    }
    for _ in 0..8 {
        tokio::select! {
            biased;
            _ = authorized.cancelled() => return Err(cancelled()),
            _ = tokio::time::sleep(Duration::from_millis(250)) => {},
        }
        if authorized.is_cancelled() {
            return Err(cancelled());
        }
        if radio.State().map_err(manual)? == RadioState::On {
            return Ok(true);
        }
    }
    Err(manual("Automatic Bluetooth power-on did not verify"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_off_bluetooth_radio_requires_enable() {
        assert_eq!(choose_radio(&[RadioState::On, RadioState::Off]), Ok(None));
        assert_eq!(
            choose_radio(&[RadioState::Disabled, RadioState::Off]),
            Ok(Some(1))
        );
        assert!(choose_radio(&[RadioState::Disabled]).is_err());
        assert!(choose_radio(&[]).is_err());
        assert!(access_result(RadioAccessStatus::Allowed).is_ok());
        assert!(access_result(RadioAccessStatus::DeniedByUser).is_err());
        assert!(access_result(RadioAccessStatus::DeniedBySystem).is_err());
    }

    #[test]
    fn radio_worker_future_is_send() {
        fn require_send(_: impl Send) {}
        let authorization = RadioAuthorization {
            link: CancellationToken::new(),
            opt_in: CancellationToken::new(),
        };
        // Construct and drop the future; no OS enumeration or power action runs.
        require_send(recover_radio_power(authorization, 1));
    }

    #[tokio::test]
    async fn revoked_link_or_native_opt_in_prevents_the_os_operation() {
        for cancel_link in [true, false] {
            let link = CancellationToken::new();
            let opt_in = CancellationToken::new();
            let auth = RadioAuthorization {
                link: link.clone(),
                opt_in: opt_in.clone(),
            };
            if cancel_link {
                link.cancel();
            } else {
                opt_in.cancel();
            }
            let cancelled_native = std::cell::Cell::new(false);
            let result = bounded(
                &auth,
                Duration::from_secs(1),
                "fixture",
                async {
                    panic!("native operation must not run");
                    #[allow(unreachable_code)]
                    Ok::<_, windows_core::Error>(())
                },
                || cancelled_native.set(true),
            )
            .await;
            assert!(result.is_err());
            assert!(cancelled_native.get());
        }
    }
}
