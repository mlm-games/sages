use std::path::PathBuf;

use image::ImageBuffer;
use nokhwa::{
    Camera,
    pixel_format::RgbFormat,
    query,
    utils::{ApiBackend, RequestedFormat, RequestedFormatType},
};

pub fn capture_photo_frame() -> Result<PathBuf, String> {
    capture_frame(format!("sages-capture-{}.jpg", std::process::id()))
}

pub fn capture_qr_frame() -> Result<PathBuf, String> {
    capture_frame(format!("sages-qr-{}.png", std::process::id()))
}

fn capture_frame(filename: String) -> Result<PathBuf, String> {
    let devices = query(ApiBackend::Auto).map_err(|error| error.to_string())?;
    let info = devices
        .first()
        .ok_or_else(|| "No camera device found".to_string())?;
    let mut camera = Camera::new(
        info.index().clone(),
        RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestResolution),
    )
    .map_err(|error| error.to_string())?;
    camera.open_stream().map_err(|error| error.to_string())?;
    let frame = camera.frame().map_err(|error| error.to_string())?;
    let resolution = frame.resolution();
    let buffer: ImageBuffer<image::Rgb<u8>, Vec<u8>> = ImageBuffer::from_raw(
        resolution.width(),
        resolution.height(),
        frame.buffer().to_vec(),
    )
    .ok_or_else(|| "Camera returned an unexpected frame size".to_string())?;
    let path = std::env::temp_dir().join(filename);
    buffer.save(&path).map_err(|error| error.to_string())?;
    Ok(path)
}
