//! Windows WLAN API power recovery. Interface/PHY state and setters are native Win32
//! calls, so the localized netsh signal probe is never used to decide radio power.
use std::{
    ffi::c_void,
    mem::{offset_of, size_of, MaybeUninit},
    ptr::{self, NonNull},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::WiFi::{
    dot11_radio_state_off, dot11_radio_state_on, wlan_intf_opcode_radio_state, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, WlanSetInterface,
    WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WLAN_PHY_RADIO_STATE, WLAN_RADIO_STATE,
};

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this handle is uniquely owned and came from WlanOpenHandle.
        unsafe {
            WlanCloseHandle(self.0, ptr::null());
        }
    }
}

/// Owns a successful WLAN API allocation until its copied records have been collected.
struct Buffer<T>(NonNull<T>);

impl<T> Drop for Buffer<T> {
    fn drop(&mut self) {
        // SAFETY: these allocations are returned by WLAN API calls and freed exactly once.
        unsafe {
            WlanFreeMemory(self.0.as_ptr().cast());
        }
    }
}

fn result(code: u32, operation: &str) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!(
            "{operation}: {}. Check Windows Wi-Fi settings.",
            std::io::Error::from_raw_os_error(code as i32)
        ))
    }
}

impl Handle {
    fn open() -> Result<Self, String> {
        let mut handle = ptr::null_mut();
        let mut version = 0;
        // SAFETY: the output pointers are valid for the named WLAN API types.
        let code = unsafe { WlanOpenHandle(2, ptr::null(), &mut version, &mut handle) };
        result(code, "Open Windows WLAN service")?;
        if handle.is_null() {
            return Err("Windows WLAN service returned no handle.".into());
        }
        Ok(Self(handle))
    }

    fn interfaces(&self) -> Result<Vec<GUID>, String> {
        let mut output = MaybeUninit::<*mut WLAN_INTERFACE_INFO_LIST>::uninit();
        // SAFETY: the valid output storage receives the uniquely owned list on success.
        result(
            unsafe { WlanEnumInterfaces(self.0, ptr::null(), output.as_mut_ptr()) },
            "Enumerate Wi-Fi interfaces",
        )?;
        // SAFETY: success guarantees that the WLAN API initialized the output pointer.
        let list = Buffer(
            NonNull::new(unsafe { output.assume_init() })
                .ok_or("Windows WLAN service returned no interface list.")?,
        );
        // SAFETY: the documented first field is an initialized, aligned u32 count, even
        // for an empty variable-length list. No reference to the one-item stub is formed.
        let count = unsafe { list.0.cast::<u32>().as_ptr().read() } as usize;
        if count > 64 {
            return Err("Windows reported an invalid Wi-Fi interface count.".into());
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        // SAFETY: successful WlanEnumInterfaces returns this many records past the header;
        // the count is bounded and the allocation remains owned by list while we copy them.
        let first = unsafe {
            list.0
                .cast::<u8>()
                .as_ptr()
                .add(offset_of!(WLAN_INTERFACE_INFO_LIST, InterfaceInfo))
                .cast::<WLAN_INTERFACE_INFO>()
        };
        let records = unsafe { std::slice::from_raw_parts(first, count) };
        Ok(records.iter().map(|record| record.InterfaceGuid).collect())
    }

    fn states(&self, interface: &GUID) -> Result<Vec<WLAN_PHY_RADIO_STATE>, String> {
        let mut output = MaybeUninit::<*mut c_void>::uninit();
        let mut length = MaybeUninit::<u32>::uninit();
        // SAFETY: the supplied output storage receives the length and WLAN_RADIO_STATE
        // allocation on success; the WLAN handle and interface ID remain valid.
        result(
            unsafe {
                WlanQueryInterface(
                    self.0,
                    interface,
                    wlan_intf_opcode_radio_state,
                    ptr::null(),
                    length.as_mut_ptr(),
                    output.as_mut_ptr(),
                    ptr::null_mut(),
                )
            },
            "Read Wi-Fi radio power",
        )?;
        // SAFETY: a successful query initializes both outputs.
        let state = Buffer(
            NonNull::new(unsafe { output.assume_init() })
                .ok_or("Windows returned no Wi-Fi radio state.")?,
        );
        let size = unsafe { length.assume_init() } as usize;
        let prefix = offset_of!(WLAN_RADIO_STATE, PhyRadioState);
        if size < prefix || size < size_of::<u32>() {
            return Err("Windows returned a short radio state.".into());
        }
        // SAFETY: the size covers the aligned count at the start of WLAN_RADIO_STATE.
        // Only the first count PHY entries are defined by the API, so do not borrow the
        // full 64-entry struct or assume its unused slots are initialized.
        let count = unsafe { state.0.cast::<u32>().as_ptr().read() } as usize;
        if !valid_phy_count(size, count) {
            return Err("Windows returned an invalid Wi-Fi PHY count.".into());
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        // SAFETY: the checked byte length covers exactly these initialized PHY records.
        let first = unsafe {
            state
                .0
                .cast::<u8>()
                .as_ptr()
                .add(prefix)
                .cast::<WLAN_PHY_RADIO_STATE>()
        };
        let records = unsafe { std::slice::from_raw_parts(first, count) };
        Ok(records.to_vec())
    }

    fn enable(&self, interface: &GUID, phy: WLAN_PHY_RADIO_STATE) -> Result<(), String> {
        let requested = WLAN_PHY_RADIO_STATE {
            dwPhyIndex: phy.dwPhyIndex,
            dot11SoftwareRadioState: dot11_radio_state_on,
            // The API ignores the hardware field when setting software power.
            dot11HardwareRadioState: phy.dot11HardwareRadioState,
        };
        // SAFETY: the data type is exactly WLAN_PHY_RADIO_STATE for this opcode.
        result(
            unsafe {
                WlanSetInterface(
                    self.0,
                    interface,
                    wlan_intf_opcode_radio_state,
                    size_of::<WLAN_PHY_RADIO_STATE>() as u32,
                    ptr::addr_of!(requested).cast(),
                    ptr::null(),
                )
            },
            "Enable Windows Wi-Fi",
        )
    }
}

fn valid_phy_count(bytes: usize, count: usize) -> bool {
    count <= 64
        && bytes
            >= offset_of!(WLAN_RADIO_STATE, PhyRadioState)
                + count * size_of::<WLAN_PHY_RADIO_STATE>()
}

fn radio_on(state: &WLAN_PHY_RADIO_STATE) -> bool {
    state.dot11SoftwareRadioState == dot11_radio_state_on
        && state.dot11HardwareRadioState == dot11_radio_state_on
}

fn recoverable(state: &WLAN_PHY_RADIO_STATE) -> bool {
    state.dot11SoftwareRadioState == dot11_radio_state_off
        && state.dot11HardwareRadioState == dot11_radio_state_on
}

fn recover_with(
    authorized: &CancellationToken,
    initial: Vec<(GUID, WLAN_PHY_RADIO_STATE)>,
    mut query: impl FnMut(&GUID) -> Result<Vec<WLAN_PHY_RADIO_STATE>, String>,
    enable: impl FnOnce(&GUID, WLAN_PHY_RADIO_STATE) -> Result<(), String>,
    pause: impl Fn(Duration),
) -> Result<bool, String> {
    let cancelled = || "Automatic Wi-Fi recovery was cancelled.".to_string();
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    if initial.iter().any(|(_, state)| radio_on(state)) {
        return Ok(false);
    }
    let (interface, phy) = initial.into_iter().find(|(_, state)| recoverable(state))
        .ok_or("No software-disabled Wi-Fi radio could be enabled. Check the hardware switch and Windows Wi-Fi settings.")?;
    // Re-query immediately before mutation: a user/system state change between enumeration
    // and enable cannot be mistaken for a software-off, hardware-on radio.
    let latest = query(&interface)?
        .into_iter()
        .find(|state| state.dwPhyIndex == phy.dwPhyIndex)
        .ok_or("The selected Windows Wi-Fi radio disappeared.")?;
    if radio_on(&latest) {
        return Ok(false);
    }
    if !recoverable(&latest) {
        return Err(
            "The selected Wi-Fi radio is now unavailable. Check Windows Wi-Fi settings.".into(),
        );
    }
    if authorized.is_cancelled() {
        return Err(cancelled());
    }
    enable(&interface, latest)?;
    for _ in 0..8 {
        if authorized.is_cancelled() {
            return Err(cancelled());
        }
        pause(Duration::from_millis(250));
        if authorized.is_cancelled() {
            return Err(cancelled());
        }
        if query(&interface)?
            .iter()
            .any(|state| state.dwPhyIndex == phy.dwPhyIndex && radio_on(state))
        {
            return Ok(true);
        }
    }
    Err("Windows Wi-Fi power-on did not verify. Enable Wi-Fi in system settings.".into())
}

pub(super) fn recover(authorized: &CancellationToken) -> Result<bool, String> {
    if authorized.is_cancelled() {
        return Err("Automatic Wi-Fi recovery was cancelled.".into());
    }
    let handle = Handle::open()?;
    let mut states = Vec::new();
    for interface in handle.interfaces()? {
        if authorized.is_cancelled() {
            return Err("Automatic Wi-Fi recovery was cancelled.".into());
        }
        states.extend(
            handle
                .states(&interface)?
                .into_iter()
                .map(|state| (interface, state)),
        );
    }
    recover_with(
        authorized,
        states,
        |interface| handle.states(interface),
        |interface, state| handle.enable(interface, state),
        std::thread::sleep,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn state(software: i32, hardware: i32) -> WLAN_PHY_RADIO_STATE {
        WLAN_PHY_RADIO_STATE {
            dwPhyIndex: 2,
            dot11SoftwareRadioState: software,
            dot11HardwareRadioState: hardware,
        }
    }

    #[test]
    fn phy_output_count_must_fit_the_native_buffer() {
        let prefix = offset_of!(WLAN_RADIO_STATE, PhyRadioState);
        let entry = size_of::<WLAN_PHY_RADIO_STATE>();
        assert!(valid_phy_count(prefix, 0));
        assert!(valid_phy_count(prefix + entry, 1));
        assert!(!valid_phy_count(prefix - 1, 0));
        assert!(!valid_phy_count(prefix + entry - 1, 1));
        assert!(!valid_phy_count(usize::MAX, 65));
        assert!(!valid_phy_count(usize::MAX, usize::MAX));
    }

    #[test]
    fn only_software_off_with_hardware_on_enables_and_verifies_exact_phy() {
        let token = CancellationToken::new();
        let on = state(dot11_radio_state_on, dot11_radio_state_on);
        let off = state(dot11_radio_state_off, dot11_radio_state_on);
        let blocked = state(dot11_radio_state_off, dot11_radio_state_off);
        let guid = GUID::from_u128(1);
        let calls = Cell::new(0);
        let result = recover_with(
            &token,
            vec![(guid, off)],
            |_| {
                calls.set(calls.get() + 1);
                Ok(vec![if calls.get() < 2 { off } else { on }])
            },
            |_, requested| {
                assert!(recoverable(&requested));
                Ok(())
            },
            |_| {},
        );
        assert_eq!(result, Ok(true));
        assert_eq!(calls.get(), 2);
        assert_eq!(
            recover_with(
                &token,
                vec![(guid, on)],
                |_| panic!(),
                |_, _| panic!(),
                |_| {}
            ),
            Ok(false)
        );
        assert!(recover_with(
            &token,
            vec![(guid, blocked)],
            |_| panic!(),
            |_, _| panic!(),
            |_| {}
        )
        .is_err());
        assert!(recover_with(
            &token,
            vec![(guid, off)],
            |_| Ok(vec![blocked]),
            |_, _| panic!(),
            |_| {}
        )
        .is_err());
    }

    #[test]
    fn cancellation_and_unverified_power_never_report_success() {
        let token = CancellationToken::new();
        let guid = GUID::from_u128(1);
        let off = state(dot11_radio_state_off, dot11_radio_state_on);
        assert!(recover_with(
            &token,
            vec![(guid, off)],
            |_| {
                token.cancel();
                Ok(vec![off])
            },
            |_, _| panic!(),
            |_| {}
        )
        .is_err());
        assert!(recover_with(
            &CancellationToken::new(),
            vec![(guid, off)],
            |_| Ok(vec![off]),
            |_, _| Ok(()),
            |_| {}
        )
        .is_err());
    }
}
