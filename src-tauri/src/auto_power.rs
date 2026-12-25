//! Local models Consilium switched on by itself because every cloud AI ran out. Only these are
//! switched off again, and only while no answer is using them.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
pub struct Registry {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    owned: HashSet<String>,
    busy: HashMap<String, usize>,
}

/// Marks a model as answering until dropped.
pub struct Busy<'a> {
    registry: &'a Registry,
    id: String,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut guard = self.registry.inner.lock().unwrap();
        let inner = &mut *guard;
        let left = match inner.busy.get_mut(&self.id) {
            Some(n) => {
                *n = n.saturating_sub(1);
                *n
            }
            None => return,
        };
        if left == 0 {
            inner.busy.remove(&self.id);
        }
    }
}

impl Registry {
    pub fn claim(&self, id: &str) {
        self.inner.lock().unwrap().owned.insert(id.to_string());
    }

    pub fn owns(&self, id: &str) -> bool {
        self.inner.lock().unwrap().owned.contains(id)
    }

    /// Forgets a model; true if Consilium had switched it on.
    pub fn release(&self, id: &str) -> bool {
        self.inner.lock().unwrap().owned.remove(id)
    }

    /// Forgets a model Consilium switched on if no answer is using it; true if it should go off.
    pub fn release_if_idle(&self, id: &str) -> bool {
        let mut guard = self.inner.lock().unwrap();
        let inner = &mut *guard;
        !inner.busy.contains_key(id) && inner.owned.remove(id)
    }

    /// Snapshot of automatically owned cards. Actual shutdown rechecks ownership and busy
    /// state while holding the card's power-state lock.
    pub(crate) fn owned_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.inner.lock().unwrap().owned.iter().cloned().collect();
        ids.sort();
        ids
    }

    /// Forgets and returns every model Consilium switched on that no answer is using.
    pub fn release_idle(&self) -> Vec<String> {
        let mut guard = self.inner.lock().unwrap();
        let inner = &mut *guard;
        let mut idle: Vec<String> = inner.owned.iter().filter(|id| !inner.busy.contains_key(*id)).cloned().collect();
        idle.sort();
        for id in &idle {
            inner.owned.remove(id);
        }
        idle
    }

    /// Whether an answer is using this model right now, in any conversation.
    pub fn is_busy(&self, id: &str) -> bool {
        self.inner.lock().unwrap().busy.contains_key(id)
    }

    /// Whether an answer is using any of the models `which` picks out.
    pub fn any_busy(&self, which: impl Fn(&str) -> bool) -> bool {
        // `which` looks things up under locks of its own, so this one is let go first.
        let ids: Vec<String> = self.inner.lock().unwrap().busy.keys().cloned().collect();
        ids.iter().any(|id| which(id))
    }

    pub fn busy(&self, id: &str) -> Busy<'_> {
        *self.inner.lock().unwrap().busy.entry(id.to_string()).or_default() += 1;
        Busy { registry: self, id: id.to_string() }
    }
}

pub fn global() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::default)
}

#[cfg(test)]
mod tests {
    use super::Registry;

    #[test]
    fn only_owned_idle_models_are_released() {
        let r = Registry::default();
        r.claim("auto");
        r.claim("busy");
        let guard = r.busy("busy");
        let _mine = r.busy("mine");
        assert_eq!(r.release_idle(), vec!["auto".to_string()]);
        assert!(!r.release_if_idle("busy"), "a model that is answering stays on");
        drop(guard);
        assert!(r.release_if_idle("busy"));
        assert!(!r.owns("busy"));
        assert!(!r.release("mine"), "a model Consilium didn't switch on is never released");
    }
}

#[cfg(test)]
mod busy_count_tests {
    use super::*;

    #[test]
    fn a_model_stays_busy_until_its_last_guard_drops() {
        let registry = Registry::default();
        registry.claim("local");
        let first = registry.busy("local");
        let second = registry.busy("local");
        assert!(registry.any_busy(|id| id == "local") && !registry.any_busy(|id| id == "cloud"));
        drop(first);
        assert!(registry.release_idle().is_empty(), "one guard is still held");
        drop(second);
        let idle: Vec<String> = registry.release_idle().into_iter().map(|id| id.to_string()).collect();
        assert_eq!(idle, vec!["local".to_string()]);
    }
}