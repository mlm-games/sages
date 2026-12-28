use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use web_time::{Duration, Instant};

use crate::{DecodedAnimation, decode_animation, is_animated, tgs};

pub const MAX_ANIMATED_IMAGES: usize = 8;
pub const IMAGE_DISK_CACHE_BYTES: u64 = 128 * 1024 * 1024;
pub const RETRY_DELAYS_MS: [u64; 3] = [0, 500, 1500];
const MAX_FAILED_KEYS: usize = 256;

pub enum Decoded {
    Animation(Option<DecodedAnimation>),
    Still {
        bytes: Vec<u8>,
        raster: Option<(u32, u32, Vec<u8>)>,
        animated: bool,
    },
}

pub fn decode(bytes: &[u8], max_px: u32, animate: bool) -> Decoded {
    let tgs = tgs::is_tgs(bytes);
    if animate {
        let animation = if tgs {
            tgs::tgs_animation(bytes, max_px)
        } else {
            decode_animation(bytes)
        };
        return Decoded::Animation(animation);
    }
    let raster = if tgs { tgs::tgs_raster(bytes) } else { None };
    Decoded::Still {
        bytes: bytes.to_vec(),
        raster,
        animated: tgs || is_animated(bytes),
    }
}

pub fn thumbnail_png(image: image::DynamicImage) -> Option<Vec<u8>> {
    let tile = image.resize_to_fill(160, 160, image::imageops::FilterType::Triangle);
    let mut encoded = std::io::Cursor::new(Vec::new());
    tile.write_to(&mut encoded, image::ImageFormat::Png).ok()?;
    Some(encoded.into_inner())
}

#[derive(Debug, Default)]
pub struct RequestGate {
    pending: RefCell<HashSet<String>>,
    failed: RefCell<HashMap<String, Instant>>,
}

impl RequestGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.borrow().contains(key)
    }

    pub fn retry_in(&self, key: &str) -> Option<Instant> {
        let mut failed = self.failed.borrow_mut();
        match failed.get(key).copied() {
            Some(retry_at) if retry_at > Instant::now() => Some(retry_at),
            Some(_) => {
                failed.remove(key);
                None
            }
            None => None,
        }
    }

    pub fn begin(&self, key: &str) -> bool {
        !self.is_pending(key)
            && self.retry_in(key).is_none()
            && self.pending.borrow_mut().insert(key.to_owned())
    }

    pub fn begin_local(&self, key: &str) -> bool {
        self.pending.borrow_mut().insert(key.to_owned())
    }

    pub fn fail(&self, key: &str, ttl: Duration) {
        self.pending.borrow_mut().remove(key);
        let mut failed = self.failed.borrow_mut();
        failed.insert(key.to_owned(), Instant::now() + ttl);
        if failed.len() > MAX_FAILED_KEYS
            && let Some(oldest) = failed
                .iter()
                .min_by_key(|(_, retry_at)| **retry_at)
                .map(|(key, _)| key.clone())
        {
            failed.remove(&oldest);
        }
    }

    pub fn succeed(&self, key: &str) {
        self.pending.borrow_mut().remove(key);
        self.failed.borrow_mut().remove(key);
    }

    pub fn clear(&self) {
        self.pending.borrow_mut().clear();
        self.failed.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_dedupes_and_backs_off() {
        let gate = RequestGate::new();
        assert!(gate.begin("a"));
        assert!(!gate.begin("a"));
        gate.fail("a", Duration::from_secs(60));
        assert!(!gate.is_pending("a"));
        assert!(gate.retry_in("a").is_some());
        assert!(!gate.begin("a"));
        gate.succeed("a");
        assert!(gate.retry_in("a").is_none());
        assert!(gate.begin("a"));
        gate.clear();
        assert!(!gate.is_pending("a"));
    }

    #[test]
    fn decode_plain_bytes_as_still() {
        match decode(b"not an image", 64, false) {
            Decoded::Still {
                bytes,
                raster,
                animated,
            } => {
                assert_eq!(bytes, b"not an image");
                assert!(raster.is_none());
                assert!(!animated);
            }
            Decoded::Animation(_) => panic!("plain bytes decoded as animation"),
        }
    }
}
