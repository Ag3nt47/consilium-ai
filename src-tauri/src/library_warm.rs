//! Concurrent replies can wait on one local folder scan. A slow disk cannot
//! create a growing queue of background threads when several members answer.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Scans {
    active: Mutex<HashSet<PathBuf>>,
    changed: Condvar,
}

struct Reading(Arc<Scans>, PathBuf);

impl Drop for Reading {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
        active.remove(&self.1);
        self.0.changed.notify_all();
    }
}

impl Scans {
    /// The caller checks the cache afterwards. A timeout never cancels a scan
    /// that another member can still use. Do no work while holding this lock.
    pub(super) fn wait(
        self: &Arc<Self>,
        root: &Path,
        patience: Duration,
        capacity: usize,
        read: impl FnOnce(&Path) + Send + 'static,
    ) {
        let start = std::time::Instant::now();
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if !active.contains(root) {
            if active.len() >= capacity {
                return;
            }
            active.insert(root.to_owned());
            drop(active);
            let guard = Reading(self.clone(), root.to_owned());
            // On spawn failure the closure drops the guard and releases the slot.
            let _ = std::thread::Builder::new()
                .name("library-scan".into())
                .spawn(move || {
                    read(&guard.1);
                    drop(guard);
                });
            active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        }
        let _finished = self.changed.wait_timeout_while(
            active,
            patience.saturating_sub(start.elapsed()),
            |paths| paths.contains(root),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::channel;

    #[test]
    fn concurrent_readers_share_a_scan_and_defer_excess_folders() {
        let scans = Arc::new(Scans::default());
        let (start, entered) = channel();
        let (done, release) = channel();
        let calls = Arc::new(AtomicUsize::new(0));
        let home = Path::new("project");
        let limit = Duration::from_secs(10);
        scans.wait(home, Duration::ZERO, 1, move |_| {
            start.send(()).unwrap();
            release.recv_timeout(limit).unwrap();
        });
        entered.recv_timeout(limit).unwrap();
        for path in [home, Path::new("second")] {
            let calls = calls.clone();
            scans.wait(path, Duration::ZERO, 1, move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
            });
        }
        assert_eq!(scans.active.lock().unwrap().len(), 1);
        done.send(()).unwrap();
        let active = scans.active.lock().unwrap();
        let (remaining, _) = scans
            .changed
            .wait_timeout_while(active, limit, |set| !set.is_empty())
            .unwrap();
        assert!(remaining.is_empty());
        drop(remaining);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let again = calls.clone();
        scans.wait(home, limit, 1, move |_| {
            again.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
