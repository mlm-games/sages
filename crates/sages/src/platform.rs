use std::path::PathBuf;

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
