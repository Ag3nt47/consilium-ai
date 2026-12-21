//! Optional speech on an explicitly selected paired computer. Requests and audio use the live
//! authenticated PeerLink session, with no durable text/audio queue and no provider credentials.

use crate::peer_protocol::PeerPacket;
use crate::voice_packs::{VoiceProfile, MAX_AUDIO};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

const CHUNK_BYTES: usize = 128 * 1024;
const MAX_REQUEST_AGE: u64 = 60_000;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);
const ACK_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_HOSTED: usize = 4;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Frame {
    Request {
        request_id: String,
        voice_id: String,
        text: String,
    },
    Chunk {
        request_id: String,
        index: usize,
        total_bytes: usize,
        data: String,
    },
    Ack {
        request_id: String,
        index: usize,
    },
    Error {
        request_id: String,
        message: String,
    },
    Cancel {
        request_id: String,
    },
}

impl Frame {
    fn request_id(&self) -> &str {
        match self {
            Self::Request { request_id, .. }
            | Self::Chunk { request_id, .. }
            | Self::Ack { request_id, .. }
            | Self::Error { request_id, .. }
            | Self::Cancel { request_id } => request_id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Route {
    node: String,
    generation: u64,
    request_id: String,
}

#[derive(Serialize)]
pub(crate) struct PeerVoice {
    pub(crate) id: String,
    name: String,
    lang: String,
    computer: String,
}

fn valid_voice_id(id: &str) -> bool {
    let valid_component = |part: &str| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    id.len() <= 120
        && id
            .split_once('/')
            .is_some_and(|(engine, voice)| valid_component(engine) && valid_component(voice))
}

pub(crate) fn valid_profile(profile: &VoiceProfile) -> bool {
    valid_voice_id(&profile.id)
        && !profile.name.trim().is_empty()
        && profile.name.len() <= 120
        && !profile.name.chars().any(char::is_control)
        && !profile.lang.trim().is_empty()
        && profile.lang.len() <= 40
        && !profile.lang.chars().any(char::is_control)
}

pub(crate) fn selection(id: &str) -> Option<(&str, &str)> {
    let (node, voice) = id.strip_prefix("peer:")?.split_once(':')?;
    (!node.is_empty()
        && node.len() <= 64
        && node
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && valid_voice_id(voice))
    .then_some((node, voice))
}

pub(crate) fn available_voices() -> Vec<PeerVoice> {
    let Some(link) = crate::link_handle().filter(|link| link.enabled()) else {
        return Vec::new();
    };
    let capabilities = crate::peer_sync::peer_voice_capabilities();
    let mut peers = link.enabled_peer_names();
    peers.sort();
    peers
        .into_iter()
        .filter(|(node, _)| link.voice_session(node).is_some())
        .filter_map(|(node, computer)| {
            capabilities
                .get(&node)
                .map(|voices| (node, computer, voices))
        })
        .flat_map(|(node, computer, voices)| {
            voices.iter().map(move |voice| PeerVoice {
                id: format!("peer:{node}:{}", voice.id),
                name: voice.name.clone(),
                lang: voice.lang.clone(),
                computer: computer.clone(),
            })
        })
        .collect()
}

struct AudioAssembly {
    audio: Vec<u8>,
    total_bytes: Option<usize>,
    next: usize,
}

impl AudioAssembly {
    fn new() -> Self {
        Self {
            audio: Vec::new(),
            total_bytes: None,
            next: 0,
        }
    }

    fn add(&mut self, index: usize, total_bytes: usize, data: &str) -> Result<bool, String> {
        let invalid = || "The paired voice host sent an invalid audio chunk.".to_string();
        if index != self.next
            || !(44..=MAX_AUDIO).contains(&total_bytes)
            || self.total_bytes.is_some_and(|size| size != total_bytes)
            || data.len() > CHUNK_BYTES.div_ceil(3) * 4
            || self.audio.len() >= total_bytes
        {
            return Err(invalid());
        }
        let bytes = STANDARD.decode(data).map_err(|_| invalid())?;
        if bytes.len() != CHUNK_BYTES.min(total_bytes - self.audio.len()) {
            return Err(invalid());
        }
        self.total_bytes = Some(total_bytes);
        self.audio.extend_from_slice(&bytes);
        self.next += 1;
        let done = self.audio.len() == total_bytes;
        if done && !valid_wav(&self.audio) {
            return Err("The paired voice host returned invalid WAV audio.".into());
        }
        Ok(done)
    }
}

fn valid_wav(audio: &[u8]) -> bool {
    (44..=MAX_AUDIO).contains(&audio.len())
        && audio.starts_with(b"RIFF")
        && audio.get(8..12) == Some(b"WAVE".as_slice())
}

struct Waiting {
    audio: AudioAssembly,
    result: oneshot::Sender<Result<Vec<u8>, String>>,
}

struct Hosted {
    cancel: CancellationToken,
    ack: Option<(usize, oneshot::Sender<()>)>,
}

fn waiting() -> &'static Mutex<HashMap<Route, Waiting>> {
    static WAITING: OnceLock<Mutex<HashMap<Route, Waiting>>> = OnceLock::new();
    WAITING.get_or_init(Default::default)
}

fn hosted() -> &'static Mutex<HashMap<Route, Hosted>> {
    static HOSTED: OnceLock<Mutex<HashMap<Route, Hosted>>> = OnceLock::new();
    HOSTED.get_or_init(Default::default)
}

fn send(route: &Route, frame: Frame) -> Result<(), String> {
    let link = crate::link_handle().ok_or("No paired computers are available.")?;
    let payload = serde_json::to_value(frame).map_err(|error| error.to_string())?;
    link.send_voice_frame(&route.node, route.generation, payload)
}

async fn session_ended(route: &Route) {
    loop {
        if !crate::link_handle().is_some_and(|link| {
            link.enabled() && link.voice_session(&route.node) == Some(route.generation)
        }) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub(crate) async fn run(
    selection_id: &str,
    text: &str,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, String> {
    let (node, voice_id) = selection(selection_id).ok_or("Invalid paired voice selection.")?;
    let link = crate::link_handle().ok_or("No paired computers are available.")?;
    let generation = link
        .voice_session(node)
        .ok_or("The paired voice computer is disconnected.")?;
    if !available_voices()
        .iter()
        .any(|profile| profile.id == selection_id)
    {
        return Err("The paired computer no longer advertises this local voice.".into());
    }
    if cancel.is_cancelled() {
        return Err("Speech cancelled.".into());
    }
    let route = Route {
        node: node.to_string(),
        generation,
        request_id: uuid::Uuid::new_v4().to_string(),
    };
    let (sender, receiver) = oneshot::channel();
    waiting().lock().unwrap().insert(
        route.clone(),
        Waiting {
            audio: AudioAssembly::new(),
            result: sender,
        },
    );
    if let Err(error) = send(
        &route,
        Frame::Request {
            request_id: route.request_id.clone(),
            voice_id: voice_id.to_string(),
            text: text.to_string(),
        },
    ) {
        waiting().lock().unwrap().remove(&route);
        return Err(error);
    }
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err("Speech cancelled.".into()),
        _ = session_ended(&route) => Err("The paired voice session ended.".into()),
        _ = tokio::time::sleep(TRANSFER_TIMEOUT) => Err("The paired voice host timed out.".into()),
        result = receiver => result.unwrap_or_else(|_| Err("The paired voice host stopped replying.".into())),
    };
    waiting().lock().unwrap().remove(&route);
    if result.is_err() {
        let _ = send(
            &route,
            Frame::Cancel {
                request_id: route.request_id.clone(),
            },
        );
    }
    result
}

pub(crate) fn stop_hosted() {
    stop_sharing(hosted(), send_error);
}

fn stop_sharing(
    requests: &Mutex<HashMap<Route, Hosted>>,
    mut notify: impl FnMut(&Route, &str) -> Result<(), String>,
) {
    // Keep each entry until its worker finishes cleanup. The worker suppresses errors for
    // cancelled requests, so notify only the callers we cancel here, after releasing the lock.
    let mut cancelled = Vec::new();
    {
        let active = requests.lock().unwrap();
        for (route, request) in active.iter() {
            if !request.cancel.is_cancelled() {
                request.cancel.cancel();
                cancelled.push(route.clone());
            }
        }
    }
    for route in cancelled {
        let _ = notify(&route, "The paired computer stopped sharing local voices.");
    }
}

fn start_hosted(route: Route, voice_id: String, text: String) {
    if !valid_voice_id(&voice_id) || text.trim().is_empty() || text.len() > 4_000 {
        return;
    }
    let cancel = CancellationToken::new();
    {
        let mut active = hosted().lock().unwrap();
        if active.contains_key(&route) {
            return;
        }
        if active.len() >= MAX_HOSTED {
            drop(active);
            let _ = send_error(&route, "The paired voice engine is busy.");
            return;
        }
        active.insert(
            route.clone(),
            Hosted {
                cancel: cancel.clone(),
                ack: None,
            },
        );
    }
    tauri::async_runtime::spawn(async move {
        let done = CancellationToken::new();
        let work = async {
            let outcome = async {
                let audio =
                    crate::voice_packs::synthesize_hosted(voice_id, text, cancel.clone()).await?;
                if !valid_wav(&audio) {
                    return Err("The local voice engine returned invalid WAV audio.".into());
                }
                send_audio(&route, &audio, &cancel).await
            }
            .await;
            done.cancel();
            outcome
        };
        // Cancel the engine via its original token and await its cleanup: dropping the
        // synthesis future would leave a registered SPEAKING entry behind.
        let monitor = async {
            tokio::select! {
                _ = done.cancelled() => {},
                _ = session_ended(&route) => cancel.cancel(),
                _ = tokio::time::sleep(TRANSFER_TIMEOUT) => cancel.cancel(),
            }
        };
        let (outcome, ()) = tokio::join!(work, monitor);
        hosted().lock().unwrap().remove(&route);
        if let Err(error) = outcome {
            if !cancel.is_cancelled() {
                let _ = send_error(&route, &error);
            }
        }
    });
}

fn send_error(route: &Route, error: &str) -> Result<(), String> {
    send(
        route,
        Frame::Error {
            request_id: route.request_id.clone(),
            message: crate::redact::scrub(error).chars().take(250).collect(),
        },
    )
}

async fn send_audio(route: &Route, audio: &[u8], cancel: &CancellationToken) -> Result<(), String> {
    // Only one chunk is queued to a peer at a time. The exact matching acknowledgement applies
    // backpressure and keeps a slow or disconnected link from accumulating megabytes of audio.
    for (index, chunk) in audio.chunks(CHUNK_BYTES).enumerate() {
        if cancel.is_cancelled() {
            return Err("Speech cancelled.".into());
        }
        let (sender, receiver) = oneshot::channel();
        {
            let mut active = hosted().lock().unwrap();
            let request = active.get_mut(route).ok_or("Speech cancelled.")?;
            request.ack = Some((index, sender));
        }
        send(
            route,
            Frame::Chunk {
                request_id: route.request_id.clone(),
                index,
                total_bytes: audio.len(),
                data: STANDARD.encode(chunk),
            },
        )?;
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("Speech cancelled.".into()),
            response = tokio::time::timeout(ACK_TIMEOUT, receiver) => {
                if !matches!(response, Ok(Ok(()))) {
                    return Err("The paired voice audio transfer timed out.".into());
                }
            }
        }
    }
    Ok(())
}

fn receive_chunk(route: &Route, index: usize, total_bytes: usize, data: &str) {
    let (complete, acknowledge) = {
        let mut pending = waiting().lock().unwrap();
        let Some(request) = pending.get_mut(route) else {
            return;
        };
        if index < request.audio.next {
            // A repeated chunk cannot append or complete speech twice.
            return;
        }
        match request.audio.add(index, total_bytes, data) {
            Ok(false) => (None, true),
            Ok(true) => (
                pending
                    .remove(route)
                    .map(|request| (request.result, Ok(request.audio.audio))),
                true,
            ),
            Err(error) => (
                pending
                    .remove(route)
                    .map(|request| (request.result, Err(error))),
                false,
            ),
        }
    };
    if acknowledge {
        let _ = send(
            route,
            Frame::Ack {
                request_id: route.request_id.clone(),
                index,
            },
        );
    }
    if let Some((sender, result)) = complete {
        let _ = sender.send(result);
    }
}

pub(crate) fn take_packet(packet: &PeerPacket, generation: u64) {
    // A connection never replays voice frames after a reconnect. Any delayed request expires;
    // chunks, cancellation and acknowledgments are matched to the exact original connection.
    if packet.timestamp_ms.abs_diff(crate::store::now_ms()) > MAX_REQUEST_AGE {
        return;
    }
    let Ok(frame) = serde_json::from_value::<Frame>(packet.payload.clone()) else {
        return;
    };
    if uuid::Uuid::parse_str(frame.request_id()).is_err() {
        return;
    }
    let route = Route {
        node: packet.node_id.clone(),
        generation,
        request_id: frame.request_id().to_string(),
    };
    match frame {
        Frame::Request { voice_id, text, .. } => start_hosted(route, voice_id, text),
        Frame::Chunk {
            index,
            total_bytes,
            data,
            ..
        } => receive_chunk(&route, index, total_bytes, &data),
        Frame::Ack { index, .. } => {
            let mut active = hosted().lock().unwrap();
            if let Some(request) = active.get_mut(&route) {
                if request
                    .ack
                    .as_ref()
                    .is_some_and(|(expected, _)| *expected == index)
                {
                    if let Some((_, sender)) = request.ack.take() {
                        let _ = sender.send(());
                    }
                }
            }
        }
        Frame::Error { message, .. } => {
            if let Some(request) = waiting().lock().unwrap().remove(&route) {
                let _ = request
                    .result
                    .send(Err(message.chars().take(250).collect()));
            }
        }
        Frame::Cancel { .. } => {
            if let Some(request) = hosted().lock().unwrap().get(&route) {
                request.cancel.cancel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_test_key() -> Vec<u8> {
        uuid::Uuid::new_v4()
            .as_bytes()
            .iter()
            .chain(uuid::Uuid::new_v4().as_bytes())
            .copied()
            .collect()
    }

    fn wav(size: usize) -> Vec<u8> {
        let mut audio = vec![0; size];
        audio[..4].copy_from_slice(b"RIFF");
        audio[8..12].copy_from_slice(b"WAVE");
        audio
    }

    #[test]
    fn explicit_selection_cannot_be_confused_with_a_local_id() {
        assert_eq!(
            selection("peer:node-one:kokoro/af_heart"),
            Some(("node-one", "kokoro/af_heart"))
        );
        assert_eq!(selection("kokoro/af_heart"), None);
        assert_eq!(selection("peer:node one:kokoro/af_heart"), None);
        assert_eq!(selection("peer:node-one:../bad voice"), None);
    }

    #[test]
    fn audio_assembly_requires_exact_bounded_order_and_wav() {
        let audio = wav(CHUNK_BYTES + 17);
        let mut assembly = AudioAssembly::new();
        assert!(!assembly
            .add(0, audio.len(), &STANDARD.encode(&audio[..CHUNK_BYTES]))
            .unwrap());
        assert!(assembly
            .add(1, audio.len(), &STANDARD.encode(&audio[CHUNK_BYTES..]))
            .unwrap());
        assert_eq!(assembly.audio, audio);

        let mut invalid = AudioAssembly::new();
        assert!(invalid.add(1, audio.len(), "A").is_err());
        assert!(invalid.add(0, MAX_AUDIO + 1, "A").is_err());
        assert!(invalid.add(0, 44, &STANDARD.encode([0; 44])).is_err());
        assert!(invalid.add(0, 65, &STANDARD.encode([0; 44])).is_err());
    }

    #[test]
    fn audio_chunk_fits_authenticated_packet_budget() {
        let frame = Frame::Chunk {
            request_id: uuid::Uuid::new_v4().to_string(),
            index: 0,
            total_bytes: MAX_AUDIO,
            data: STANDARD.encode(vec![0; CHUNK_BYTES]),
        };
        let json = serde_json::to_value(frame).unwrap();
        let key = random_test_key();
        let packet = PeerPacket::signed(
            "node-voice",
            1,
            crate::peer_protocol::PacketKind::Voice,
            1,
            json,
            &key,
        )
        .unwrap();
        assert!(serde_json::to_vec(&packet).unwrap().len() < crate::peer_protocol::MAX_FRAME_BYTES);
        assert!(packet.validate("node-voice", &key, 1).is_ok());
    }

    #[test]
    fn only_exact_route_can_complete_audio_and_duplicate_chunk_cannot_append() {
        let route = Route {
            node: "node-voice".into(),
            generation: 3,
            request_id: uuid::Uuid::new_v4().to_string(),
        };
        let (sender, mut receiver) = oneshot::channel();
        waiting().lock().unwrap().insert(
            route.clone(),
            Waiting {
                audio: AudioAssembly::new(),
                result: sender,
            },
        );
        let audio = wav(CHUNK_BYTES + 25);
        let chunk = STANDARD.encode(&audio[..CHUNK_BYTES]);
        let mut wrong_peer = route.clone();
        wrong_peer.node = "node-other".into();
        receive_chunk(&wrong_peer, 0, audio.len(), &chunk);
        let mut wrong_session = route.clone();
        wrong_session.generation += 1;
        receive_chunk(&wrong_session, 0, audio.len(), &chunk);
        assert_eq!(waiting().lock().unwrap()[&route].audio.audio.len(), 0);
        receive_chunk(&route, 0, audio.len(), &chunk);
        receive_chunk(&route, 0, audio.len(), &chunk);
        assert_eq!(
            waiting().lock().unwrap()[&route].audio.audio.len(),
            CHUNK_BYTES
        );
        receive_chunk(
            &route,
            1,
            audio.len(),
            &STANDARD.encode(&audio[CHUNK_BYTES..]),
        );
        assert_eq!(receiver.try_recv().unwrap().unwrap(), audio);
        assert!(!waiting().lock().unwrap().contains_key(&route));
    }

    #[test]
    fn disabling_sharing_notifies_only_newly_cancelled_routes_once() {
        let route = Route {
            node: "node-one".into(),
            generation: 2,
            request_id: uuid::Uuid::new_v4().to_string(),
        };
        let previous = Route {
            generation: 1,
            ..route.clone()
        };
        let cancel = CancellationToken::new();
        let already_cancelled = CancellationToken::new();
        already_cancelled.cancel();
        let requests = Mutex::new(HashMap::from([
            (
                route.clone(),
                Hosted {
                    cancel: cancel.clone(),
                    ack: None,
                },
            ),
            (
                previous,
                Hosted {
                    cancel: already_cancelled,
                    ack: None,
                },
            ),
        ]));
        let mut notifications = Vec::new();
        for _ in 0..2 {
            stop_sharing(&requests, |target, message| {
                assert!(requests.try_lock().is_ok());
                assert!(cancel.is_cancelled());
                notifications.push((target.clone(), message.to_owned()));
                Ok(())
            });
        }
        assert_eq!(
            notifications,
            vec![(
                route,
                "The paired computer stopped sharing local voices.".into()
            )]
        );
        assert_eq!(requests.lock().unwrap().len(), 2);
    }

    #[test]
    fn acknowledgement_and_cancellation_are_exact_peer_and_session_scoped() {
        let route = Route {
            node: "node-one".into(),
            generation: 2,
            request_id: uuid::Uuid::new_v4().to_string(),
        };
        let cancel = CancellationToken::new();
        let (sender, mut ack) = oneshot::channel();
        hosted().lock().unwrap().insert(
            route.clone(),
            Hosted {
                cancel: cancel.clone(),
                ack: Some((3, sender)),
            },
        );
        let key = random_test_key();
        let packet = |node: &str, frame| {
            PeerPacket::signed(
                node,
                crate::store::now_ms(),
                crate::peer_protocol::PacketKind::Voice,
                1,
                serde_json::to_value(frame).unwrap(),
                &key,
            )
            .unwrap()
        };
        let acknowledge = |index| Frame::Ack {
            request_id: route.request_id.clone(),
            index,
        };
        let cancellation = || Frame::Cancel {
            request_id: route.request_id.clone(),
        };
        take_packet(&packet("node-two", acknowledge(3)), 2);
        take_packet(&packet("node-one", acknowledge(3)), 1);
        take_packet(&packet("node-one", acknowledge(2)), 2);
        assert!(matches!(
            ack.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        take_packet(&packet("node-one", acknowledge(3)), 2);
        assert_eq!(ack.try_recv(), Ok(()));
        take_packet(&packet("node-two", cancellation()), 2);
        take_packet(&packet("node-one", cancellation()), 1);
        assert!(!cancel.is_cancelled());
        take_packet(&packet("node-one", cancellation()), 2);
        assert!(cancel.is_cancelled());
        hosted().lock().unwrap().remove(&route);
    }
}
