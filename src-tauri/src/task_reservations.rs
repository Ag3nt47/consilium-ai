//! Process-shared workload leases, independent of the machine's CLI slots.
//! Callers supply stable task identities and canonical provider/account keys.
//! Model names and computer aliases must not create additional provider pools.
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SERIAL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub task: Option<String>,
    pub provider: String,
    pub effort: u64,
}

/// Dropping the last owner releases the OS lock, including on cancellation,
/// failed launches and process termination. The next admission removes stale files.
#[derive(Debug)]
struct LockGuard {
    file: Option<File>,
    creator_pid: u32,
}

impl LockGuard {
    fn new(file: File) -> Self {
        Self {
            file: Some(file),
            creator_pid: std::process::id(),
        }
    }

    fn release_with(&mut self, unlock: impl FnOnce(&File) -> io::Result<()>) -> io::Result<()> {
        let Some(file) = self.file.take() else {
            return Ok(());
        };
        let result = if self.creator_pid == std::process::id() {
            unlock(&file)
        } else {
            // A forked child owns its descriptor, not its parent's shared lease.
            Ok(())
        };
        drop(file);
        result
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        // A parallel fork can retain the descriptor until exec, even with CLOEXEC.
        // End this lease explicitly; closing only our descriptor need not release it.
        // If unlocking fails, close our handle anyway and leave exclusion fail-closed.
        let _ = self.release_with(File::unlock);
    }
}

#[derive(Debug)]
pub struct Lease {
    claims: Vec<Claim>,
    _guard: LockGuard,
}

impl Lease {
    pub fn claims(&self) -> &[Claim] {
        &self.claims
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid workload reservation")
}

fn valid(claim: &Claim) -> bool {
    let field = |s: &str| !s.is_empty()
        && !s.chars().any(|c| matches!(c, '\t' | '\r' | '\n'));
    field(&claim.provider)
        && claim.task.as_deref().is_none_or(field)
        && claim.effort > 0
}

fn locked(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).truncate(false)
        .read(true).write(true).open(path)
}

fn decode(text: &str) -> io::Result<Vec<Claim>> {
    let body = text.strip_prefix("reservation-v1\n").ok_or_else(invalid)?;
    let mut claims = Vec::new();
    for line in body.lines() {
        let mut fields = line.split('\t');
        let task = fields.next().ok_or_else(invalid)?;
        let provider = fields.next().ok_or_else(invalid)?;
        let effort = fields.next().ok_or_else(invalid)?
            .parse::<u64>().map_err(|_| invalid())?;
        if fields.next().is_some() {
            return Err(invalid());
        }
        let claim = Claim {
            task: (!task.is_empty()).then(|| task.to_owned()),
            provider: provider.to_owned(),
            effort,
        };
        if !valid(&claim) {
            return Err(invalid());
        }
        claims.push(claim);
    }
    if claims.is_empty() {
        return Err(invalid());
    }
    Ok(claims)
}

/// Runs a bounded, synchronous planner under one OS admission lock.
/// An empty selection admits nothing. WouldBlock means admission should retry.
/// Live records are read separately from their locked files because Windows
/// exclusive file locks can also prevent reads through a second handle.
pub fn reserve(
    dir: &Path,
    choose: impl FnOnce(&[Claim]) -> io::Result<Vec<Claim>>,
) -> io::Result<Option<Lease>> {
    fs::create_dir_all(dir)?;
    let gate = open(&dir.join("admission.lock"))?;
    if !locked(&gate)? {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    let _gate = LockGuard::new(gate);

    let mut active = Vec::new();
    for entry in fs::read_dir(dir)? {
        let record = entry?.path();
        let ours = record.file_stem().and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("lease-"));
        if !ours || record.extension().and_then(|s| s.to_str()) != Some("record") {
            continue;
        }
        let lock_path = record.with_extension("lock");
        let file = match OpenOptions::new().read(true).write(true).open(&lock_path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::remove_file(&record)?;
                continue;
            }
            Err(error) => return Err(error),
        };
        if locked(&file)? {
            let stale = LockGuard::new(file);
            fs::remove_file(&record)?;
            drop(stale);
            fs::remove_file(&lock_path)?;
        } else {
            active.extend(decode(&fs::read_to_string(&record)?)?);
        }
    }

    let claims = choose(&active)?;
    if claims.is_empty() {
        return Ok(None);
    }
    let mut tasks: HashSet<&str> = active.iter()
        .filter_map(|claim| claim.task.as_deref()).collect();
    for claim in &claims {
        if !valid(claim) {
            return Err(invalid());
        }
        if let Some(task) = claim.task.as_deref() {
            if !tasks.insert(task) {
                return Err(io::Error::from(io::ErrorKind::WouldBlock));
            }
        }
    }

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?.as_nanos();
    let name = format!("lease-{}-{stamp}-{}",
        std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
    let lock_path = dir.join(format!("{name}.lock"));
    let file = OpenOptions::new().create_new(true)
        .read(true).write(true).open(&lock_path)?;
    if !locked(&file)? {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    let guard = LockGuard::new(file);
    let mut record = OpenOptions::new().create_new(true)
        .write(true).open(dir.join(format!("{name}.record")))?;
    record.write_all(b"reservation-v1\n")?;
    for claim in &claims {
        writeln!(record, "{}\t{}\t{}", claim.task.as_deref().unwrap_or(""),
            claim.provider, claim.effort)?;
    }
    record.flush()?;
    Ok(Some(Lease { claims, _guard: guard }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::path::PathBuf;
    use std::sync::{Arc, Barrier};
    use std::task::{Context, Waker};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH)
                .unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!(
                "consilium-reservation-{}-{stamp}-{}",
                std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn claim(task: Option<&str>, effort: u64) -> Claim {
        Claim { task: task.map(str::to_owned), provider: "gpt".into(), effort }
    }
    fn take(dir: &Path, task: &str) -> io::Result<Option<Lease>> {
        reserve(dir, |active| Ok(
            if active.iter().any(|c| c.task.as_deref() == Some(task)) {
                vec![]
            } else {
                vec![claim(Some(task), 3)]
            }
        ))
    }

    #[test]
    fn concurrent_chats_cannot_reserve_the_same_task() {
        let dir = Temp::new();
        let barrier = Arc::new(Barrier::new(2));
        let workers: Vec<_> = (0..2).map(|_| {
            let path = dir.0.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                take(&path, "stable-task-key")
            })
        }).collect();
        // Keep every returned lease alive until both admissions have completed.
        let results: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|r| matches!(r, Ok(Some(_)))).count(), 1);
        for result in &results {
            if let Err(error) = result {
                assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
            }
        }
    }

    #[test]
    fn models_using_one_provider_pool_share_active_workload() {
        let dir = Temp::new();
        let first = reserve(&dir.0, |_| Ok(vec![claim(Some("task-a"), 3)]))
            .unwrap().unwrap();
        let second = reserve(&dir.0, |_| Ok(vec![claim(Some("task-b"), 2)]))
            .unwrap().unwrap();
        reserve(&dir.0, |active| {
            assert_eq!(active.iter().filter(|c| c.provider == "gpt")
                .map(|c| c.effort).sum::<u64>(), 5);
            Ok(vec![])
        }).unwrap();
        assert_eq!(first.claims()[0].task.as_deref(), Some("task-a"));
        drop((first, second));
    }

    #[test]
    fn provider_only_runs_need_no_task_or_machine_slot() {
        let dir = Temp::new();
        let lease = reserve(&dir.0, |_| Ok(vec![claim(None, 1)]))
            .unwrap().unwrap();
        reserve(&dir.0, |active| {
            assert_eq!(active, &[claim(None, 1)]);
            Ok(vec![])
        }).unwrap();
        drop(lease);
    }

    #[test]
    fn cancellation_and_failed_launch_release_reservations() {
        let dir = Temp::new();
        let lease = take(&dir.0, "task").unwrap().unwrap();
        let mut future = Box::pin(async move {
            std::future::pending::<()>().await;
            drop(lease);
        });
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
        assert!(take(&dir.0, "task").unwrap().is_none());
        drop(future);

        let failed: io::Result<()> = (|| {
            let _lease = take(&dir.0, "task")?.expect("cancelled lease released");
            Err(io::Error::other("simulated launch failure"))
        })();
        assert!(failed.is_err());
        assert!(take(&dir.0, "task").unwrap().is_some());
    }

    #[test]
    fn admission_rejects_a_duplicate_even_if_the_planner_misses_it() {
        let dir = Temp::new();
        let _lease = take(&dir.0, "task").unwrap().unwrap();
        let error = reserve(&dir.0, |_| Ok(vec![claim(Some("task"), 1)]))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }

    /// A process started by another test can briefly hold a copy of a lock whose explicit
    /// unlock failed, so this retries. An unclosed handle still fails at the deadline.
    fn assert_lease_released(dir: &Path) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(next) = take(dir, "task").unwrap() {
                drop(next);
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the released lease is still held"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn an_unlock_error_still_closes_the_owned_handle() {
        let dir = Temp::new();
        let mut lease = take(&dir.0, "task").unwrap().unwrap();
        let result = lease._guard.release_with(|file| {
            assert!(file.metadata().is_ok(), "unlock precedes descriptor closure");
            Err(io::Error::other("injected unlock failure"))
        });
        assert!(result.is_err());
        assert!(lease._guard.file.is_none());
        drop(lease);
        assert_lease_released(&dir.0);
    }

    #[cfg(unix)]
    #[test]
    fn an_unlock_error_keeps_an_inherited_lease_fail_closed() {
        let dir = Temp::new();
        let mut lease = take(&dir.0, "task").unwrap().unwrap();
        let inherited = lease._guard.file.as_ref().unwrap().try_clone().unwrap();
        assert!(lease
            ._guard
            .release_with(|_| Err(io::Error::other("injected unlock failure")))
            .is_err());
        drop(lease);
        assert!(
            take(&dir.0, "task").unwrap().is_none(),
            "a failed unlock must not bypass a still-inherited lock"
        );
        drop(inherited);
        assert_lease_released(&dir.0);
    }

    #[cfg(unix)]
    fn assert_forked_lease_lifetime(drop_in_child: bool) {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::time::{Duration, Instant};

        fn pipe() -> (OwnedFd, OwnedFd) {
            let mut descriptors = [0; 2];
            assert_eq!(unsafe { libc::pipe(descriptors.as_mut_ptr()) }, 0);
            unsafe {
                (
                    OwnedFd::from_raw_fd(descriptors[0]),
                    OwnedFd::from_raw_fd(descriptors[1]),
                )
            }
        }

        struct Child {
            pid: libc::pid_t,
            release: Option<OwnedFd>,
        }
        impl Drop for Child {
            fn drop(&mut self) {
                drop(self.release.take());
                let deadline = Instant::now() + Duration::from_secs(2);
                let mut status = 0;
                loop {
                    let state = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
                    if state == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    if state != 0 {
                        return;
                    }
                    if Instant::now() >= deadline {
                        unsafe {
                            libc::kill(self.pid, libc::SIGKILL);
                            while libc::waitpid(self.pid, &mut status, 0) == -1
                                && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
                            {}
                        }
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        let dir = Temp::new();
        let lease = take(&dir.0, "task").unwrap().unwrap();
        let (ready_read, ready_write) = pipe();
        let (release_read, release_write) = pipe();
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0, "fork failed: {}", io::Error::last_os_error());
        if pid == 0 {
            if drop_in_child {
                // Only drop the OS lock guard; avoid heap deallocation after fork().
                drop(lease._guard);
            }
            unsafe {
                libc::close(ready_read.as_raw_fd());
                libc::close(release_write.as_raw_fd());
                let mut byte = 1_u8;
                libc::write(ready_write.as_raw_fd(), (&byte as *const u8).cast(), 1);
                libc::read(release_read.as_raw_fd(), (&mut byte as *mut u8).cast(), 1);
                libc::_exit(0);
            }
        }
        let child = Child {
            pid,
            release: Some(release_write),
        };
        drop(ready_write);
        drop(release_read);
        let mut ready = libc::pollfd {
            fd: ready_read.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut ready, 1, 2000) }, 1);
        let mut byte = 0_u8;
        assert_eq!(
            unsafe { libc::read(ready_read.as_raw_fd(), (&mut byte as *mut u8).cast(), 1) },
            1
        );
        assert_eq!(byte, 1);
        assert!(
            take(&dir.0, "task").unwrap().is_none(),
            "dropping an inherited lease must not unlock the parent's live lease"
        );
        drop(lease);
        let next = take(&dir.0, "task")
            .unwrap()
            .expect("the parent's lease ends while its forked descriptor remains open");
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) }, 0);
        drop(child);
        assert!(take(&dir.0, "task").unwrap().is_none());
        drop(next);
        assert!(take(&dir.0, "task").unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_forked_child_cannot_extend_the_parent_lease() {
        assert_forked_lease_lifetime(false);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_forked_lease_cannot_release_the_parent_lease() {
        assert_forked_lease_lifetime(true);
    }
}