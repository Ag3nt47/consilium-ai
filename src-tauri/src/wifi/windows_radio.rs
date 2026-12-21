//! Windows WLAN API power recovery. Interface/PHY state and setters are native Win32
//! calls, so the localized netsh signal probe is never used to decide radio power.
use std::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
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

struct Buffer(*mut c_void);

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: only non-null WLAN API allocations are wrapped.
        unsafe {
            WlanFreeMemory(self.0);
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
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
        // SAFETY: handle remains valid; successful output is allocated by the WLAN service.
        result(
            unsafe { WlanEnumInterfaces(self.0, ptr::null(), &mut list) },
            "Enumerate Wi-Fi interfaces",
        )?;
        if list.is_null() {
            return Err("Windows WLAN service returned no interface list.".into());
        }
        let _buffer = Buffer(list.cast());
        // SAFETY: the API returns a contiguous list with a documented item count and
        // variable-length InterfaceInfo tail. Bound enumeration before reading that tail.
        let count = unsafe { (*list).dwNumberOfItems } as usize;
        if count > 64 {
            return Err("Windows reported an invalid Wi-Fi interface count.".into());
        }
        let mut interfaces = Vec::with_capacity(count);
        let first = unsafe { ptr::addr_of!((*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>() };
        for index in 0..count {
            interfaces.push(unsafe { (*first.add(index)).InterfaceGuid });
        }
        Ok(interfaces)
    }

    fn states(&self, interface: &GUID) -> Result<Vec<WLAN_PHY_RADIO_STATE>, String> {
        let mut data = ptr::null_mut();
        let mut size = 0;
        // SAFETY: the returned WLAN_RADIO_STATE buffer is released through WlanFreeMemory.
        result(
            unsafe {
                WlanQueryInterface(
                    self.0,
                    interface,
                    wlan_intf_opcode_radio_state,
                    ptr::null(),
                    &mut size,
                    &mut data,
                    ptr::null_mut(),
                )
            },
            "Read Wi-Fi radio power",
        )?;
        if data.is_null() {
            return Err("Windows returned no Wi-Fi radio state.".into());
        }
        let _buffer = Buffer(data);
        let prefix = offset_of!(WLAN_RADIO_STATE, PhyRadioState);
        if (size as usize) < prefix {
            return Err("Windows returned a short radio state.".into());
        }
        let state = data.cast::<WLAN_RADIO_STATE>();
        // SAFETY: the prefix has been checked and the API guarantees properly aligned storage.
        let count = unsafe { (*state).dwNumberOfPhys } as usize;
        if count > 64 || (size as usize) < prefix + count * size_of::<WLAN_PHY_RADIO_STATE>() {
            return Err("Windows returned an invalid Wi-Fi PHY count.".into());
        }
        let first = unsafe { ptr::addr_of!((*state).PhyRadioState).cast::<WLAN_PHY_RADIO_STATE>() };
        // SAFETY: the validated byte length and bounded count cover these PHY entries.
        Ok(unsafe { std::slice::from_raw_parts(first, count) }.to_vec())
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
