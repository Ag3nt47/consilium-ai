//! A separate, locked receipt for each worker. A child cannot read its prompt until
//! its launch is recorded. Recovery never signals a PID or an entire process group.
use crate::process_control_native::{self as native, ProcessTarget, StopOutcome};
use crate::startup_receipt::checked_process_generation as generation;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

const MARKER: &str = "CONSILIUM_WORKER_LAUNCH";
const UNCERTAIN: &str =
    "Could not verify the previous worker's exit. Check its program before continuing.";
const LIMIT: u64 = 2048;

tokio::task_local! {
    static ACTIVE: Arc<Lease>;
}

pub(crate) fn current() -> Option<Arc<Lease>> {
    ACTIVE.try_with(Arc::clone).ok()
}

pub(crate) struct Lease {
    path: PathBuf,
    // Held for the whole job, including gaps between steps. A crash releases the OS lock.
    lock: File,
    #[cfg(windows)]
    tree: std::sync::Mutex<Option<crate::windows_job::Job>>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        #[cfg(windows)]
        drop(
            self.tree
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .take(),
        );
        // A concurrent fork may briefly inherit the descriptor before exec.
        // Release the lock explicitly instead of waiting for its last close.
        let _ = self.lock.unlock();
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    owner: u32,
    nonce: String,
    // A launch in progress is deliberately blocking until it has a verifiable identity.
    pid: Option<u32>,
    generation: Option<String>,
}

// macOS can report EPERM while the group's last member is a zombie awaiting
// reaping. Neither a live member nor a failed probe authorizes a retry. Only
// ESRCH confirms the group is gone, even after the grace period expires.
#[cfg(unix)]
fn wait_for_group_exit(
    mut probe: impl FnMut() -> std::io::Result<()>,
    mut pause: impl FnMut() -> bool,
) -> Result<(), String> {
    loop {
        match probe() {
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => return Ok(()),
            Err(e) if !matches!(e.raw_os_error(), Some(libc::EPERM | libc::EINTR)) => {
                return Err(UNCERTAIN.into());
            }
            _ => {}
        }
        if !pause() {
            return Err(UNCERTAIN.into());
        }
    }
}

impl Lease {
    pub(super) fn take(job_path: &Path) -> Result<Option<Arc<Self>>, String> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(job_path.with_extension("worker-lock"))
            .map_err(|e| format!("Could not open the worker lock: {e}"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Arc::new(Self {
                path: job_path.with_extension("program"),
                lock,
                #[cfg(windows)]
                tree: std::sync::Mutex::new(None),
            }))),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(e) => Err(format!("Could not lock the worker: {e}")),
        }
    }

    pub(super) async fn during<T>(
        self: &Arc<Self>,
        work: impl std::future::Future<Output = T>,
    ) -> T {
        ACTIVE.scope(self.clone(), work).await
    }

    fn marker(&self, receipt: &Receipt) -> String {
        format!(
            "{}:{}:{}",
            self.path.file_stem().unwrap_or_default().to_string_lossy(),
            receipt.owner,
            receipt.nonce
        )
    }

    fn read(&self) -> Result<Option<Receipt>, String> {
        let info = match fs::symlink_metadata(&self.path) {
            Ok(info) => info,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(UNCERTAIN.into()),
        };
        if !info.is_file() || info.len() > LIMIT {
            return Err(UNCERTAIN.into());
        }
        let mut bytes = Vec::new();
        File::open(&self.path)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| UNCERTAIN)?;
        if bytes.len() > LIMIT as usize {
            return Err(UNCERTAIN.into());
        }
        let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| UNCERTAIN)?;
        if receipt.owner <= 4 || uuid::Uuid::parse_str(&receipt.nonce).is_err() {
            return Err(UNCERTAIN.into());
        }
        Ok(Some(receipt))
    }

    fn write(&self, receipt: &Receipt) -> Result<(), String> {
        let bytes = serde_json::to_vec(receipt).map_err(|e| e.to_string())?;
        crate::store::write_synced_with(&self.path, &bytes, crate::store::rename_into_place)
            .map_err(|e| format!("Could not save the worker's launch: {e}"))
    }

    fn clear(&self, receipt: &Receipt) -> Result<(), String> {
        if self.read()?.as_ref() != Some(receipt) {
            return Err(UNCERTAIN.into());
        }
        fs::remove_file(&self.path)
            .map_err(|e| format!("Could not retire the worker's launch: {e}"))
    }

    /// A provider can retry inside one step. Keep recovery, receipt flushes and OS
    /// setup off the runtime thread, and retain the lease even if the waiter exits.
    pub(crate) async fn spawn(
        self: &Arc<Self>,
        mut command: Command,
        cancel: &CancellationToken,
    ) -> Result<Child, String> {
        let (lease, cancel) = (self.clone(), cancel.clone());
        tokio::task::spawn_blocking(move || lease.launch(&mut command, &cancel))
            .await
            .map_err(|e| format!("Could not start the worker: {e}"))?
    }

    fn launch(&self, command: &mut Command, cancel: &CancellationToken) -> Result<Child, String> {
        if cancel.is_cancelled() {
            return Err("stopped".into());
        }
        self.recover()?;
        let mut receipt = Receipt {
            owner: std::process::id(),
            nonce: uuid::Uuid::new_v4().to_string(),
            pid: None,
            generation: None,
        };
        #[cfg(windows)]
        let job = crate::windows_job::Job::prepare_worker(command).map_err(|e| e.to_string())?;
        self.write(&receipt)?;
        if cancel.is_cancelled() {
            self.clear(&receipt)?;
            return Err("stopped".into());
        }
        command
            .env(MARKER, self.marker(&receipt))
            .kill_on_drop(true);
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                self.clear(&receipt)?;
                return Err(format!("Could not start the worker's program: {e}"));
            }
        };
        // Windows starts suspended. Attach immediately, then record the PID even
        // on refusal. Returning early drops the owned kill-on-drop child and job.
        #[cfg(windows)]
        let assigned = job.assign_worker(&child);
        let pid = child.id().ok_or(UNCERTAIN)?;
        receipt.pid = Some(pid);
        // A PID without a birth can only confirm exit. It can never authorize a stop.
        receipt.generation = generation(pid).ok().flatten();
        self.write(&receipt)?;
        if cancel.is_cancelled() {
            return Err("stopped".into());
        }
        #[cfg(windows)]
        {
            assigned
                .and_then(|()| job.resume_worker(&child))
                .map_err(|e| format!("Could not start the worker in its private job: {e}"))?;
            *self.tree.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
        }
        Ok(child)
    }

    fn retired(&self, receipt: &Receipt) -> Result<(), String> {
        #[cfg(windows)]
        drop(self.tree.lock().unwrap_or_else(|e| e.into_inner()).take());
        #[cfg(unix)]
        {
            // The provider leads a private process group. Never signal descendants
            // by number. A surviving wrapper child must prevent an overlapping edit.
            let group = i32::try_from(receipt.pid.ok_or(UNCERTAIN)?).map_err(|_| UNCERTAIN)?;
            // Reparented children and short-lived helpers can take a moment to leave.
            let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
            let probe = || {
                // SAFETY: signal zero only probes the positive process group ID.
                if unsafe { libc::killpg(group, 0) } == 0 {
                    Ok(())
                } else {
                    Err(std::io::Error::last_os_error())
                }
            };
            wait_for_group_exit(probe, || {
                if std::time::Instant::now() >= until {
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                true
            })?;
        }
        self.clear(receipt)
    }

    pub(super) fn recover(&self) -> Result<(), String> {
        let Some(receipt) = self.read()? else {
            return Ok(());
        };
        let pid = receipt
            .pid
            .filter(|pid| *pid > 4 && *pid != std::process::id() && *pid != receipt.owner)
            .ok_or(UNCERTAIN)?;
        let Some(birth) = generation(pid)? else {
            return self.retired(&receipt);
        };
        if receipt.generation.as_ref() != Some(&birth) || generation(receipt.owner)?.is_some() {
            return Err(UNCERTAIN.into());
        }

        // A CLI shim may exec into its runtime. Require the original OS birth and a
        // per-launch marker inherited across exec before binding the current image.
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let selected = Pid::from_u32(pid);
        let mut system = System::new().map_err(|_| UNCERTAIN)?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[selected]),
            true,
            ProcessRefreshKind::nothing()
                .with_environ(UpdateKind::Always)
                .without_tasks(),
        );
        let process = system.process(selected).ok_or(UNCERTAIN)?;
        let expected = format!("{MARKER}={}", self.marker(&receipt));
        if !process
            .environ()
            .iter()
            .any(|entry| entry == std::ffi::OsStr::new(&expected))
        {
            return Err(UNCERTAIN.into());
        }
        let target = ProcessTarget {
            pid,
            name: process.name().to_string_lossy().into_owned(),
            start_time_secs: process.start_time(),
        };
        let identity = native::inspect(&target)?;
        // Stop reopens and rechecks the exact identity on the retained kernel handle.
        if generation(pid)? != receipt.generation
            || self.read()?.as_ref() != Some(&receipt)
            || native::stop(&identity)? != StopOutcome::Stopped
        {
            return Err(UNCERTAIN.into());
        }
        self.retired(&receipt)
    }
}

#[cfg(test)]
#[path = "worker_program_tests.rs"]
mod tests;
