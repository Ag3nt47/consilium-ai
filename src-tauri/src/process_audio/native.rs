use super::core::Context;

#[cfg(not(windows))]
pub fn capture(_: &mut Context) -> Result<(), String> {
    Err("App-process audio visualization is not supported on this platform".into())
}
#[cfg(windows)]
mod windows {
    use super::Context;
    use std::ffi::c_void;
    unsafe extern "C" {
        fn consilium_capture_own_audio(
            pid: u32,
            ready: extern "C" fn(*mut c_void),
            packet: extern "C" fn(*const i16, u32, u32, *mut c_void),
            stopped: extern "C" fn(*mut c_void) -> i32,
            context: *mut c_void,
            stage: *mut u32,
        ) -> i32;
    }
    fn guarded(context: *mut c_void, work: impl FnOnce(&mut Context)) {
        // SAFETY: native capture calls synchronously, on this worker, only before its return.
        let context = unsafe { &mut *context.cast::<Context>() };
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(context))).is_err() {
            context.callback_failed();
        }
    }
    extern "C" fn ready(context: *mut c_void) {
        guarded(context, Context::activated);
    }
    extern "C" fn packet(data: *const i16, frames: u32, flags: u32, context: *mut c_void) {
        guarded(context, |context| {
            if frames == 0 {
                context.tick();
                return;
            }
            if frames > 262_144 {
                context.callback_failed();
                return;
            }
            let silent = flags & 2 != 0;
            let samples = if silent {
                None
            } else {
                if data.is_null() {
                    context.callback_failed();
                    return;
                }
                // SAFETY: the helper borrows exactly frames stereo i16 samples from WASAPI
                // and retains its buffer until this synchronous callback returns.
                Some(unsafe { std::slice::from_raw_parts(data, frames as usize * 2) })
            };
            context.packet(samples, frames as usize, flags & 1 != 0);
        });
    }
    extern "C" fn stopped(context: *mut c_void) -> i32 {
        // SAFETY: the helper never stores or calls this pointer after capture returns.
        i32::from(unsafe { &*context.cast::<Context>() }.cancelled())
    }
    pub fn capture(context: &mut Context) -> Result<(), String> {
        let mut stage = 0;
        // SAFETY: context outlives all synchronous callbacks; async COM completion has no
        // Rust context pointer. The native helper independently enforces self PID only.
        let status = unsafe {
            consilium_capture_own_audio(
                std::process::id(),
                ready,
                packet,
                stopped,
                (context as *mut Context).cast(),
                &mut stage,
            )
        };
        if status >= 0 {
            return Ok(());
        }
        let code = status as u32;
        let unsupported = matches!(code, 0x80004001 | 0x80004002 | 0x80070032)
            || (matches!(stage, 4 | 6) && code == 0x80070057);
        if unsupported {
            Err(format!(
                "This Windows system does not support app-process loopback capture (0x{code:08X})"
            ))
        } else {
            Err(format!(
                "App-process audio capture failed at stage {stage} (0x{code:08X})"
            ))
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        extern "C" fn never_ready(context: *mut c_void) {
            // SAFETY: this fixture passes a live u32 counter for a synchronous rejected call.
            unsafe {
                *context.cast::<u32>() += 1;
            }
        }
        extern "C" fn never_packet(_: *const i16, _: u32, _: u32, context: *mut c_void) {
            never_ready(context);
        }
        extern "C" fn cancel_immediately(context: *mut c_void) -> i32 {
            never_ready(context);
            1
        }
        #[test]
        fn native_boundary_rejects_other_pids_before_any_capture() {
            let mut callbacks = 0_u32;
            let mut stage = 0;
            // SAFETY: valid callbacks/counter; even a guard regression is immediately
            // cancelled before activation, so this test never captures another process.
            let status = unsafe {
                consilium_capture_own_audio(
                    std::process::id().wrapping_add(4),
                    never_ready,
                    never_packet,
                    cancel_immediately,
                    (&mut callbacks as *mut u32).cast(),
                    &mut stage,
                )
            };
            assert_eq!(status as u32, 0x80070057);
            assert_eq!(stage, 1);
            assert_eq!(callbacks, 0);
        }
    }
}
#[cfg(windows)]
pub use windows::capture;
