//! Device-local capacity only. A missing reading must never turn shared RAM or
//! the size of a PCI address window into additional model memory.

/// Keep the existing multi-card NVIDIA budget. No evidence here establishes
/// that a model can be split across vendors, aliases, or multiple DRM nodes.
pub(super) fn budget_mb(nvidia: u64, native: u64) -> u64 {
    let best = nvidia.max(native);
    if best >= super::SMALLEST_CARD_MB { best } else { 0 }
}

#[cfg(target_os = "linux")]
pub(super) fn native_mb() -> u64 {
    drm_memory_mb(std::path::Path::new("/sys/class/drm"))
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn native_mb() -> u64 {
    0
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn drm_memory_mb(drm: &std::path::Path) -> u64 {
    // Read only driver counters in bytes. Some Intel drivers expose no such
    // attribute. Never infer memory from a model name, aperture or usage gauge.
    fn counter(path: &std::path::Path) -> Option<u64> {
        let bytes = std::fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()?;
        (bytes > 0 && bytes != u64::MAX).then_some(bytes / (1024 * 1024))
    }

    let Ok(nodes) = std::fs::read_dir(drm) else { return 0 };
    nodes.flatten().filter_map(|entry| {
        // Only primary DRM cards. Connectors and render nodes duplicate them.
        let name = entry.file_name();
        let number = name.to_str()?.strip_prefix("card")?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) { return None; }
        let card = entry.path();
        let device = card.join("device");
        let reported = counter(&device.join("mem_info_vram_total"));
        let vendor = std::fs::read_to_string(device.join("vendor")).unwrap_or_default();
        if !vendor.trim().eq_ignore_ascii_case("0x8086") { return reported; }
        // Prefer the full local memory count. If only tile counters exist,
        // take a single reported region conservatively, never sum aliases.
        reported.or_else(|| counter(&card.join("lmem_total_bytes")))
            .or_else(|| counter(&device.join("lmem_total_bytes")))
            .or_else(|| counter(&device.join("tile0/vram0/total_bytes")))
            .or_else(|| counter(&device.join("tile0/physical_vram_size_bytes")))
    }).max().unwrap_or(0)
}

/// DXGI_ADAPTER_DESC1::Flags is zero for an ordinary local hardware adapter.
/// Never include DedicatedSystemMemory, SharedSystemMemory or a second reading
/// of NVIDIA memory, even if the vendor appears in more than one descriptor.
#[cfg(any(windows, test))]
fn adapter_mb(vendor: u32, flags: u32, dedicated: u64) -> u64 {
    if flags != 0 || !matches!(vendor, 0x1002 | 0x8086) || dedicated == u64::MAX {
        return 0;
    }
    dedicated / (1024 * 1024)
}

#[cfg(windows)]
pub(super) fn native_mb() -> u64 {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    // SAFETY: The typed DXGI bindings own each interface and its output
    // storage. Enumerate synchronously on this thread, outside DllMain.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return 0 };
        let mut best = 0;
        for index in 0..64 {
            let Ok(adapter) = factory.EnumAdapters1(index) else { break };
            let Ok(desc) = adapter.GetDesc1() else { continue };
            best = best.max(adapter_mb(desc.VendorId, desc.Flags, desc.DedicatedVideoMemory as u64));
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dedicated_local_amd_and_intel_adapters_extend_the_budget() {
        let bytes = 16_u64 * 1024 * 1024 * 1024;
        for vendor in [0x1002, 0x8086] {
            assert_eq!(adapter_mb(vendor, 0, bytes), 16_384);
            assert_eq!(adapter_mb(vendor, 0, 0), 0);
            assert_eq!(adapter_mb(vendor, 0, u64::MAX), 0);
            assert_eq!(adapter_mb(vendor, 1, bytes), 0, "remote");
            assert_eq!(adapter_mb(vendor, 2, bytes), 0, "software");
        }
        assert_eq!(adapter_mb(0x10de, 0, bytes), 0, "NVIDIA is measured separately");
        assert_eq!(adapter_mb(0x1414, 0, bytes), 0);
        assert_eq!(budget_mb(24_576, 16_384), 24_576);
        assert_eq!(budget_mb(8_192, 16_384), 16_384);
        assert_eq!(budget_mb(8_192, 8_192), 8_192);
        assert_eq!(budget_mb(0, 2_048), 0);
    }

    #[test]
    fn intel_drm_counters_require_the_right_card_and_explicit_local_bytes() {
        let drm = std::env::temp_dir().join(format!("consilium-intel-{}", uuid::Uuid::new_v4()));
        let write = |path: &str, text: &str| {
            let file = drm.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        for name in ["card", "card4-eDP-1", "renderD128", "card0oops"] {
            write(&format!("{name}/device/vendor"), "0x8086");
            write(&format!("{name}/lmem_total_bytes"), "68719476736");
        }
        write("card0/device/vendor", "0x8086\n");
        write("card0/device/resource", "68719476736");
        write("card0/device/mem_info_gtt_total", "68719476736");
        write("card1/device/vendor", "0x1002");
        write("card1/lmem_total_bytes", "68719476736");
        write("card0/lmem_total_bytes", "16 GiB");
        assert_eq!(drm_memory_mb(&drm), 0);
        write("card0/lmem_total_bytes", "8589934592\n");
        assert_eq!(drm_memory_mb(&drm), 8192);
        write("card12/device/vendor", "0x8086");
        write("card12/device/tile0/physical_vram_size_bytes", "12884901888");
        assert_eq!(drm_memory_mb(&drm), 12_288);
        write("card12/device/tile0/vram0/total_bytes", "12884901888");
        write("card1/device/mem_info_vram_total", "8589934592");
        assert_eq!(drm_memory_mb(&drm), 12_288, "never sum aliases or mixed cards");
        write("card12/device/lmem_total_bytes", "17179869184");
        assert_eq!(drm_memory_mb(&drm), 16_384);
        let _ = std::fs::remove_dir_all(drm);
    }
}
