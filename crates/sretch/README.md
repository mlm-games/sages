# sretch

Transport-agnostic image loading utilities extracted from Sages: a bounded on-disk
image cache, thumbnail and animated-image decoding (PNG/JPEG/GIF/WebP/APNG),
TGS/Lottie rasterisation, and request deduplication with retry backoff.

```rust
use std::path::PathBuf;
use sretch::{ImageCache, loader::{Decoded, RequestGate}};

let cache = ImageCache::new(PathBuf::from("cache"), 128 * 1024 * 1024);
let gate = RequestGate::new();

if gate.begin("mxc://example.org/abc@256") {
    let bytes = cache.load("mxc://example.org/abc@256", fetch).await?;
    match sretch::loader::decode(&bytes, 256, false) {
        Decoded::Still { bytes, raster, animated } => { /* display */ }
        Decoded::Animation(animation) => { /* play */ }
    }
}
```

`ImageCache` hashes keys with FNV-1a into bounded `<hash>.img` files, evicting the
oldest entries by mtime when the byte cap is exceeded. `tgs` decodes gzipped Lottie
stickers into a frame sequence; `rasterlottie` is CPU-heavy and should run off the UI thread.

License: MIT OR Apache-2.0
