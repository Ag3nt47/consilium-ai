//! Web pages in the project workspace, each in a web view of its own.
//!
//! A page in an iframe can refuse to be framed and loses its sign-in to third-party cookie rules.
//! Here every web pane is a real child web view laid over its place in the main window. The page
//! never gets anything from Consilium:
//!
//!  - Tauri refuses every command from an address that is not the app's own, and the app's
//!    capability names the main web view alone.
//!  - A pane can only move to `https` addresses that look public, so it cannot become one of the
//!    app's own pages (which would count as local). Private IP addresses and names such as `.local`
//!    are refused. Names are not looked up, so a public name that points to a private address is not
//!    caught, and what a page itself requests is left to the browser's own rules.
//!  - Camera, microphone, location and the like are refused. Every download asks where to save
//!    (`web_downloads`), and a file reaches a page only through the system's file picker.
//!
//! Sign-ins are kept on this computer in a profile for each pane's starting origin (WebView2,
//! macOS 14 and later). The pane and its sign-in popups use the same profile during redirects.
//! Older macOS uses its shared store. On Linux the page keeps its iframe.

use crate::web_downloads;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use tauri::webview::{NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl, WebviewWindowBuilder};

const NOTICE: &str = "web-pane";
const MAIN: &str = "main";
const MAX_PANES: usize = 24;
/// Windows a page opened itself, such as a sign-in. More than this is a page misbehaving.
const MAX_POPUPS: usize = 4;
pub(crate) const POPUP_PREFIX: &str = "web-popup-";

/// Run in every frame before page scripts. Block pasted and dropped files while
/// keeping text paste and in-page drags. Capture the browser methods up front.
const NO_DROPPED_FILES: &str = r#"(() => {
  const call = Function.prototype.call;
  const taken = (run) => call.bind(run);
  const getter = (type, name) => taken(Object.getOwnPropertyDescriptor(type.prototype, name).get);
  const dragged = getter(DragEvent, "dataTransfer"), pasted = getter(ClipboardEvent, "clipboardData");
  const types = getter(DataTransfer, "types"), files = getter(DataTransfer, "files");
  const effect = taken(Object.getOwnPropertyDescriptor(DataTransfer.prototype, "dropEffect").set);
  const refuse = taken(Event.prototype.preventDefault), stop = taken(Event.prototype.stopImmediatePropagation);
  const carriesFiles = (transfer) => {
    if (!transfer) return false;
    const selected = files(transfer);
    if (selected && selected.length) return true;
    const kinds = types(transfer);
    for (let i = 0; i < kinds.length; i++) {
      if (kinds[i] === "Files") return true;
    }
    return false;
  };
  const refuseFiles = (event, transfer, isDrag) => {
    if (!carriesFiles(transfer)) return;
    refuse(event);
    stop(event);
    if (isDrag) effect(transfer, "none");
  };
  for (const kind of ["dragenter", "dragover", "drop"]) {
    window.addEventListener(kind, (event) => refuseFiles(event, dragged(event), true), true);
  }
  window.addEventListener("paste", (event) => refuseFiles(event, pasted(event), false), true);
})();"#;

static NEXT: AtomicU32 = AtomicU32::new(1);
/// Pane address to the label of its web view. Labels are never reused, because a closing web view
/// keeps its label until the event loop has let go of it.
static PANES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// One pane is created or closed at a time, so two requests cannot both create it.
static CHANGING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where a pane is, in the page's own pixels, and how wide the page thinks the window is.
#[derive(Clone, Copy, Deserialize)]
pub struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    viewport: f64,
}

#[derive(Clone, Serialize)]
struct Notice {
    pane: String,
    kind: &'static str,
    url: String,
}

fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast()
        || ip.is_multicast() || a == 0 || (a == 100 && (64..128).contains(&b))
}

fn private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => private_v4(ip),
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            ip.is_loopback() || ip.is_unspecified() || ip.is_multicast()
                || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
                || ip.to_ipv4().is_some_and(private_v4)
        }
    }
}

/// A public `https` address: the only kind a pane may show.
pub(crate) fn public_page(url: &Url) -> bool {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return !private_ip(ip);
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host.contains('.')
        && ![".localhost", ".local", ".internal", ".lan", ".home.arpa"].iter().any(|end| host.ends_with(end))
}

/// The Workspace Share site button sends a home address as a passive transcript directive.
/// Exact matching keeps paths, queries, fragments and additional commands out of this format.
pub(crate) fn is_site_share(text: &str) -> bool {
    text.strip_prefix("WORKSPACE: open ")
        .and_then(|address| Url::parse(address).ok().map(|url| (address, url)))
        .is_some_and(|(address, url)| public_page(&url) && address == site_home(&url))
}

pub(crate) fn site_share_message(address: &str) -> Result<String, String> {
    let url = Url::parse(address).ok().filter(public_page)
        .ok_or("Only public HTTPS sites can be shared from Workspace.")?;
    Ok(format!("WORKSPACE: open {}", site_home(&url)))
}

fn site_home(url: &Url) -> String {
    format!("{}/", url.origin().ascii_serialization())
}

/// What a pane may navigate to. macOS asks this about frames inside the page too, and those are
/// often empty or built by the page itself.
pub(crate) fn may_open(url: &Url) -> bool {
    match url.scheme() {
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        "blob" => Url::parse(url.path()).is_ok_and(|inner| public_page(&inner)),
        _ => public_page(url),
    }
}

/// Nothing that reads the person or their computer. Games may still hold the pointer and play sound.
fn permission(kind: PermissionKind) -> PermissionResponse {
    match kind {
        PermissionKind::PointerLock | PermissionKind::Autoplay => PermissionResponse::Default,
        _ => PermissionResponse::Deny,
    }
}

/// Use the legacy profile ID for the site's home address, so sign-ins created there carry over.
/// Keeping distinct origins separate also keeps one site's third-party sign-in data out of
/// panes that open another site.
fn profile(root: &std::path::Path, starting_url: &Url) -> [u8; 16] {
    let home = site_home(starting_url);
    let digest = Sha256::new()
        .chain_update(b"consilium-web-pane:")
        .chain_update(root.as_os_str().as_encoded_bytes())
        .chain_update([0])
        .chain_update(home.as_bytes())
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    id
}

/// Turns page pixels into window units, which differ when the page is zoomed.
fn bounds(place: Place, window_width: f64) -> Option<(LogicalPosition<f64>, LogicalSize<f64>)> {
    let all = [place.x, place.y, place.width, place.height, place.viewport, window_width];
    if all.iter().any(|n| !n.is_finite() || n.abs() > 100_000.0) || place.viewport < 1.0 || window_width < 1.0 {
        return None;
    }
    if place.width < 1.0 || place.height < 1.0 {
        return None;
    }
    let scale = window_width / place.viewport;
    Some((
        LogicalPosition::new(place.x * scale, place.y * scale),
        LogicalSize::new(place.width * scale, place.height * scale),
    ))
}

fn label_of(pane: &str) -> Option<String> {
    PANES.lock().unwrap().as_ref()?.get(pane).cloned()
}

fn view(app: &AppHandle, pane: &str) -> Option<Webview> {
    app.get_webview(&label_of(pane)?)
}

pub(crate) fn tell(app: &AppHandle, pane: &str, kind: &'static str, url: &str) {
    let url = url.chars().take(2000).collect();
    let _ = app.emit_to(MAIN, NOTICE, Notice { pane: pane.into(), kind, url });
}

/// Whether the AIs can be let into a pane here (`web_agent::pane`). It needs the control protocol
/// that WebView2 offers for its own pages.
pub(crate) const DRIVEN: bool = cfg!(windows);

/// The panes that are open: the address each was opened with, and its page.
pub(crate) fn open_pages() -> Vec<(String, Webview)> {
    let Some(app) = crate::process_actions::app() else { return Vec::new() };
    let labels: Vec<(String, String)> = PANES.lock().unwrap().iter().flatten().map(|(pane, label)| (pane.clone(), label.clone())).collect();
    labels.into_iter().filter_map(|(pane, label)| Some((pane, app.get_webview(&label)?))).collect()
}

/// Says beside a pane what an AI is doing in it. Nothing ends it.
pub(crate) fn tell_agent(pane: &str, words: &str) {
    if let Some(app) = crate::process_actions::app() { tell(app, pane, "agent", words); }
}

/// One command of the browser's control protocol for this page alone. It is refused while the page
/// is out of view, so that nothing is done where the person cannot see it.
#[cfg(windows)]
pub(crate) async fn dev_tools(view: &Webview, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows_core::{BOOL, HSTRING};

    let (send, answer) = tokio::sync::oneshot::channel::<Result<String, String>>();
    let send = std::sync::Arc::new(Mutex::new(Some(send)));
    let (name, body) = (HSTRING::from(method), HSTRING::from(params.to_string()));
    view.with_webview(move |platform| {
        let reply = |send: &Mutex<Option<tokio::sync::oneshot::Sender<_>>>, result| {
            if let Some(send) = send.lock().unwrap().take() { let _ = send.send(result); }
        };
        let done = send.clone();
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            reply(&done, result.map(|()| json.clone()).map_err(|error| {
                let said = serde_json::from_str::<serde_json::Value>(&json).ok().and_then(|json| Some(json["message"].as_str()?.to_owned()));
                said.unwrap_or_else(|| error.message())
            }));
            Ok(())
        }));
        let controller = platform.controller();
        let mut visible = BOOL(0);
        // SAFETY: with_webview runs on the live controller's owning thread.
        let asked = unsafe {
            controller.IsVisible(&mut visible).and_then(|()| controller.CoreWebView2()).and_then(|page| {
                if visible.as_bool() { page.CallDevToolsProtocolMethod(&name, &body, &handler).map(|()| true) } else { Ok(false) }
            })
        };
        match asked {
            Ok(true) => {}
            Ok(false) => reply(&send, Err("The page is out of view, or something is in front of it.".into())),
            Err(error) => reply(&send, Err(error.message())),
        }
    }).map_err(|_| "The page has been closed.".to_string())?;
    match tokio::time::timeout(std::time::Duration::from_secs(20), answer).await {
        Ok(Ok(result)) => {
            let text = result.map_err(|why| format!("The page could not do that ({method}): {why}"))?;
            serde_json::from_str(&text).map_err(|_| format!("The page's answer could not be read ({method})."))
        }
        Ok(Err(_)) => Err("The page has been closed.".into()),
        Err(_) => Err(format!("The page did not answer in 20 seconds ({method}). It may be waiting for you to answer a question.")),
    }
}

#[cfg(not(windows))]
pub(crate) async fn dev_tools(_: &Webview, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> {
    Err("AIs can act in an open web page only on Windows so far.".into())
}

/// Every one of these comes from the app's own page.
pub(crate) fn from_main(webview: &Webview) -> Result<(), String> {
    if webview.label() == MAIN { Ok(()) } else { Err("Only Consilium's main window can do that.".into()) }
}

/// Closes the windows web pages opened for themselves.
pub fn close_popups(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(POPUP_PREFIX) {
            let _ = window.close();
        }
    }
}

/// Both a pane and its sign-in popup start at about:blank. Install these before
/// navigation, including on pages whose scripts disable their own drop handlers.
#[cfg(windows)]
fn restrict_page(view: &Webview) -> bool {
    let (send, receive) = std::sync::mpsc::channel();
    let scheduled = view.with_webview(move |platform| {
        use webview2_com::LaunchingExternalUriSchemeEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Controller4, ICoreWebView2_18};
        use windows_core::Interface;

        let install = || -> windows_core::Result<()> {
            // SAFETY: with_webview runs on the live controller's owning thread.
            let controller: ICoreWebView2Controller4 = platform.controller().cast()?;
            unsafe { controller.SetAllowExternalDrop(false)? };
            let page: ICoreWebView2_18 = unsafe { controller.CoreWebView2()? }.cast()?;
            let cancel = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| match args {
                Some(args) => unsafe { args.SetCancel(true) },
                None => Ok(()),
            }));
            let mut token = 0;
            unsafe { page.add_LaunchingExternalUriScheme(&cancel, &mut token) }
        };
        let _ = send.send(install().is_ok());
    });
    scheduled.is_ok() && receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(false)
}

fn popup(
    app: &AppHandle, pane: &str, url: &Url, profile_id: [u8; 16],
    features: tauri::webview::NewWindowFeatures,
) -> NewWindowResponse<tauri::Wry> {
    let open = app.webview_windows().keys().filter(|label| label.starts_with(POPUP_PREFIX)).count();
    if !may_open(url) || open >= MAX_POPUPS {
        tell(app, pane, "blocked", url.as_str());
        return NewWindowResponse::Deny;
    }
    let label = format!("{POPUP_PREFIX}{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let download_pane = pane.to_string();
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(Url::parse("about:blank").expect("a constant address")))
        .title("Web page")
        .inner_size(900.0, 700.0)
        .window_features(features)
        .profile_identifier(profile_id)
        .on_navigation(may_open)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .initialization_script_for_all_frames(NO_DROPPED_FILES)
        .disable_drag_drop_handler()
        .on_download(move |view, event| web_downloads::on_download(&view, &download_pane, event))
        .on_permission_request(|_, kind| permission(kind))
        // The site's own title could claim to be anyone, so the window is named by its address.
        .on_page_load(|window, page| {
            let _ = window.set_title(page.url().host_str().unwrap_or("Web page"));
        });
    #[cfg(windows)]
    let builder = {
        let Some(root) = crate::data_dir() else {
            tell(app, pane, "blocked", url.as_str());
            return NewWindowResponse::Deny;
        };
        builder.data_directory(root.join("web-panes"))
    };
    match builder.build() {
        Ok(window) => {
            #[cfg(windows)]
            if !restrict_page(window.as_ref()) {
                let _ = window.close();
                tell(app, pane, "blocked", url.as_str());
                return NewWindowResponse::Deny;
            }
            NewWindowResponse::Create { window }
        }
        Err(_) => {
            tell(app, pane, "blocked", url.as_str());
            NewWindowResponse::Deny
        }
    }
}

fn create(app: &AppHandle, pane: &str, url: Url, at: LogicalPosition<f64>, size: LogicalSize<f64>) -> Result<(), String> {
    let window = app.get_window(MAIN).ok_or("Consilium's main window is not open.")?;
    let label = format!("web-pane-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (loads, blocks, popups) = (app.clone(), app.clone(), app.clone());
    let (load_pane, block_pane, popup_pane, download_pane) = (pane.to_string(), pane.to_string(), pane.to_string(), pane.to_string());
    let root = crate::data_dir().ok_or("Consilium’s data folder was not found.")?;
    let profile_id = profile(&root, &url);
    #[cfg(windows)]
    let first = Url::parse("about:blank").expect("a constant address");
    #[cfg(not(windows))]
    let first = url;
    let builder = WebviewBuilder::new(&label, WebviewUrl::External(first))
        .profile_identifier(profile_id)
        .focused(false)
        .initialization_script_for_all_frames(NO_DROPPED_FILES)
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            let allowed = may_open(url);
            if !allowed {
                tell(&blocks, &block_pane, "blocked", url.as_str());
            }
            allowed
        })
        .on_new_window(move |url, features| popup(&popups, &popup_pane, &url, profile_id, features))
        .on_download(move |view, event| web_downloads::on_download(&view, &download_pane, event))
        .on_permission_request(|_, kind| permission(kind))
        .on_page_load(move |_, page| {
            let kind = match page.event() {
                PageLoadEvent::Started => "loading",
                PageLoadEvent::Finished => "loaded",
            };
            if page.url().scheme() != "about" {
                tell(&loads, &load_pane, kind, page.url().as_str());
            }
        });
    // Keep the main WebView2 environment separate from remote pages.
    #[cfg(windows)]
    let builder = builder.data_directory(root.join("web-panes"));
    let _child = window.add_child(builder, at, size).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    {
        if !restrict_page(&_child) {
            let _ = _child.close();
            return Err("Could not block external file drops or app links. The page stayed closed.".into());
        }
        if let Err(error) = _child.navigate(url) {
            let _ = _child.close();
            return Err(error.to_string());
        }
    }
    PANES.lock().unwrap().get_or_insert_with(HashMap::new).insert(pane.into(), label);
    Ok(())
}

/// Shows a pane's page at `place`, opening it the first time, or hides it when `place` is null.
/// Returns false where this computer cannot do it, and the page then uses its iframe.
#[tauri::command]
pub async fn web_pane_place(webview: Webview, pane: String, place: Option<Place>) -> Result<bool, String> {
    from_main(&webview)?;
    if cfg!(target_os = "linux") {
        return Ok(false);
    }
    let app = webview.app_handle().clone();
    let _changing = CHANGING.lock().await;
    let window = webview.window();
    let width = window.inner_size().map_err(|error| error.to_string())?.width as f64
        / window.scale_factor().map_err(|error| error.to_string())?;
    let existing = view(&app, &pane);
    let Some((at, size)) = place.and_then(|place| bounds(place, width)) else {
        if let Some(existing) = existing {
            existing.hide().map_err(|error| error.to_string())?;
        }
        return Ok(true);
    };
    if let Some(existing) = existing {
        existing
            .set_bounds(tauri::Rect { position: at.into(), size: size.into() })
            .and_then(|()| existing.show())
            .map_err(|error| error.to_string())?;
        return Ok(true);
    }
    let url = Url::parse(&pane).ok().filter(public_page)
        .ok_or("Consilium's web panes open public https addresses only, not ones on this computer or your network.")?;
    if PANES.lock().unwrap().as_ref().is_some_and(|panes| panes.len() >= MAX_PANES) {
        return Err("Too many web panes are open. Close one first.".into());
    }
    create(&app, &pane, url, at, size)?;
    Ok(true)
}

/// Goes back, reloads, or returns to the address the pane was opened with.
#[tauri::command]
pub async fn web_pane_go(webview: Webview, pane: String, to: String) -> Result<(), String> {
    from_main(&webview)?;
    let Some(view) = view(webview.app_handle(), &pane) else { return Ok(()) };
    match to.as_str() {
        "back" => view.eval("history.back()"),
        "reload" => view.reload(),
        "start" => view.navigate(Url::parse(&pane).map_err(|error| error.to_string())?),
        _ => return Err("Unknown web pane action.".into()),
    }
    .map_err(|error| error.to_string())
}

/// Ends a pane's page, or every page when no pane is named. Its sign-ins are kept, and a download
/// it started is finished first.
#[tauri::command]
pub async fn web_pane_close(webview: Webview, pane: Option<String>) -> Result<(), String> {
    from_main(&webview)?;
    let _changing = CHANGING.lock().await;
    let labels: Vec<String> = {
        let mut panes = PANES.lock().unwrap();
        let Some(panes) = panes.as_mut() else { return Ok(()) };
        match pane {
            Some(pane) => panes.remove(&pane).into_iter().collect(),
            None => panes.drain().map(|(_, label)| label).collect(),
        }
    };
    for label in labels {
        if let Some(view) = webview.app_handle().get_webview(&label) {
            if web_downloads::keep_until_done(&label) {
                // The page itself ends now; only its download carries on, out of sight.
                view.hide().map_err(|error| error.to_string())?;
                let _ = view.navigate(Url::parse("about:blank").expect("a constant address"));
                continue;
            }
            view.close().map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opens(address: &str) -> bool {
        may_open(&Url::parse(address).unwrap())
    }

    #[test]
    fn a_pane_opens_public_https_pages_only() {
        for address in ["https://example.com/a?b#c", "https://1.1.1.1/", "https://[2606:4700::1111]/", "about:blank",
            "about:srcdoc", "blob:https://example.com/0b1c"] {
            assert!(opens(address), "{address}");
        }
        for address in ["http://example.com/", "https://me:secret@example.com/", "file:///etc/passwd", "data:text/html,hi",
            "javascript:alert(1)", "about:config", "blob:http://localhost/1", "blob:null/1"] {
            assert!(!opens(address), "{address}");
        }
    }

    #[test]
    fn a_pane_never_reaches_the_apps_own_pages_or_the_local_network() {
        for address in ["tauri://localhost/", "http://tauri.localhost/", "https://tauri.localhost/", "consilium-workspace://localhost/x",
            "http://consilium-workspace.localhost/x", "ipc://localhost/", "https://localhost:1420/", "https://LOCALHOST./",
            "https://127.0.0.1/", "https://2130706433/", "https://0x7f.1/", "https://10.0.0.1/", "https://192.168.1.1/",
            "https://172.16.0.1/", "https://169.254.169.254/", "https://100.64.0.1/", "https://0.0.0.0/", "https://[::1]/",
            "https://[::ffff:192.168.1.1]/", "https://[fe80::1]/", "https://[fd00::1]/", "https://router/", "https://nas.local/",
            "https://metadata.google.internal/", "https://box.lan./"] {
            assert!(!opens(address), "{address}");
        }
    }

    #[test]
    fn a_page_gets_no_camera_microphone_location_clipboard_or_files() {
        for kind in [PermissionKind::Camera, PermissionKind::Microphone, PermissionKind::Geolocation, PermissionKind::ClipboardRead,
            PermissionKind::DisplayCapture, PermissionKind::FileSystemAccess, PermissionKind::Notifications, PermissionKind::Other] {
            assert_eq!(permission(kind), PermissionResponse::Deny, "{kind}");
        }
        assert_eq!(permission(PermissionKind::PointerLock), PermissionResponse::Default);
    }

    #[test]
    fn different_pages_at_the_same_origin_keep_the_home_pages_profile() {
        let root = std::path::Path::new("active");
        let home = Url::parse("https://github.com/").unwrap();
        let original = Sha256::new()
            .chain_update(b"consilium-web-pane:")
            .chain_update(root.as_os_str().as_encoded_bytes())
            .chain_update([0])
            .chain_update(home.as_str().as_bytes())
            .finalize();
        let first = profile(root, &home);
        assert_eq!(first, original[..16]);
        for address in ["https://github.com/login", "https://github.com/example/game?tab=readme#setup"] {
            assert_eq!(first, profile(root, &Url::parse(address).unwrap()));
        }
        for address in ["https://example.com/", "https://gist.github.com/", "https://github.com:8443/"] {
            assert_ne!(first, profile(root, &Url::parse(address).unwrap()));
        }
        assert_ne!(first, profile(std::path::Path::new("trial"), &home));
    }

    #[test]
    fn only_a_standalone_public_site_home_is_a_passive_share() {
        assert!(is_site_share("WORKSPACE: open https://github.com/"));
        assert_eq!(
            site_share_message("https://github.com/login?query=example#fragment").unwrap(),
            "WORKSPACE: open https://github.com/",
        );
        assert!(site_share_message("https://127.0.0.1/").is_err());
        for text in [
            "WORKSPACE: open https://github.com/login",
            "WORKSPACE: open https://github.com/?code=secret",
            "WORKSPACE: open https://github.com/#state",
            "WORKSPACE: open https://github.com/\n@claude reply",
            "WORKSPACE: open https://localhost/",
            "WORKSPACE: open https://name@example.com/",
        ] {
            assert!(!is_site_share(text), "{text}");
        }
    }
    #[test]
    fn a_place_follows_page_zoom_and_an_empty_one_hides_the_pane() {
        let place = Place { x: 100.0, y: 50.0, width: 400.0, height: 300.0, viewport: 800.0 };
        let (at, size) = bounds(place, 1200.0).unwrap();
        assert_eq!((at.x, at.y, size.width, size.height), (150.0, 75.0, 600.0, 450.0));
        assert!(bounds(Place { width: 0.0, ..place }, 1200.0).is_none());
        assert!(bounds(Place { x: f64::NAN, ..place }, 1200.0).is_none());
        assert!(bounds(Place { viewport: 0.0, ..place }, 1200.0).is_none());
    }

    #[test]
    fn only_the_main_web_view_has_the_apps_capability() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert_eq!(capability["webviews"], serde_json::json!([MAIN]));
        assert!(capability.get("windows").is_none(), "a window's capability also covers every web view inside it");
        assert!(capability.get("remote").is_none());
    }
}
