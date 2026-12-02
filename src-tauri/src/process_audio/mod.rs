//! Memory-only visualization of the current Windows application's rendered audio.
#[cfg(any(windows, test))]
mod core;
#[cfg(any(windows, test))]
mod native;
#[cfg(any(windows, test))]
mod spectrum;
use serde::Serialize;
use tauri::{Manager, State};
#[cfg(windows)]
use {std::sync::Arc, tauri::Emitter};
#[cfg(windows)]
const EVENT: &str = "consilium://app-audio";
#[cfg(windows)]
pub struct AudioService(Arc<core::Service>);
#[cfg(not(windows))]
pub struct AudioService;
#[cfg(windows)]
struct Shutdown(Arc<core::Service>);
#[cfg(windows)]
impl tauri::Resource for Shutdown {}
#[cfg(windows)]
impl Drop for Shutdown {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lease {
    lease_id: String,
    band_count: usize,
    sample_rate: u32,
    source: &'static str,
}
#[cfg(windows)]
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    lease_id: String,
    state: &'static str,
    bands: [f32; spectrum::BANDS],
    peak: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}
#[cfg(windows)]
impl From<core::Frame> for Frame {
    fn from(frame: core::Frame) -> Self {
        Self {
            lease_id: frame.lease_id,
            state: frame.state,
            bands: frame.bands,
            peak: frame.peak,
            error: frame.error,
        }
    }
}
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::<tauri::Wry, ()>::new("app-audio-visualizer")
        .setup(|app, _| {
            #[cfg(windows)]
            {
                let service = Arc::new(core::Service::new(uuid::Uuid::new_v4().to_string()));
                app.manage(AudioService(service.clone()));
                app.resources_table().add(Shutdown(service));
            }
            #[cfg(not(windows))]
            app.manage(AudioService);
            Ok(())
        })
        .build()
}
#[tauri::command]
pub async fn start_app_audio_visualizer(
    app: tauri::AppHandle,
    service: State<'_, AudioService>,
) -> Result<Lease, String> {
    #[cfg(not(windows))]
    {
        let _ = (app, service);
        Err("App-process audio visualization is not supported on this platform".into())
    }
    #[cfg(windows)]
    {
        let service = service.0.clone();
        let sink: core::Sink = Arc::new(move |frame| {
            let _ = app.emit(EVENT, Frame::from(frame));
        });
        let lease_id = tauri::async_runtime::spawn_blocking(move || service.start(sink))
            .await
            .map_err(|_| "Audio visualizer startup worker failed".to_string())??;
        Ok(Lease {
            lease_id,
            band_count: spectrum::BANDS,
            sample_rate: spectrum::RATE,
            source: "app-process-tree",
        })
    }
}
#[tauri::command]
pub async fn stop_app_audio_visualizer(
    service: State<'_, AudioService>,
    lease_id: String,
) -> Result<bool, String> {
    #[cfg(not(windows))]
    {
        let _ = (service, lease_id);
        Ok(false)
    }
    #[cfg(windows)]
    {
        let service = service.0.clone();
        tauri::async_runtime::spawn_blocking(move || service.stop(&lease_id))
            .await
            .map_err(|_| "Audio visualizer shutdown worker failed".to_string())
    }
}
