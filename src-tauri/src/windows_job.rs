//! A private Windows job that stops its child processes on close.
use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::process::Child;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

pub(crate) struct Job(usize);
impl Job {
    pub(crate) fn assign(child: &Child) -> io::Result<Self> {
        Self::assign_handle(child.as_raw_handle())
    }

    pub(crate) fn assign_worker(child: &tokio::process::Child) -> io::Result<Self> {
        let handle = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("worker already exited"))?;
        Self::assign_handle(handle)
    }

    fn assign_handle(child: HANDLE) -> io::Result<Self> {
        // SAFETY: the unnamed job is private and uses the SDK type layouts.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self(raw as usize);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: limits is the structure selected by this information class.
        if unsafe {
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both handles remain owned for this call.
        if unsafe { AssignProcessToJobObject(raw, child) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the job handle.
        unsafe {
            CloseHandle(self.0 as HANDLE);
        }
    }
}
