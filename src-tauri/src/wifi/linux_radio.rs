//! NetworkManager's radio API, exposed by nmcli. No network selection or privilege
//! escalation: a hard killswitch, unavailable manager or denied operation remains visible.
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    On,
    SoftOff,
    HardwareBlocked,
    Missing,
}

fn parse_state(text: &str) -> Result<State, String> {
    match text.trim() {
        "enabled:enabled" => Ok(State::On),
        "enabled:disabled" => Ok(State::SoftOff),
        value if value.starts_with("missing:") => Ok(State::Missing),
        value if value.starts_with("disabled:") => Ok(State::HardwareBlocked),
        _ => Err(
            "Wi-Fi radio state is unavailable. Check NetworkManager or system Wi-Fi settings."
                .into(),
        ),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn recover(authorized: &CancellationToken) -> Result<bool, String> {
    let command =
        |args: &[&str]| super::run_tool("nmcli", args, Duration::from_secs(3), Some(authorized));
    recover_with(authorized, command, std::thread::sleep)
}

fn recover_with(
    authorized: &CancellationToken,
    mut command: impl FnMut(&[&str]) -> Option<String>,
    pause: impl Fn(Duration),
) -> Result<bool, String> {
    const QUERY: &[&str] = &["--terse", "--fields", "WIFI-HW,WIFI", "radio"];
    let cancelled = || "Automatic Wi-Fi recovery was cancelled.".to_string();
    let unavailable = || {
        "NetworkManager radio state is unavailable. Enable Wi-Fi in system settings.".to_string()
    };
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    match parse_state(&command(QUERY).ok_or_else(unavailable)?)? {
        State::On => return Ok(false),
        State::HardwareBlocked => return Err(
            "Wi-Fi is blocked by a hardware switch or system policy. Enable it in system settings."
                .into(),
        ),
        State::Missing => return Err("NetworkManager did not find a Wi-Fi radio.".into()),
        State::SoftOff => {}
    }
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    if command(&["--wait", "3", "radio", "wifi", "on"]).is_none() {
        return Err(
            "NetworkManager could not enable Wi-Fi. Check permissions and system Wi-Fi settings."
                .into(),
        );
    }
    for _ in 0..8 {
        if authorized.is_cancelled() {
            return Err(cancelled());
        }
        pause(Duration::from_millis(250));
        if authorized.is_cancelled() {
            return Err(cancelled());
        }
        if command(QUERY).as_deref().map(parse_state).transpose()? == Some(State::On) {
            return Ok(true);
        }
    }
    Err("Wi-Fi power-on did not verify. Enable Wi-Fi in system settings.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn only_soft_disabled_hardware_available_wifi_is_enabled_and_read_back() {
        for (initial, expected) in [
            ("enabled:enabled", Ok(false)),
            ("disabled:disabled", Err(())),
            ("missing:disabled", Err(())),
            ("unknown", Err(())),
        ] {
            let mut calls = Vec::new();
            let result = recover_with(
                &CancellationToken::new(),
                |args| {
                    calls.push(args.join(" "));
                    Some(initial.into())
                },
                |_| {},
            );
            assert_eq!(result.map_err(|_| ()), expected);
            assert_eq!(calls.len(), 1, "no radio change for {initial}");
        }
        let mut replies = VecDeque::from([
            "enabled:disabled",
            "",
            "enabled:disabled",
            "enabled:enabled",
        ]);
        let mut calls = Vec::new();
        assert_eq!(
            recover_with(
                &CancellationToken::new(),
                |args| {
                    calls.push(args.join(" "));
                    replies.pop_front().map(str::to_owned)
                },
                |_| {}
            ),
            Ok(true)
        );
        assert_eq!(
            calls
                .iter()
                .filter(|call| call.ends_with("radio wifi on"))
                .count(),
            1
        );
        assert_eq!(calls.len(), 4);
    }

    #[test]
    fn cancellation_before_power_on_never_invokes_setter() {
        let token = CancellationToken::new();
        let mut calls = 0;
        let result = recover_with(
            &token,
            |_| {
                calls += 1;
                token.cancel();
                Some("enabled:disabled".into())
            },
            |_| {},
        );
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn denied_or_unverified_setter_never_reports_success() {
        let mut calls = 0;
        let result = recover_with(
            &CancellationToken::new(),
            |args| {
                calls += 1;
                (!args.contains(&"on")).then(|| "enabled:disabled".into())
            },
            |_| {},
        );
        assert!(result.is_err());
        assert_eq!(calls, 2);
        assert!(recover_with(
            &CancellationToken::new(),
            |_| Some("enabled:disabled".into()),
            |_| {}
        )
        .is_err());
    }
}
