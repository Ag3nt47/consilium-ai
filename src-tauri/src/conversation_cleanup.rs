//! Durable local state for a confirmed conversation cleanup.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::engine::Engine;
use crate::link::Link;
use crate::peer_protocol::{PacketKind, PeerPacket};

use crate::store::{self, ConversationMeta, Store};

const OPERATIONS_DIR: &str = "cleanup-operations";
const COMPLETED: &[u8] = b"completed\n";
const REQUEST_KIND: &str = "conversation_cleanup_v1";
const RECEIPT_KIND: &str = "conversation_cleanup_receipt_v1";
static CLEANUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static JOURNAL: Mutex<()> = Mutex::new(());
static WORK_READY: tokio::sync::Notify = tokio::sync::Notify::const_new();

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct CleanupTarget {
    pub(crate) id: String,
    pub(crate) name: String,
    // Bind the plan to the pairing that was present at confirmation.
    pub(crate) binding: String,
}

#[derive(Serialize)]
pub(crate) struct CleanupPreview {
    peers: Vec<CleanupPeer>,
}

#[derive(Serialize)]
struct CleanupPeer {
    id: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
struct CleanupRequest {
    operation: Uuid,
    cutoff_ms: u64,
    audience: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Outgoing {
    request: CleanupRequest,
    pending: Vec<CleanupTarget>,
}

fn operation_id(value: &str) -> Result<Uuid, String> {
    Uuid::parse_str(value).map_err(|_| "Invalid conversation cleanup ID.".into())
}

fn valid_initiator(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn hash_name(value: &[u8]) -> String {
    Sha256::digest(value)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn operation_path(store: &Store, initiator: &str, operation: Uuid) -> Result<PathBuf, String> {
    if !valid_initiator(initiator) {
        return Err("Invalid conversation cleanup initiator.".into());
    }
    // Keep case-sensitive node identities distinct on Windows as well.
    let node = hash_name(initiator.as_bytes());
    Ok(store
        .dir()
        .join(OPERATIONS_DIR)
        .join(format!("{node}-{operation}.json")))
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn write(path: &Path, data: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(data).map_err(|error| error.to_string())?;
    fs::create_dir_all(
        path.parent()
            .ok_or("Missing conversation cleanup directory.")?,
    )
    .and_then(|()| store::write_atomic(path, &bytes))
    .map_err(|error| format!("Could not save the conversation cleanup journal: {error}"))
}

fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Capture the exact display names and trust bindings for the human's two confirmation steps.
pub(crate) fn prepare(
    store: &Store,
    operation: &str,
    targets: Vec<CleanupTarget>,
) -> Result<CleanupPreview, String> {
    let path = operation_path(store, "local", operation_id(operation)?)?.with_extension("preview");
    let _journal = JOURNAL.lock().unwrap();
    let targets = match read::<Vec<CleanupTarget>>(&path)? {
        Some(saved) => saved,
        None => {
            write(&path, &targets)?;
            targets
        }
    };
    Ok(CleanupPreview {
        peers: targets
            .into_iter()
            .map(|target| CleanupPeer {
                id: target.id,
                name: target.name,
            })
            .collect(),
    })
}

fn cutoff_path(store: &Store) -> PathBuf {
    store.dir().join(OPERATIONS_DIR).join("peer-cutoffs.json")
}

/// Install barriers before taking the deletion snapshot so a delayed introduction cannot
/// recreate a chat that the other computer was already asked to clear.
fn record_cutoffs<'a>(
    store: &Store,
    nodes: impl IntoIterator<Item = &'a str>,
    cutoff: u64,
) -> Result<(), String> {
    let path = cutoff_path(store);
    let mut barriers = read::<HashMap<String, u64>>(&path)?.unwrap_or_default();
    let mut changed = false;
    for node in nodes {
        let saved = barriers.entry(node.to_string()).or_default();
        if *saved < cutoff {
            *saved = cutoff;
            changed = true;
        }
    }
    if changed {
        write(&path, &barriers)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn install_test_cutoff(store: &Store, node: &str, cutoff: u64) -> Result<(), String> {
    let _journal = JOURNAL.lock().unwrap();
    record_cutoffs(store, [node], cutoff)
}

pub(crate) fn admit_mirror(
    store: &Store,
    origin: &str,
    created: u64,
    create: impl FnOnce() -> Result<ConversationMeta, String>,
) -> Result<Option<ConversationMeta>, String> {
    let _journal = JOURNAL.lock().unwrap();
    let cutoffs = read::<HashMap<String, u64>>(&cutoff_path(store))?;
    if cutoffs
        .and_then(|items| items.get(origin).copied())
        .is_some_and(|cutoff| created <= cutoff)
    {
        return Ok(None);
    }
    create().map(Some)
}

fn confirm_plan(store: &Store, id: Uuid, use_preview: bool) -> Result<CleanupOperation, String> {
    let _journal = JOURNAL.lock().unwrap();
    let base = operation_path(store, "local", id)?;
    let outgoing_path = base.with_extension("outgoing");
    let outgoing = match read::<Outgoing>(&outgoing_path)? {
        Some(outgoing) => Some(outgoing),
        None if use_preview && !base.exists() => {
            let preview = base.with_extension("preview");
            let pending = read::<Vec<CleanupTarget>>(&preview)?
                .ok_or("The linked computer list is no longer available. Open Delete All again.")?;
            let outgoing = Outgoing {
                request: CleanupRequest {
                    operation: id,
                    cutoff_ms: store::now_ms(),
                    audience: pending.iter().map(|target| target.id.clone()).collect(),
                },
                pending,
            };
            write(&outgoing_path, &outgoing)?;
            let _ = remove(&preview);
            Some(outgoing)
        }
        None => None,
    };
    let cutoff = outgoing.map(|outgoing| outgoing.request.cutoff_ms);
    CleanupOperation::open_at(store, "local", id, cutoff)
}

pub(crate) async fn confirm(
    engine: &Arc<Engine>,
    operation: Option<String>,
) -> Result<usize, String> {
    let _cleanup = CLEANUP.lock().await;
    let store = engine.store.clone();
    let operation = crate::ui_request::blocking(move || {
        let id = operation
            .as_deref()
            .map(operation_id)
            .transpose()?
            .unwrap_or_else(Uuid::new_v4);
        confirm_plan(&store, id, operation.is_some())
    })
    .await?;
    let (count, _) = apply(engine, operation, || true).await?;
    WORK_READY.notify_one();
    Ok(count)
}

async fn apply(
    engine: &Arc<Engine>,
    mut operation: CleanupOperation,
    still_authorized: impl FnOnce() -> bool + Send + 'static,
) -> Result<(usize, Vec<String>), String> {
    if let Some(count) = operation.completed() {
        return Ok((count, Vec::new()));
    }
    if !operation.ids().is_empty() {
        engine.stop_many_and_wait(operation.ids()).await?;
    }
    let store = engine.store.clone();
    let data = engine.data.clone();
    crate::ui_request::blocking(move || {
        // Workspace preview admission, draft/save and confirmed deletion share this lease.
        let _lock = crate::project_workspace::lock_edits(&data)?;
        if !still_authorized() {
            return Err("The pairing changed while the conversations were stopping.".into());
        }
        let result = operation.finish(&store);
        for id in operation.ids() {
            crate::project_workspace::revoke_conversation(id);
        }
        let count = result?;
        Ok((count, operation.ids))
    })
    .await
}

pub(crate) fn is_control(packet: &PeerPacket) -> bool {
    packet.kind == PacketKind::Chat
        && matches!(
            packet.payload.get("kind").and_then(Value::as_str),
            Some(REQUEST_KIND | RECEIPT_KIND)
        )
}

fn payload(kind: &str, request: &CleanupRequest) -> Value {
    serde_json::json!({
        "conversation": "", "title": "", "id": request.operation, "sender": "human",
        "kind": kind, "text": "", "cleanup": request,
    })
}

fn parse(packet: &PeerPacket) -> Option<CleanupRequest> {
    let request =
        serde_json::from_value::<CleanupRequest>(packet.payload.get("cleanup")?.clone()).ok()?;
    if packet.payload.get("sender").and_then(Value::as_str) != Some("human")
        || request.operation.is_nil()
        || request.cutoff_ms == 0
        || request.audience.len() > 1024
        || request.audience.iter().any(|node| !valid_initiator(node))
    {
        return None;
    }
    Some(request)
}

/// Persist inbound work before advancing the serial inbox. The worker handles stopping turns,
/// and startup replay offers packets again if journaling was interrupted.
pub(crate) fn receive(store: &Store, link: &Link, packet: &PeerPacket) -> Result<(), String> {
    let Some(binding) = link.packet_pairing_binding(packet) else {
        return Ok(());
    };
    let Some(request) = parse(packet) else {
        return Ok(());
    };
    let _journal = JOURNAL.lock().unwrap();
    if packet.payload.get("kind").and_then(Value::as_str) == Some(RECEIPT_KIND) {
        let path = operation_path(store, "local", request.operation)?.with_extension("outgoing");
        if let Some(mut outgoing) = read::<Outgoing>(&path)?.filter(|item| item.request == request)
        {
            let previous = outgoing.pending.len();
            outgoing
                .pending
                .retain(|target| target.id != packet.node_id || target.binding != binding);
            if outgoing.pending.is_empty() {
                remove(&path)?;
            } else if outgoing.pending.len() != previous {
                write(&path, &outgoing)?;
            }
        }
        return Ok(());
    }
    // Old reliable packets are restamped. The explicit cutoffs stay tied to confirmation.
    if request.cutoff_ms > packet.timestamp_ms
        || !request.audience.contains(&link.node_id())
        || packet
            .payload
            .get("recipient_cutoff_ms")
            .and_then(Value::as_u64)
            .is_none()
    {
        return Ok(());
    }
    let path = operation_path(store, &binding, request.operation)?.with_extension("incoming");
    // A retry can give the wire envelope a new ID. The first accepted body stays authoritative.
    if !path.exists() {
        write(&path, packet)?;
        WORK_READY.notify_one();
    }
    Ok(())
}

fn pending_paths(store: &Store, extension: &str) -> Vec<PathBuf> {
    fs::read_dir(store.dir().join(OPERATIONS_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|value| value.to_str()) == Some(extension))
        .collect()
}

pub(crate) fn start(engine: &Arc<Engine>) {
    let worker = engine.clone();
    engine.spawn_task(Box::pin(async move {
        loop {
            poll(&worker, crate::link_handle()).await;
            tokio::select! {
                _ = WORK_READY.notified() => {},
                _ = tokio::time::sleep(Duration::from_secs(20)) => {},
            }
        }
    }));
}

async fn poll(engine: &Arc<Engine>, link: Option<&Link>) {
    let store = &engine.store;
    let active_link = link.filter(|link| link.enabled() && link.has_peers());
    for path in pending_paths(store, "outgoing") {
        if let Err(error) = resume_confirmed(engine, &path).await {
            eprintln!("local conversation cleanup: {error}");
        } else if let Err(error) = send_outgoing(engine, &path, link).await {
            eprintln!("linked conversation cleanup delivery: {error}");
        }
    }
    if let Some(link) = active_link {
        for path in pending_paths(store, "incoming") {
            if let Err(error) = apply_incoming(engine, link, &path).await {
                eprintln!("linked conversation cleanup: {error}");
            }
        }
    }
}

async fn resume_confirmed(engine: &Arc<Engine>, path: &Path) -> Result<(), String> {
    let _cleanup = CLEANUP.lock().await;
    if path.with_extension("done").is_file() {
        return Ok(());
    }
    let Some(outgoing) = read::<Outgoing>(path)? else {
        return Ok(());
    };
    let store = engine.store.clone();
    let operation = crate::ui_request::blocking(move || {
        confirm_plan(&store, outgoing.request.operation, false)
    })
    .await?;
    let (_, ids) = apply(engine, operation, || true).await?;
    if !ids.is_empty() {
        engine.ui.conversations_cleared(&ids);
    }
    Ok(())
}

async fn apply_incoming(engine: &Arc<Engine>, link: &Link, path: &Path) -> Result<(), String> {
    let _cleanup = CLEANUP.lock().await;
    let store = &engine.store;
    let packet: PeerPacket = {
        let _journal = JOURNAL.lock().unwrap();
        let Some(packet) = read(path)? else {
            return Ok(());
        };
        packet
    };
    let Some((binding, request)) = link.packet_pairing_binding(&packet).zip(parse(&packet)) else {
        return remove(path);
    };
    let store = store.clone();
    let operation_id = request.operation;
    let Some(recipient_cutoff) = packet
        .payload
        .get("recipient_cutoff_ms")
        .and_then(Value::as_u64)
    else {
        return remove(path);
    };
    let recipient_cutoff = recipient_cutoff.min(store::now_ms());
    let sender_cutoff = request.cutoff_ms;
    let sender = packet.node_id.clone();
    let operation = crate::ui_request::blocking(move || {
        let _journal = JOURNAL.lock().unwrap();
        record_cutoffs(&store, [sender.as_str()], sender_cutoff)?;
        CleanupOperation::open_matching(&store, &binding, operation_id, |meta| {
            let from_sender = meta.mirrored_at.is_some()
                && crate::peer_sync::mirror_owner(&meta.id).is_some_and(|owner| owner == sender);
            if from_sender {
                meta.created <= sender_cutoff
            } else {
                meta.mirrored_at.unwrap_or(meta.created) <= recipient_cutoff
            }
        })
    })
    .await?;
    let current_link = link.clone();
    let original_packet = packet.clone();
    let (_, ids) = apply(engine, operation, move || {
        current_link
            .packet_pairing_binding(&original_packet)
            .is_some()
    })
    .await?;
    if !ids.is_empty() {
        engine.ui.conversations_cleared(&ids);
    }
    let _journal = JOURNAL.lock().unwrap();
    if link.packet_pairing_binding(&packet).is_some() {
        link.send_to(
            &packet.node_id,
            PacketKind::Chat,
            payload(RECEIPT_KIND, &request),
        )?;
    }
    remove(path)
}

fn outbound_targets(path: &Path, link: Option<&Link>) -> Result<Option<Outgoing>, String> {
    let _journal = JOURNAL.lock().unwrap();
    // Dispatch only after the original local operation has an application receipt.
    if !path.with_extension("done").is_file() {
        return Ok(None);
    }
    let Some(mut outgoing) = read::<Outgoing>(path)? else {
        return Ok(None);
    };
    let previous = outgoing.pending.len();
    if let Some(link) = link {
        outgoing
            .pending
            .retain(|target| link.cleanup_target_is_paired(target));
    }
    if outgoing.pending.is_empty() {
        remove(path)?;
        return Ok(None);
    }
    if outgoing.pending.len() != previous {
        write(path, &outgoing)?;
    }
    Ok(Some(outgoing))
}

fn late_mirror_sweep(
    store: &Store,
    request: Uuid,
    target: &CleanupTarget,
    cutoff: u64,
    mirror_owner: impl Fn(&str) -> Option<String>,
) -> Result<(CleanupOperation, u64), String> {
    let _journal = JOURNAL.lock().unwrap();
    let initiator = hash_name(format!("outgoing mirror cleanup: {}", target.binding).as_bytes());
    let path = operation_path(store, &initiator, request)?.with_extension("cutoff");
    let cutoff = match read::<u64>(&path)? {
        Some(frozen) => frozen,
        None => {
            write(&path, &cutoff)?;
            cutoff
        }
    };
    // An offline peer can replay an old chat before its cleanup request is delivered. Fence
    // further introductions and take an immutable snapshot of older copies that already arrived.
    record_cutoffs(store, [target.id.as_str()], cutoff)?;
    let operation = CleanupOperation::open_matching(store, &initiator, request, |meta| {
        meta.mirrored_at.is_some()
            && meta.created <= cutoff
            && mirror_owner(&meta.id).is_some_and(|owner| owner == target.id)
    })?;
    Ok((operation, cutoff))
}

async fn send_outgoing(
    engine: &Arc<Engine>,
    path: &Path,
    link: Option<&Link>,
) -> Result<(), String> {
    let Some((outgoing, link)) = outbound_targets(path, link)?.zip(link) else {
        return Ok(());
    };
    let mut result = Ok(());
    for target in &outgoing.pending {
        if let Err(error) = send_to_target(engine, link, target, &outgoing.request).await {
            result = Err(error);
        }
    }
    result
}

async fn send_to_target(
    engine: &Arc<Engine>,
    link: &Link,
    target: &CleanupTarget,
    request: &CleanupRequest,
) -> Result<(), String> {
    let Some((generation, proposed_cutoff)) = link.cleanup_scope(&target.id, request.cutoff_ms)
    else {
        return Ok(());
    };
    let _cleanup = CLEANUP.lock().await;
    let store = engine.store.clone();
    let pair = target.clone();
    let operation_id = request.operation;
    let (operation, cutoff) = crate::ui_request::blocking(move || {
        late_mirror_sweep(
            &store,
            operation_id,
            &pair,
            proposed_cutoff,
            crate::peer_sync::mirror_owner,
        )
    })
    .await?;
    let current_link = link.clone();
    let pair = target.clone();
    let (_, ids) = apply(engine, operation, move || {
        current_link.cleanup_target_is_paired(&pair)
    })
    .await?;
    if !ids.is_empty() {
        engine.ui.conversations_cleared(&ids);
    }
    link.send_cleanup_request(target, generation, cutoff, payload(REQUEST_KIND, request))
}

/// The caller holds the same profile-wide cleanup lock for local and peer requests, from
/// `open` through waiting for turns and `finish`. Keep the snapshots and receipts across
/// restarts so a repeat request can only touch the conversations selected on its first run.
pub(crate) struct CleanupOperation {
    snapshot: PathBuf,
    ids: Vec<String>,
    completed: bool,
}

impl CleanupOperation {
    #[cfg(test)]
    pub(crate) fn open(store: &Store, initiator: &str, id: &str) -> Result<Self, String> {
        Self::open_at(store, initiator, operation_id(id)?, None)
    }

    fn open_at(
        store: &Store,
        initiator: &str,
        operation: Uuid,
        cutoff: Option<u64>,
    ) -> Result<Self, String> {
        Self::open_matching(store, initiator, operation, |meta| {
            cutoff.is_none_or(|time| meta.mirrored_at.unwrap_or(meta.created) <= time)
        })
    }

    fn open_matching(
        store: &Store,
        initiator: &str,
        operation: Uuid,
        includes: impl Fn(&ConversationMeta) -> bool,
    ) -> Result<Self, String> {
        let snapshot = operation_path(store, initiator, operation)?;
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
                let mut ids: Vec<String> = store
                    .list()
                    .into_iter()
                    .filter(includes)
                    .map(|meta| meta.id)
                    .collect();
                ids.sort_unstable();
                ids.dedup();
                write(&snapshot, &ids)?;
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
        // Before the receipt: after a crash here the next attempt does it again.
        if let Some(data) = store.dir().parent() { self.ids.iter().for_each(|id| crate::own_files::forget_conversation(data, id)); }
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

    struct TestUi(Mutex<Vec<String>>);

    impl crate::engine::Ui for TestUi {
        fn event(&self, _: &store::Event) {}
        fn turn(&self, _: crate::engine::TurnState) {}
        fn activity(&self, _: &crate::engine::AgentActivity) {}
        fn conversations_cleared(&self, ids: &[String]) {
            self.0.lock().unwrap().extend_from_slice(ids);
        }
    }

    fn link(dir: &Path) -> Link {
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        Link::open(dir, port, Arc::new(|_| Ok(()))).unwrap()
    }

    async fn wait_for_packet(
        link: &Link,
        kind: &str,
        mut pump: impl std::ops::AsyncFnMut(),
    ) -> PeerPacket {
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                if let Some(packet) = link
                    .inbox()
                    .into_iter()
                    .find(|packet| packet.payload["kind"] == kind)
                {
                    return packet;
                }
                pump().await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("paired loopback transport delivered the cleanup control")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn linked_cleanup_waits_for_the_offline_peer_and_retires_only_on_application_receipt() {
        let temp = TempStore::new();
        let dir = temp.0.dir();
        let source = Arc::new(
            Engine::open(
                &dir.join("source"),
                Arc::new(TestUi(Mutex::new(vec![]))),
                Box::new(drop),
            )
            .unwrap(),
        );
        let ui = Arc::new(TestUi(Mutex::new(vec![])));
        let receiver =
            Arc::new(Engine::open(&dir.join("receiver"), ui.clone(), Box::new(drop)).unwrap());
        let left = link(&dir.join("source-link"));
        let right = link(&dir.join("receiver-link"));
        left.set_enabled(true).unwrap();
        right.set_enabled(true).unwrap();
        let code = left.begin_pairing().unwrap();
        right
            .join(&format!("127.0.0.1:{}", left.status().port), &code.code)
            .await
            .unwrap();
        right.set_enabled(false).unwrap();

        let source_old = source.store.create("Old source").unwrap();
        let remote_old = receiver.store.create("Old receiver").unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let preview = prepare(&source.store, OPERATION, left.cleanup_targets()).unwrap();
        assert_eq!(preview.peers[0].id, right.node_id());
        // A second prepare for this operation cannot expand the confirmed target list.
        assert_eq!(
            prepare(&source.store, OPERATION, vec![]).unwrap().peers[0].id,
            right.node_id()
        );
        assert_eq!(confirm(&source, Some(OPERATION.into())).await.unwrap(), 1);
        assert!(source.store.meta(&source_old.id).is_err());
        let local =
            operation_path(&source.store, "local", operation_id(OPERATION).unwrap()).unwrap();
        let outgoing = local.with_extension("outgoing");
        send_outgoing(&source, &outgoing, Some(&left))
            .await
            .unwrap();
        assert!(outgoing.is_file());
        assert!(receiver.store.meta(&remote_old.id).is_ok());

        tokio::time::sleep(Duration::from_millis(10)).await;
        let remote_new = receiver.store.create("Created after confirmation").unwrap();
        right.set_enabled(true).unwrap();
        let request = wait_for_packet(&right, REQUEST_KIND, async || {
            send_outgoing(&source, &outgoing, Some(&left))
                .await
                .unwrap()
        })
        .await;
        receive(&receiver.store, &right, &request).unwrap();
        let incoming = pending_paths(&receiver.store, "incoming");
        assert_eq!(incoming.len(), 1);
        assert!(
            outgoing.is_file(),
            "a transport ACK is not an application receipt"
        );
        assert!(receiver.store.meta(&remote_old.id).is_ok());

        apply_incoming(&receiver, &right, &incoming[0])
            .await
            .unwrap();
        assert!(receiver.store.meta(&remote_old.id).is_err());
        assert!(receiver.store.meta(&remote_new.id).is_ok());
        assert_eq!(*ui.0.lock().unwrap(), vec![remote_old.id]);
        let receipt = wait_for_packet(&left, RECEIPT_KIND, async || {}).await;
        receive(&source.store, &left, &receipt).unwrap();
        assert!(!outgoing.exists());

        let after = receiver
            .store
            .create("Created after the successful cleanup")
            .unwrap();
        receive(&receiver.store, &right, &request).unwrap();
        apply_incoming(&receiver, &right, &incoming[0])
            .await
            .unwrap();
        assert!(receiver.store.meta(&after.id).is_ok());
        assert_eq!(ui.0.lock().unwrap().len(), 1);
        right.unpair(&left.node_id()).unwrap();
        receive(&receiver.store, &right, &request).unwrap();
        assert!(pending_paths(&receiver.store, "incoming").is_empty());

        right.stop();
        left.stop();
    }

    #[tokio::test]
    async fn startup_retries_confirmed_cleanup_but_leaves_unconfirmed_previews_alone() {
        let temp = TempStore::new();
        let ui = Arc::new(TestUi(Mutex::new(vec![])));
        let engine = Arc::new(Engine::open(temp.0.dir(), ui.clone(), Box::new(drop)).unwrap());
        let original = engine.store.create("Conversation at confirmation").unwrap();
        prepare(&engine.store, OPERATION, Vec::new()).unwrap();
        poll(&engine, None).await;
        assert!(engine.store.meta(&original.id).is_ok());

        let id = operation_id(OPERATION).unwrap();
        let snapshot = confirm_plan(&engine.store, id, true).unwrap();
        assert_eq!(snapshot.ids(), std::slice::from_ref(&original.id));
        drop(snapshot);
        let new = engine
            .store
            .create("Conversation created after the interrupted run")
            .unwrap();

        poll(&engine, None).await;
        assert!(engine.store.meta(&original.id).is_err());
        assert!(engine.store.meta(&new.id).is_ok());
        assert_eq!(*ui.0.lock().unwrap(), vec![original.id]);
        assert!(pending_paths(&engine.store, "outgoing").is_empty());
    }

    #[test]
    fn outbound_sweep_removes_only_the_old_copy_that_arrived_during_reconnect() {
        let temp = TempStore::new();
        let store = &temp.0;
        let old_copy = store.create_mirror("Late old copy", 80).unwrap();
        let fresh_copy = store.create_mirror("New copy", 120).unwrap();
        let unrelated_copy = store.create_mirror("Other owner", 70).unwrap();
        let target = CleanupTarget {
            id: "target-node".into(),
            name: "Target".into(),
            binding: "pairing".into(),
        };
        let owner_of = |id: &str| {
            Some(
                if id == unrelated_copy.id {
                    "other-node"
                } else {
                    "target-node"
                }
                .into(),
            )
        };
        let id = operation_id(OPERATION).unwrap();
        let (mut operation, cutoff) = late_mirror_sweep(store, id, &target, 100, owner_of).unwrap();
        assert_eq!(cutoff, 100);
        assert_eq!(operation.ids(), std::slice::from_ref(&old_copy.id));
        operation.finish(store).unwrap();
        let (replayed, cutoff) = late_mirror_sweep(store, id, &target, 125, owner_of).unwrap();
        assert_eq!(cutoff, 100);
        assert_eq!(replayed.completed(), Some(1));
        assert!(store.meta(&old_copy.id).is_err());
        assert!(store.meta(&fresh_copy.id).is_ok());
        assert!(store.meta(&unrelated_copy.id).is_ok());
        assert!(admit_mirror(store, &target.id, 90, || panic!(
            "the cutoff fenced later replay"
        ))
        .unwrap()
        .is_none());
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
