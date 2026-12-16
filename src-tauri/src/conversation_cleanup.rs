//! Durable local state for a confirmed conversation cleanup.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

use crate::store::{self, Store};

const OPERATIONS_DIR: &str = "cleanup-operations";
const COMPLETED: &[u8] = b"completed\n";

/// The caller holds the same profile-wide cleanup lock for local and peer requests, from
/// `open` through waiting for turns and `finish`. Keep the snapshots and receipts across
/// restarts so a repeat request can only touch the conversations selected on its first run.
pub(crate) struct CleanupOperation {
    snapshot: PathBuf,
    ids: Vec<String>,
    completed: bool,
}

impl CleanupOperation {
    pub(crate) fn open(store: &Store, initiator: &str, operation_id: &str) -> Result<Self, String> {
        let operation_id = uuid::Uuid::parse_str(operation_id)
            .map_err(|_| "Invalid conversation cleanup ID.".to_string())?;
        if initiator.is_empty()
            || initiator.len() > 64
            || !initiator
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err("Invalid conversation cleanup initiator.".into());
        }
        // Node IDs are case-sensitive even on profiles stored on case-insensitive volumes.
        let node: String = Sha256::digest(initiator.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let directory = store.dir().join(OPERATIONS_DIR);
        let snapshot = directory.join(format!("{node}-{operation_id}.json"));
        let receipt = match fs::read(snapshot.with_extension("done")) {
            Ok(bytes) => Some(bytes == COMPLETED),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => {
                return Err(format!(
                    "Could not read the conversation cleanup receipt: {error}"
                ))
            }
        };
        let ids: Vec<String> = match fs::read(&snapshot) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
                format!("Could not read the conversation cleanup snapshot: {error}")
            })?,
            Err(error) if error.kind() == ErrorKind::NotFound && receipt.is_none() => {
                let mut ids: Vec<String> = store.list().into_iter().map(|meta| meta.id).collect();
                ids.sort_unstable();
                ids.dedup();
                let bytes = serde_json::to_vec(&ids).map_err(|error| error.to_string())?;
                fs::create_dir_all(directory)
                    .and_then(|()| store::write_atomic(&snapshot, &bytes))
                    .map_err(|error| {
                        format!("Could not save the conversation cleanup snapshot: {error}")
                    })?;
                ids
            }
            Err(error) => {
                return Err(format!(
                    "Could not read the conversation cleanup snapshot: {error}"
                ))
            }
        };
        if ids.iter().any(|id| !store::valid_id(id))
            || ids.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("Invalid conversation cleanup snapshot.".into());
        }
        Ok(Self {
            snapshot,
            ids,
            completed: receipt.unwrap_or(false),
        })
    }

    pub(crate) fn ids(&self) -> &[String] {
        &self.ids
    }

    pub(crate) fn completed(&self) -> Option<usize> {
        self.completed.then_some(self.ids.len())
    }

    /// Apply after stopping turns for these IDs. Missing files from an earlier attempt are fine.
    pub(crate) fn finish(&mut self, store: &Store) -> Result<usize, String> {
        if self.snapshot.parent() != Some(store.dir().join(OPERATIONS_DIR).as_path()) {
            return Err("Conversation cleanup belongs to a different profile.".into());
        }
        if let Some(deleted) = self.completed() {
            return Ok(deleted);
        }
        let deleted = store.delete_many(&self.ids)?;
        // Commit separately so a failed receipt write never overwrites the immutable IDs.
        store::write_atomic(&self.snapshot.with_extension("done"), COMPLETED)
            .map_err(|error| format!("Could not save the conversation cleanup receipt: {error}"))?;
        self.completed = true;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPERATION: &str = "8f05e46a-d379-496b-aca8-1b48f3afad37";

    struct TempStore(Store);

    impl TempStore {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("consilium-cleanup-{}", uuid::Uuid::new_v4()));
            Self(Store::new(dir).unwrap())
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.dir());
        }
    }

    #[test]
    fn partial_deletion_retries_the_same_snapshot_after_restart() {
        let temp = TempStore::new();
        let store = &temp.0;
        store.create("Old chat one").unwrap();
        store.create("Old chat two").unwrap();
        let mut operation = CleanupOperation::open(store, "node-one", OPERATION).unwrap();
        let ids = operation.ids().to_vec();
        let blocked = store.dir().join(format!("{}.jsonl", ids[1]));
        fs::remove_file(&blocked).unwrap();
        fs::create_dir(&blocked).unwrap();

        assert!(operation.finish(store).is_err());
        assert_eq!(operation.completed(), None);
        assert!(store.meta(&ids[0]).is_err());
        assert!(store.meta(&ids[1]).is_ok());
        drop(operation);

        fs::remove_dir(blocked).unwrap();
        let store = Store::new(store.dir().to_path_buf()).unwrap();
        let fresh = store.create("Started after the request").unwrap().id;
        let mut recovered = CleanupOperation::open(&store, "node-one", OPERATION).unwrap();
        assert_eq!(recovered.ids(), ids);
        assert_eq!(recovered.finish(&store).unwrap(), 2);
        assert_eq!(recovered.completed(), Some(2));

        let duplicate = CleanupOperation::open(&store, "node-one", OPERATION).unwrap();
        assert_eq!(duplicate.completed(), Some(2));
        assert_eq!(
            store
                .list()
                .into_iter()
                .map(|meta| meta.id)
                .collect::<Vec<_>>(),
            vec![fresh]
        );
    }

    #[test]
    fn only_the_same_initiator_and_operation_reuse_a_completed_snapshot() {
        let temp = TempStore::new();
        let store = &temp.0;
        let mut empty = CleanupOperation::open(store, "node-one", OPERATION).unwrap();
        assert_eq!(empty.finish(store).unwrap(), 0);
        let fresh = store.create("New chat").unwrap().id;

        let same = CleanupOperation::open(store, "node-one", &OPERATION.to_uppercase()).unwrap();
        assert_eq!(same.completed(), Some(0));
        let different = CleanupOperation::open(store, "node-One", OPERATION).unwrap();
        assert_eq!(different.completed(), None);
        assert_eq!(different.ids(), &[fresh]);
    }

    #[test]
    fn a_damaged_snapshot_cannot_be_replaced_by_a_new_chat_list() {
        let temp = TempStore::new();
        let store = &temp.0;
        let operation = CleanupOperation::open(store, "node-one", OPERATION).unwrap();
        fs::write(&operation.snapshot, b"[").unwrap();
        let fresh = store.create("New chat").unwrap().id;

        assert!(CleanupOperation::open(store, "node-one", OPERATION).is_err());
        assert_eq!(fs::read(&operation.snapshot).unwrap(), b"[");
        assert!(store.meta(&fresh).is_ok());
    }

    #[test]
    fn a_receipt_write_error_can_retry_without_taking_a_new_snapshot() {
        let temp = TempStore::new();
        let store = &temp.0;
        let old = store.create("Old chat").unwrap().id;
        let mut operation = CleanupOperation::open(store, "local", OPERATION).unwrap();
        let receipt = operation.snapshot.with_extension("done");
        fs::create_dir(&receipt).unwrap();

        assert!(operation
            .finish(store)
            .unwrap_err()
            .contains("cleanup receipt"));
        assert!(store.meta(&old).is_err());
        fs::remove_dir(&receipt).unwrap();
        let fresh = store.create("New chat").unwrap().id;
        let mut recovered = CleanupOperation::open(store, "local", OPERATION).unwrap();

        assert_eq!(recovered.ids(), &[old]);
        assert_eq!(recovered.finish(store).unwrap(), 1);
        assert!(store.meta(&fresh).is_ok());
    }
}
