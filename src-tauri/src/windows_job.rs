//! A private Windows job that stops its child processes on close.
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    GetProcessId, GetProcessIdOfThread, OpenThread, ResumeThread, WaitForSingleObject,
    CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};

pub(crate) struct Job(usize);
impl Job {
    pub(crate) fn assign(child: &Child) -> io::Result<Self> {
        let job = Self::new()?;
        job.assign_handle(child.as_raw_handle())?;
        Ok(job)
    }

    fn new() -> io::Result<Self> {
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
        Ok(job)
    }

    fn assign_handle(&self, child: HANDLE) -> io::Result<()> {
        // SAFETY: both handles remain owned for this call.
        if unsafe { AssignProcessToJobObject(self.0 as HANDLE, child) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The primary thread cannot run wrapper code or launch helpers before assignment.
    pub(crate) fn prepare_worker(command: &mut tokio::process::Command) -> io::Result<Self> {
        command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .kill_on_drop(true);
        Self::new()
    }

    pub(crate) fn assign_worker(&self, child: &tokio::process::Child) -> io::Result<()> {
        self.assign_handle(worker_handle(child)?)
    }

    /// Only after the worker receipt is durable. Tokio retains the child process handle,
    /// but not the primary thread handle returned by CreateProcess.
    pub(crate) fn resume_worker(&self, child: &tokio::process::Child) -> io::Result<()> {
        let process = worker_handle(child)?;
        // SAFETY: the child and private job own their handles for this entire call.
        let pid = unsafe { GetProcessId(process) };
        let mut member = 0;
        if pid == 0 || unsafe { IsProcessInJob(process, self.0 as HANDLE, &mut member) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if member == 0 {
            return Err(io::Error::other("worker is outside its private job"));
        }
        let thread = primary_thread(pid)?;
        // SAFETY: verify ownership on the opened thread handle, followed by a liveness
        // check on the original process handle. A recycled thread ID cannot redirect ResumeThread.
        if unsafe { GetProcessIdOfThread(thread.as_raw_handle()) } != pid
            || unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT
        {
            return Err(io::Error::other("worker changed while starting"));
        }
        // SAFETY: this is the verified sole thread of the suspended child above.
        match unsafe { ResumeThread(thread.as_raw_handle()) } {
            1 => Ok(()),
            u32::MAX => Err(io::Error::last_os_error()),
            _ => Err(io::Error::other("unexpected worker suspension count")),
        }
    }
}

fn worker_handle(child: &tokio::process::Child) -> io::Result<HANDLE> {
    child
        .raw_handle()
        .ok_or_else(|| io::Error::other("worker already exited"))
}

fn primary_thread(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: a successful snapshot is a kernel handle closed once by OwnedHandle.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut id = None;
    // SAFETY: the SDK structure is initialized with its size on each call.
    let mut have = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while have != 0 {
        if entry.dwSize < 4 * size_of::<u32>() as u32 {
            return Err(io::Error::other("incomplete Windows thread information"));
        }
        if entry.th32OwnerProcessID == pid && id.replace(entry.th32ThreadID).is_some() {
            return Err(io::Error::other("worker has no unique primary thread"));
        }
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        have = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    let end = io::Error::last_os_error();
    if end.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
        return Err(end);
    }
    let id = id.ok_or_else(|| io::Error::other("worker has no primary thread"))?;
    // SAFETY: request only query and resume rights. The caller checks the owner again.
    let thread = unsafe {
        OpenThread(
            THREAD_QUERY_LIMITED_INFORMATION | THREAD_SUSPEND_RESUME,
            0,
            id,
        )
    };
    if thread.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(thread) })
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the job handle.
        unsafe {
            CloseHandle(self.0 as HANDLE);
        }
    }
}
