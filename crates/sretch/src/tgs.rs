//! TGS (gzipped Lottie) rasterisation, shared by the image loaders.
//!
//! rasterlottie resolves expressions and clones the whole model per frame, so
//! this must only ever run off the UI thread.

use crate::DecodedAnimation;

/// Cheap check for a TGS payload: gzip magic or a JSON object.
pub fn is_tgs(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
        || bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .is_some_and(|start| bytes[start] == b'{')
}

/// Decode a TGS for the UI: an animation when motion is allowed, otherwise
/// (or on failure) a static raster.
pub fn prepare(
    bytes: &[u8],
    max_side: u32,
    animate: bool,
) -> (Option<DecodedAnimation>, Option<(u32, u32, Vec<u8>)>) {
    if !is_tgs(bytes) {
        return (None, None);
    }
    if animate && let Some(animation) = tgs_animation(bytes, max_side) {
        return (Some(animation), None);
    }
    (None, tgs_raster(bytes))
}

pub fn tgs_json(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        use std::io::Read;
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes)
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut out)
            .ok()?;
        if out.len() > 4 * 1024 * 1024 {
            return None;
        }
        Some(out)
    } else {
        let start = bytes.iter().position(|b| !b.is_ascii_whitespace())?;
        if bytes[start] != b'{' {
            return None;
        }
        Some(bytes.to_vec())
    }
}

/// Rasterises a TGS into a short looping frame sequence, so animated stickers
/// (reaction emojis included) play through the same player as GIF/WebP.
pub fn tgs_animation(bytes: &[u8], max_side: u32) -> Option<DecodedAnimation> {
    const MAX_FRAMES: usize = 24;
    let json = tgs_json(bytes)?;
    let text = std::str::from_utf8(&json).ok()?;
    let animation = rasterlottie::Animation::from_json_str(text).ok()?;
    if animation.width == 0
        || animation.height == 0
        || animation.width > 1024
        || animation.height > 1024
        || animation.frame_rate <= 0.0
    {
        return None;
    }
    let span = animation.out_point - animation.in_point;
    if !(span > 0.0) {
        return None;
    }
    let max_dim = animation.width.max(animation.height) as f32;
    let scale = (max_side.clamp(16, 256) as f32 / max_dim).clamp(0.05, 4.0);
    let config = rasterlottie::RenderConfig::new(rasterlottie::Rgba8::TRANSPARENT, scale);
    let renderer = rasterlottie::Renderer::default();

    let frames_wanted = (span.ceil() as usize).clamp(2, MAX_FRAMES);
    let duration_ms = ((span / frames_wanted as f32) / animation.frame_rate * 1000.0)
        .round()
        .max(10.0) as u32;
    let mut frames = Vec::with_capacity(frames_wanted);
    let mut size = (0u32, 0u32);
    for i in 0..frames_wanted {
        let frame_no = animation.in_point + span * (i as f32 / frames_wanted as f32);
        let frame = renderer.render_frame(&animation, frame_no, config).ok()?;
        if frame.width == 0 || frame.height == 0 {
            return None;
        }
        size = (frame.width, frame.height);
        frames.push((frame.pixels, duration_ms));
    }
    Some(DecodedAnimation {
        width: size.0,
        height: size.1,
        frames,
    })
}

pub fn tgs_raster(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let json = tgs_json(bytes)?;
    let text = std::str::from_utf8(&json).ok()?;
    let animation = rasterlottie::Animation::from_json_str(text).ok()?;
    if animation.width == 0
        || animation.height == 0
        || animation.width > 1024
        || animation.height > 1024
    {
        return None;
    }
    let span = animation.out_point - animation.in_point;
    if !(span > 0.0) {
        return None;
    }
    let max_dim = animation.width.max(animation.height) as f32;
    let scale = (256.0 / max_dim).clamp(0.05, 4.0);
    let config = rasterlottie::RenderConfig::new(rasterlottie::Rgba8::TRANSPARENT, scale);
    let renderer = rasterlottie::Renderer::default();
    let mut best: Option<(u64, rasterlottie::RasterFrame)> = None;
    for i in 0..8 {
        let frame_no = animation.in_point + span * (i as f32 / 8.0);
        if let Ok(frame) = renderer.render_frame(&animation, frame_no, config) {
            let coverage = frame
                .pixels
                .iter()
                .skip(3)
                .step_by(4)
                .filter(|a| **a > 0)
                .count() as u64;
            if best.as_ref().is_none_or(|(c, _)| coverage > *c) {
                best = Some((coverage, frame));
            }
        }
    }
    let (_, frame) = best?;
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    Some((frame.width, frame.height, frame.pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tgs() {
        assert!(is_tgs(&[0x1f, 0x8b, 0x08]));
        assert!(is_tgs(b"  {\"v\":\"5.7.4\"}"));
        assert!(!is_tgs(b"GIF89a"));
        assert!(tgs_json(b"{}").is_some());
        assert!(tgs_json(b"plain").is_none());
    }
}
