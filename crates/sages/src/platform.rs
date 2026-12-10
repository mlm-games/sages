use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
pub type LifecycleInstant = std::time::Instant;
#[cfg(target_family = "wasm")]
pub type LifecycleInstant = web_time::Instant;

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(not(target_os = "android"))]
pub fn share_file(path: &std::path::Path, _mime: &str) {
    let _ = open::that_detached(path);
}

#[cfg(not(target_os = "android"))]
pub fn open_file(path: &std::path::Path, _mime: &str) {
    let _ = open::that_detached(path);
}

#[cfg(not(target_os = "android"))]
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .map(|dir| dir.join("sages"))
        .unwrap_or_else(|| PathBuf::from(".sages"))
}

#[cfg(not(target_os = "android"))]
pub fn viewer_cache_path(attachment: &sages_core::AttachmentInfo) -> PathBuf {
    data_dir().join("cache").join("viewer").join(format!(
        "{}.bin",
        attachment.mxc_uri.replace(['/', ':'], "_")
    ))
}

#[cfg(not(target_os = "android"))]
pub fn open_url(url: &str) -> std::io::Result<()> {
    open::that_detached(url)
}

#[cfg(not(target_os = "android"))]
pub fn app_lock_available() -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn request_app_unlock(_title: &str, _subtitle: &str) -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn open_bubble_settings() {}

#[cfg(not(target_os = "android"))]
pub fn set_screen_security_enabled(_enabled: bool) {}

#[cfg(not(target_os = "android"))]
pub fn unified_push_distributors() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(not(target_os = "android"))]
pub fn select_unified_push_distributor(_package: &str) -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn register_unified_push() {}

#[cfg(not(target_os = "android"))]
pub fn unified_push_endpoint() -> Option<String> {
    None
}

#[cfg(not(target_os = "android"))]
pub fn device_model() -> String {
    "Desktop".to_string()
}

#[cfg(not(target_os = "android"))]
pub fn network_kind() -> &'static str {
    "Wi-Fi"
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn notify_room(title: &str, body: &str, _room_id: &str, _vibrate: bool, _number: u32) {
    let _ = notify_rust::Notification::new()
        .summary(title)
        .body(body)
        .show();
}

#[cfg(target_arch = "wasm32")]
pub fn notify_room(_title: &str, _body: &str, _room_id: &str, _vibrate: bool, _number: u32) {}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn cancel_room_notifications(_room_id: &str) {}

#[cfg(target_arch = "wasm32")]
pub fn cancel_room_notifications(_room_id: &str) {}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn notifications_granted() -> bool {
    true
}

#[cfg(target_arch = "wasm32")]
pub fn notifications_granted() -> bool {
    false
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn request_notification_permission() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn record_audio_granted() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn request_record_audio_permission() -> bool {
    true
}

#[cfg(target_arch = "wasm32")]
pub fn request_notification_permission() -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn pick_files(
    title: String,
    extensions: &'static [&'static str],
    multiple: bool,
    selected: impl FnOnce(Vec<PathBuf>) + 'static,
) {
    let mut dialog = rfd::FileDialog::new();
    if !extensions.is_empty() {
        dialog = dialog.add_filter(title, extensions);
    }
    let files = if multiple {
        dialog.pick_files()
    } else {
        dialog.pick_file().map(|path| vec![path])
    };
    if let Some(files) = files {
        selected(files);
    }
}

#[cfg(not(target_os = "android"))]
pub fn capture_photo(selected: impl FnOnce(Vec<PathBuf>) + 'static) {
    match crate::components::camera_capture::capture_photo_frame() {
        Ok(path) => selected(vec![path]),
        Err(error) => crate::app::show_snackbar(error),
    }
}

pub fn pick_file(
    title: String,
    extensions: &'static [&'static str],
    selected: impl FnOnce(PathBuf) + 'static,
) {
    pick_files(title, extensions, false, move |files| {
        if let Some(file) = files.into_iter().next() {
            selected(file);
        }
    });
}
