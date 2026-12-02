use super::spectrum::{Spectrum, BANDS};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc, Mutex, MutexGuard,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Frame {
    pub lease_id: String,
    pub state: &'static str,
    pub bands: [f32; BANDS],
    pub peak: f32,
    pub error: Option<String>,
}
pub type Sink = Arc<dyn Fn(Frame) + Send + Sync>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
type Driver = fn(&mut Context) -> Result<(), String>;
struct Active {
    id: String,
    generation: u64,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    sink: Sink,
}
impl Active {
    fn finish(mut self, announce: bool) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if announce {
            (self.sink)(Frame {
                lease_id: self.id,
                state: "stopped",
                bands: [0.0; BANDS],
                peak: 0.0,
                error: None,
            });
        }
    }
}
struct State {
    sequence: u64,
    active: Option<Active>,
}
pub struct Service {
    session: String,
    starts: Mutex<()>,
    state: Mutex<State>,
    fence: Arc<AtomicU64>,
    closed: AtomicBool,
    driver: Driver,
}
impl Service {
    pub fn new(session: String) -> Self {
        Self {
            session,
            starts: Mutex::new(()),
            state: Mutex::new(State {
                sequence: 0,
                active: None,
            }),
            fence: Arc::new(AtomicU64::new(0)),
            closed: AtomicBool::new(false),
            driver: super::native::capture,
        }
    }
    #[cfg(test)]
    fn with_driver(driver: Driver) -> Self {
        let mut service = Self::new("test".into());
        service.driver = driver;
        service
    }
    pub fn start(&self, sink: Sink) -> Result<String, String> {
        let _serial = lock(&self.starts);
        let (id, generation, stop, result, previous) = {
            let mut state = lock(&self.state);
            if self.closed.load(Ordering::Acquire) {
                return Err("Audio visualizer is shutting down".into());
            }
            state.sequence = state
                .sequence
                .checked_add(1)
                .ok_or("Audio lease sequence exhausted")?;
            let generation = state.sequence;
            let id = format!("{}:{generation}", self.session);
            let stop = Arc::new(AtomicBool::new(false));
            let result = Arc::new(Mutex::new(None));
            self.fence.store(generation, Ordering::Release);
            let previous = state.active.replace(Active {
                id: id.clone(),
                generation,
                stop: stop.clone(),
                worker: None,
                sink: sink.clone(),
            });
            (id, generation, stop, result, previous)
        };
        if let Some(previous) = previous {
            previous.finish(true);
        }
        if !self.current(&id, generation) || stop.load(Ordering::Acquire) {
            return Err("Audio visualizer startup cancelled".into());
        }
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let driver = self.driver;
        let mut context = Context::new(
            id.clone(),
            generation,
            stop.clone(),
            self.fence.clone(),
            sink,
            ready_tx,
        );
        let result_for_worker = result.clone();
        let worker = match thread::Builder::new()
            .name("app-audio-capture".into())
            .spawn(move || {
                let outcome =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| driver(&mut context)))
                        .unwrap_or_else(|_| {
                            Err("Native audio capture failed inside its worker".into())
                        });
                let outcome = context.callback_error.take().map_or(outcome, Err);
                *lock(&result_for_worker) = Some(outcome.clone());
                if let Some(ready) = context.ready.take() {
                    let message = outcome
                        .clone()
                        .and_then(|_| Err("Audio visualizer startup cancelled".into()));
                    let _ = ready.send(message);
                }
                if let Err(error) = outcome {
                    context.emit_failure(error);
                }
                let _ = context.fence.compare_exchange(
                    generation,
                    0,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }) {
            Ok(worker) => worker,
            Err(error) => {
                if let Some(active) = self.take(&id) {
                    active.finish(false);
                }
                return Err(format!(
                    "Couldn't start the audio visualizer worker: {error}"
                ));
            }
        };
        let mut worker = Some(worker);
        {
            let mut state = lock(&self.state);
            if let Some(active) = state.active.as_mut().filter(|active| active.id == id) {
                active.worker = worker.take();
            }
        }
        if let Some(worker) = worker {
            stop.store(true, Ordering::Release);
            let _ = worker.join();
            return Err("Audio visualizer startup cancelled".into());
        }
        let ready = ready_rx
            .recv_timeout(Duration::from_secs(12))
            .map_err(|_| "Native audio activation did not complete".to_string())
            .and_then(|result| result);
        if let Err(error) = ready {
            if let Some(active) = self.take(&id) {
                active.finish(false);
            }
            return Err(error);
        }
        if !self.current(&id, generation) || stop.load(Ordering::Acquire) {
            let error = lock(&result)
                .as_ref()
                .and_then(|r| r.as_ref().err())
                .cloned()
                .unwrap_or_else(|| "Audio visualizer startup cancelled".into());
            if let Some(active) = self.take(&id) {
                active.finish(false);
            }
            return Err(error);
        }
        Ok(id)
    }
    fn current(&self, id: &str, generation: u64) -> bool {
        self.fence.load(Ordering::Acquire) == generation
            && lock(&self.state)
                .active
                .as_ref()
                .is_some_and(|active| active.id == id)
    }
    fn take(&self, id: &str) -> Option<Active> {
        let mut state = lock(&self.state);
        if !state.active.as_ref().is_some_and(|active| active.id == id) {
            return None;
        }
        let active = state.active.take()?;
        let _ =
            self.fence
                .compare_exchange(active.generation, 0, Ordering::AcqRel, Ordering::Acquire);
        active.stop.store(true, Ordering::Release);
        Some(active)
    }
    pub fn stop(&self, id: &str) -> bool {
        match self.take(id) {
            Some(active) => {
                active.finish(true);
                true
            }
            None => false,
        }
    }
    pub fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        let active = {
            let mut state = lock(&self.state);
            state.active.take()
        };
        if let Some(active) = active {
            let _ = self.fence.compare_exchange(
                active.generation,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            active.finish(false);
        }
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct Context {
    id: String,
    generation: u64,
    stop: Arc<AtomicBool>,
    fence: Arc<AtomicU64>,
    sink: Sink,
    ready: Option<mpsc::SyncSender<Result<(), String>>>,
    spectrum: Spectrum,
    last_emit: Instant,
    last_packet: Option<Instant>,
    peak: f32,
    pub callback_error: Option<String>,
}
impl Context {
    fn new(
        id: String,
        generation: u64,
        stop: Arc<AtomicBool>,
        fence: Arc<AtomicU64>,
        sink: Sink,
        ready: mpsc::SyncSender<Result<(), String>>,
    ) -> Self {
        Self {
            id,
            generation,
            stop,
            fence,
            sink,
            ready: Some(ready),
            spectrum: Spectrum::new(),
            last_emit: Instant::now(),
            last_packet: None,
            peak: 0.0,
            callback_error: None,
        }
    }
    pub fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.fence.load(Ordering::Acquire) != self.generation
    }
    pub fn activated(&mut self) {
        if let Some(ready) = self.ready.take() {
            let result = if self.cancelled() {
                Err("Audio visualizer startup cancelled".into())
            } else {
                Ok(())
            };
            let _ = ready.send(result);
        }
        self.emit("running", [0.0; BANDS], 0.0, None);
    }
    pub fn packet(&mut self, pcm: Option<&[i16]>, frames: usize, discontinuity: bool) {
        if self.cancelled() {
            return;
        }
        if discontinuity {
            self.spectrum.clear();
            self.peak = 0.0;
        }
        if let Some(pcm) = pcm {
            for frame in pcm.as_chunks::<2>().0 {
                self.spectrum.push(frame[0], frame[1]);
                self.peak = self
                    .peak
                    .max((f32::from(frame[0]) / 32768.0).abs())
                    .max((f32::from(frame[1]) / 32768.0).abs());
            }
        } else {
            for _ in 0..frames {
                self.spectrum.push(0, 0);
            }
        }
        self.last_packet = Some(Instant::now());
    }
    pub fn tick(&mut self) {
        if self.cancelled() || self.last_emit.elapsed() < Duration::from_millis(50) {
            return;
        }
        if self
            .last_packet
            .is_none_or(|packet| packet.elapsed() > Duration::from_millis(150))
        {
            self.spectrum.clear();
            self.peak = 0.0;
        }
        let bands = self.spectrum.bands();
        self.emit("running", bands, self.peak.clamp(0.0, 1.0), None);
        self.peak = 0.0;
        self.last_emit = Instant::now();
    }
    fn emit(&self, state: &'static str, bands: [f32; BANDS], peak: f32, error: Option<String>) {
        if !self.cancelled() {
            (self.sink)(Frame {
                lease_id: self.id.clone(),
                state,
                bands,
                peak,
                error,
            });
        }
    }
    fn emit_failure(&self, error: String) {
        if self.fence.load(Ordering::Acquire) == self.generation {
            (self.sink)(Frame {
                lease_id: self.id.clone(),
                state: "error",
                bands: [0.0; BANDS],
                peak: 0.0,
                error: Some(error),
            });
        }
    }
    pub fn callback_failed(&mut self) {
        self.callback_error = Some("Native audio callback could not be processed".into());
        self.stop.store(true, Ordering::Release);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn waiting(context: &mut Context) -> Result<(), String> {
        context.activated();
        while !context.cancelled() {
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    fn failed(_: &mut Context) -> Result<(), String> {
        Err("Process-loopback capture is unsupported".into())
    }
    #[test]
    fn stale_stop_cannot_cancel_the_newer_lease() {
        let service = Service::with_driver(waiting);
        let sink: Sink = Arc::new(|_| {});
        let first = service.start(sink.clone()).unwrap();
        let second = service.start(sink).unwrap();
        assert_ne!(first, second);
        assert!(!service.stop(&first));
        assert!(service.stop(&second));
        assert!(!service.stop(&second));
    }
    #[test]
    fn failed_start_releases_its_reservation_and_shutdown_is_final() {
        let service = Service::with_driver(failed);
        assert!(service
            .start(Arc::new(|_| {}))
            .unwrap_err()
            .contains("unsupported"));
        assert!(lock(&service.state).active.is_none());
        service.shutdown();
        assert!(service.start(Arc::new(|_| {})).is_err());
    }
    #[test]
    fn shutdown_cancels_a_running_capture_and_releases_the_worker() {
        let service = Service::with_driver(waiting);
        let id = service.start(Arc::new(|_| {})).unwrap();
        service.shutdown();
        assert!(!service.stop(&id));
        assert!(lock(&service.state).active.is_none());
    }
    #[test]
    fn an_old_generation_cannot_publish_into_a_new_capture() {
        let stop = Arc::new(AtomicBool::new(false));
        let fence = Arc::new(AtomicU64::new(2));
        let (events, receiver) = mpsc::channel();
        let (ready, _) = mpsc::sync_channel(1);
        let context = Context::new(
            "old:1".into(),
            1,
            stop,
            fence,
            Arc::new(move |event| {
                let _ = events.send(event);
            }),
            ready,
        );
        context.emit("running", [1.0; BANDS], 1.0, None);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn packets_report_real_peak_then_silence_and_callback_failure_is_terminal() {
        let (events, receiver) = mpsc::channel();
        let (ready, _) = mpsc::sync_channel(1);
        let mut context = Context::new(
            "test:1".into(),
            1,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(1)),
            Arc::new(move |event| {
                let _ = events.send(event);
            }),
            ready,
        );
        context.packet(Some(&[i16::MIN, i16::MAX]), 1, false);
        context.last_emit = Instant::now() - Duration::from_millis(80);
        context.tick();
        assert_eq!(receiver.recv().unwrap().peak, 1.0);
        context.packet(None, 4096, false);
        context.last_emit = Instant::now() - Duration::from_millis(80);
        context.tick();
        let silent = receiver.recv().unwrap();
        assert_eq!(silent.bands, [0.0; BANDS]);
        assert_eq!(silent.peak, 0.0);
        context.callback_failed();
        context.emit_failure("callback failed".into());
        let failed = receiver.recv().unwrap();
        assert_eq!(failed.state, "error");
        assert_eq!(failed.lease_id, "test:1");
        assert_eq!(failed.error.as_deref(), Some("callback failed"));
        assert_eq!(failed.bands, [0.0; BANDS]);
        assert!(context.cancelled());
    }
    static STARTING: AtomicBool = AtomicBool::new(false);
    fn activating(context: &mut Context) -> Result<(), String> {
        STARTING.store(true, Ordering::Release);
        while !context.cancelled() {
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    #[test]
    fn shutdown_interrupts_activation_without_waiting_for_ready() {
        STARTING.store(false, Ordering::Release);
        let service = Arc::new(Service::with_driver(activating));
        let starting = service.clone();
        let pending = thread::spawn(move || starting.start(Arc::new(|_| {})));
        let deadline = Instant::now() + Duration::from_secs(3);
        while !STARTING.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        service.shutdown();
        assert!(pending.join().unwrap().is_err());
        assert!(lock(&service.state).active.is_none());
    }
}
