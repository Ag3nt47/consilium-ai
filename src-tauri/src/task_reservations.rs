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

/// An inherited or duplicated descriptor must not prolong an owned lock.
#[derive(Debug)]
struct OwnedLock {
    file: File,
    creator_pid: u32,
}

impl OwnedLock {
    fn acquire(file: File) -> io::Result<Self> {
        if !locked(&file)? {
            return Err(io::Error::from(io::ErrorKind::WouldBlock));
        }
        Ok(Self { file, creator_pid: std::process::id() })
    }

    fn admission(dir: &Path) -> io::Result<Self> {
        Self::acquire(open(&dir.join("admission.lock"))?)
    }
}

impl Drop for OwnedLock {
    fn drop(&mut self) {
        // A forked child must leave its parent's shared lock intact.
        // The owned file still closes if explicit unlock fails.
        if self.creator_pid == std::process::id() {
            let _ = self.file.unlock();
        }
    }
}

/// Cancellation and failed launches release the reservation on drop.
/// The next admission removes stale records after process termination.
#[derive(Debug)]
pub struct Lease {
    claims: Vec<Claim>,
    _lock: OwnedLock,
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
    let _gate = OwnedLock::admission(dir)?;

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
            fs::remove_file(&record)?;
            drop(file);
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
    let lock = OwnedLock::acquire(file)?;

    let mut record = OpenOptions::new().create_new(true)
        .write(true).open(dir.join(format!("{name}.record")))?;
    record.write_all(b"reservation-v1\n")?;
    for claim in &claims {
        writeln!(record, "{}\t{}\t{}", claim.task.as_deref().unwrap_or(""),
            claim.provider, claim.effort)?;
    }
    record.flush()?;
    Ok(Some(Lease { claims, _lock: lock }))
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
        assert_eq!(failed.unwrap_err().to_string(), "simulated launch failure");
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

    #[test]
    fn retained_descriptor_does_not_extend_a_cancelled_task_lease() {
        let dir = Temp::new();
        let first = take(&dir.0, "task").unwrap().unwrap();
        let inherited = first._lock.file.try_clone().unwrap();

        assert!(take(&dir.0, "task").unwrap().is_none());
        drop(first);

        let next = take(&dir.0, "task")
            .expect("admission failed after dropping original lease")
            .expect("retained descriptor extended original task lease");

        drop(inherited);
        assert!(take(&dir.0, "task").unwrap().is_none());
        drop(next);
        assert!(take(&dir.0, "task").unwrap().is_some());
    }

    #[test]
    fn retained_admission_descriptor_does_not_block_the_next_planner() {
        let dir = Temp::new();
        let lease = take(&dir.0, "task").unwrap().unwrap();
        let gate = OwnedLock::admission(&dir.0).unwrap();
        let inherited = gate.file.try_clone().unwrap();

        let error = reserve(&dir.0, |_| panic!("busy gate admitted a planner"))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);

        drop(gate);
        assert!(take(&dir.0, "task").unwrap().is_none());
        drop(inherited);
        assert!(take(&dir.0, "task").unwrap().is_none());
        drop(lease);
        assert!(take(&dir.0, "task").unwrap().is_some());
    }

    #[test]
    fn non_creator_guard_cannot_unlock_the_owner() {
        let dir = Temp::new();
        let gate = OwnedLock::admission(&dir.0).unwrap();
        let inherited = OwnedLock {
            file: gate.file.try_clone().unwrap(),
            creator_pid: 0,
        };
        drop(inherited);
        let error = OwnedLock::admission(&dir.0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        drop(gate);
        assert!(OwnedLock::admission(&dir.0).is_ok());
    }
}
