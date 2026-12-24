//! The main window's web view, cut off from the network.
//!
//! Project pages and AI-made previews are drawn in frames inside this view, and a frame can send
//! data out without ever leaving its page: an early connection (`<link rel="preconnect">`) carries
//! the site's name, and WebRTC opens sockets of its own. A Content-Security-Policy stops neither,
//! and refusing the navigation does not either. So the limit is on the whole view, frames included:
//! it reaches the app's own schemes and `HOSTS`, and nothing else. Web pages and maps are not
//! affected, because each has a web view of its own (`web_panes`).
//!
//! macOS has the limit now. Windows needs it as browser arguments, which every view sharing the
//! main view's data folder must then have too, so web panes need a data folder of their own first.

/// What Consilium's own page asks the web for: its releases and builds. Everything else goes
/// through Rust. A name here can be contacted by project pages too, so it must never be one that
/// takes any subdomain.
#[cfg(any(target_os = "macos", test))]
const HOSTS: [&str; 1] = ["api.github.com"];

#[cfg(target_os = "macos")]
static LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether project pages may be shown: always, except on a Mac whose WebKit lacks the limit.
pub fn may_show_pages() -> bool {
    #[cfg(target_os = "macos")]
    return LOCKED.load(std::sync::atomic::Ordering::Acquire);
    #[cfg(not(target_os = "macos"))]
    true
}

/// Leaves the main window for `open`: the limit has to be in the configuration a view is made from.
#[cfg(target_os = "macos")]
pub fn defer(config: &mut tauri::Config) {
    for window in config.app.windows.iter_mut().filter(|window| window.label == "main") {
        window.create = false;
    }
}

// Elsewhere Tauri opens the main window itself, from `tauri.conf.json`.
#[cfg(not(target_os = "macos"))]
pub fn defer(_: &mut tauri::Config) {}

#[cfg(not(target_os = "macos"))]
pub fn open(_: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn open(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let config = app.config().app.windows.iter().find(|window| window.label == "main").ok_or("the main window is not configured")?;
    let main = objc2::MainThreadMarker::new().ok_or("the main window must be opened on the main thread")?;
    let view = unsafe { objc2_web_kit::WKWebViewConfiguration::new(main) };
    let locked = limit(&view);
    if !locked {
        eprintln!("This version of WebKit cannot limit the network, so project pages stay closed.");
    }
    LOCKED.store(locked, std::sync::atomic::Ordering::Release);
    tauri::WebviewWindowBuilder::from_config(app.handle(), config)?.with_webview_configuration(view).build()?;
    Ok(())
}

/// Both switches are private to WebKit, so each is looked for before it is used.
#[cfg(target_os = "macos")]
fn limit(view: &objc2_web_kit::WKWebViewConfiguration) -> bool {
    use objc2::{msg_send, runtime::NSObjectProtocol, sel};
    use objc2_foundation::{NSSet, NSString};
    let calls = unsafe { view.preferences() };
    if !view.respondsToSelector(sel!(_setAllowedNetworkHosts:)) || !calls.respondsToSelector(sel!(_setPeerConnectionEnabled:)) {
        return false;
    }
    let mut hosts: Vec<_> = HOSTS.iter().map(|host| NSString::from_str(host)).collect();
    // The development server, which serves Consilium's own page.
    if tauri::is_dev() {
        hosts.push(NSString::from_str("127.0.0.1"));
    }
    let hosts = NSSet::from_retained_slice(&hosts);
    unsafe {
        let _: () = msg_send![view, _setAllowedNetworkHosts: &*hosts];
        let _: () = msg_send![&*calls, _setPeerConnectionEnabled: false];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_policy_names_every_allowed_host_and_no_other_connection() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let policy = config["app"]["security"]["csp"].as_str().unwrap();
        let connect = policy.split(';').map(str::trim).find_map(|rule| rule.strip_prefix("connect-src ")).unwrap();
        let named: Vec<_> = connect.split_whitespace().filter_map(|source| source.strip_prefix("https://")).collect();
        assert_eq!(named, HOSTS);
    }
}
