//! Hidden workers receive their first request only after joining an owned job.
use crate::windows_job::Job;
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};

pub(super) struct OwnedChild {
    pub(super) child: Child,
    _job: Job,
}

impl OwnedChild {
    pub(super) fn spawn(command: &str) -> io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .spawn()?;
        // The worker waits on its private input until the job assignment succeeds.
        match Job::assign(&child) {
            Ok(job) => Ok(Self { child, _job: job }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
