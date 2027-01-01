use std::{io::Cursor, path::PathBuf};

use game_utils::storage::{FsStorage, Storage};

pub mod loader;
#[cfg(feature = "repose")]
pub mod repose;
pub mod tgs;

pub struct ImageCache {
    dir: PathBuf,
    capacity: u64,
}

impl ImageCache {
    pub fn new(dir: PathBuf, capacity: u64) -> Self {
        Self { dir, capacity }
    }

    fn path(&self, key: &str) -> PathBuf {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in key.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.dir.join(format!("{hash:016x}.img"))
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        FsStorage
            .read(&self.path(key))
            .ok()
            .flatten()
            .filter(|b| !b.is_empty())
    }

    pub async fn load<E>(
        &self,
        key: &str,
        fetch: impl Future<Output = Result<Vec<u8>, E>>,
    ) -> Result<Vec<u8>, E> {
        if let Some(bytes) = self.get(key) {
            return Ok(bytes);
        }
        let bytes = fetch.await?;
        self.put(key, &bytes);
        Ok(bytes)
    }

    fn put(&self, key: &str, bytes: &[u8]) {
        if bytes.is_empty() || bytes.len() as u64 > self.capacity {
            return;
        }
        let _ = FsStorage.create_dir_all(&self.dir);
        if FsStorage.write(&self.path(key), bytes).is_err() {
            return;
        }
        let Ok(entries) = FsStorage.read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<_> = entries
            .into_iter()
            .filter_map(|path| {
                let stem = path.file_stem()?.to_str()?;
                if path.extension()?.to_str()? != "img"
                    || stem.len() != 16
                    || !stem.bytes().all(|c| c.is_ascii_hexdigit())
                {
                    return None;
                }
                let len = FsStorage.metadata_len(&path)?;
                Some((FsStorage.mtime_secs(&path).unwrap_or(0), len, path))
            })
            .collect();
        let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
        if total <= self.capacity {
            return;
        }
        files.sort_by_key(|(mtime, _, _)| *mtime);
        for (_, len, path) in files {
            if total <= self.capacity {
                break;
            }
            if FsStorage.remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

pub fn thumbnail(bytes: &[u8], edge: u32) -> Option<image::RgbaImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_ANIMATION_BYTES);
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    Some(image.thumbnail(edge, edge).into_rgba8())
}

pub const MAX_ANIMATION_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ANIMATION_FRAMES: usize = 512;

pub struct DecodedAnimation {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<(Vec<u8>, u32)>,
}

pub fn decode_animation(bytes: &[u8]) -> Option<DecodedAnimation> {
    use image::{AnimationDecoder, ImageDecoder};
    use std::io::Cursor;

    let format = image::guess_format(bytes).ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_ANIMATION_BYTES);
    let ((width, height), decoded) = match format {
        image::ImageFormat::Gif => {
            let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
            decoder.set_limits(limits).ok()?;
            (decoder.dimensions(), decoder.into_frames())
        }
        image::ImageFormat::Png => {
            let decoder =
                image::codecs::png::PngDecoder::with_limits(Cursor::new(bytes), limits).ok()?;
            if !decoder.is_apng().ok()? {
                return None;
            }
            (decoder.dimensions(), decoder.apng().ok()?.into_frames())
        }
        image::ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
            decoder.set_limits(limits).ok()?;
            if !decoder.has_animation() {
                return None;
            }
            (decoder.dimensions(), decoder.into_frames())
        }
        _ => return None,
    };
    let frame_bytes = (u64::from(width) * u64::from(height)).checked_mul(4)?;
    let limit = MAX_ANIMATION_BYTES
        .checked_div(frame_bytes)?
        .min(MAX_ANIMATION_FRAMES as u64) as usize;
    if limit < 2 {
        return None;
    }
    let mut frames = Vec::new();
    for frame in decoded.take(limit) {
        let frame = frame.ok()?;
        let (numer, denom) = frame.delay().numer_denom_ms();
        let buffer = frame.into_buffer();
        if buffer.dimensions() != (width, height) {
            return None;
        }
        let delay_ms = if denom == 0 {
            100
        } else {
            (numer / denom).clamp(10, 10_000)
        };
        frames.push((buffer.into_raw(), delay_ms));
    }
    if frames.len() < 2 {
        return None;
    }
    Some(DecodedAnimation {
        width,
        height,
        frames,
    })
}

pub fn is_animated(bytes: &[u8]) -> bool {
    let cursor = Cursor::new(bytes);
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Gif) => true,
        Ok(image::ImageFormat::Png) => {
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(MAX_ANIMATION_BYTES);
            image::codecs::png::PngDecoder::with_limits(cursor, limits)
                .and_then(|decoder| decoder.is_apng())
                .unwrap_or(false)
        }
        Ok(image::ImageFormat::WebP) => image::codecs::webp::WebPDecoder::new(cursor)
            .is_ok_and(|decoder| decoder.has_animation()),
        _ => false,
    }
}
