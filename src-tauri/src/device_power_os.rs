//! Asks the operating system about the power supply where that is a call or a program of its own.
//! Linux says it in files, which `device_power` reads by itself.

use crate::device_power::Supply;

/// Windows' own answer. None when it does not know.
#[cfg(windows)]
pub fn supply() -> Option<Supply> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: the structure is plain numbers, and Windows only writes into it.
    let status = unsafe {
        let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut status) == 0 {
            return None;
        }
        status
    };
    Some(from_windows(status.ACLineStatus, status.BatteryFlag, status.BatteryLifePercent, status.SystemStatusFlag))
}

#[cfg(not(windows))]
pub fn supply() -> Option<Supply> {
    None
}

/// `SYSTEM_POWER_STATUS`: 255 means not known in each of the first three.
#[cfg(any(windows, test))]
fn from_windows(line: u8, battery: u8, percent: u8, saver: u8) -> Supply {
    let has = (battery != 255).then_some(battery & 128 == 0);
    Supply {
        battery: has,
        percent: (has == Some(true) && percent <= 100).then_some(percent),
        on_battery: match line { 0 => Some(true), 1 => Some(false), _ => None },
        saver: Some(saver == 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_says_it_in_numbers() {
        assert_eq!(from_windows(0, 1, 63, 1), Supply { battery: Some(true), percent: Some(63), on_battery: Some(true), saver: Some(true) });
        assert_eq!(from_windows(1, 128, 255, 0), Supply { battery: Some(false), percent: None, on_battery: Some(false), saver: Some(false) });
        assert_eq!(from_windows(255, 255, 255, 0), Supply { battery: None, percent: None, on_battery: None, saver: Some(false) });
    }
}
